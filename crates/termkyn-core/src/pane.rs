//! Un panel: su terminal, por dónde se está mirando y lo que hay seleccionado.

use crate::geom::Rect;
use crate::layout::PaneId;
use crate::view::{Area, View};
use std::path::Path;
use termkyn_vt::Term;
use termkyn_vt::select::{Link, Match, Selection};
use termkyn_vt::term::Shell;

/// Lo que la app averigua del programa que corre adentro.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Proc {
    pub name: String,
    pub root: bool,
    /// Conectado a otro equipo, y a cuál.
    pub remote: Option<String>,
    /// Corre algo además del intérprete.
    pub busy: bool,
    pub cwd: String,
}

pub struct Pane {
    pub id: PaneId,
    pub term: Term,
    pub view: View,
    /// Todo su lugar en la ventana, y dónde va el texto (en píxeles).
    pub rect: Rect,
    pub text: Area,
    pub selection: Option<Selection>,
    pub link: Option<Link>,
    pub found: Vec<Match>,
    pub found_now: Option<usize>,
    pub proc: Proc,
    /// Sonó la campana o terminó algo mientras no se miraba.
    pub alert: bool,
    pub flash: f64,
    /// Terminó: con qué número.
    pub ended: Option<i32>,
    pub born: f64,
    /// Lo que falta bajar (positivo: subir) y lo que sobra de un renglón, en píxeles.
    pending: f32,
    pub frac: f32,
    /// Cuándo se movió la vista por última vez.
    pub moved_at: f64,
    /// Por dónde va el cursor, si viaja.
    trip: Option<(f32, f32)>,
    place: Option<(f32, f32)>,
    /// Cuándo se apretó la última tecla.
    pub typed_at: f64,
    /// Lo último que se le dijo al programa que mide.
    pub told: (usize, usize),
    pub bar_key: u64,
    /// Qué se estaba mirando en el último cuadro.
    pub seen: (usize, i32),
}

impl Pane {
    pub fn new(id: PaneId, term: Term, now: f64) -> Pane {
        Pane {
            id,
            term,
            view: View::default(),
            rect: Rect::default(),
            text: Area::default(),
            selection: None,
            link: None,
            found: Vec::new(),
            found_now: None,
            proc: Proc::default(),
            alert: false,
            flash: -9.0,
            ended: None,
            born: now,
            pending: 0.0,
            frac: 0.0,
            moved_at: -9.0,
            trip: None,
            place: None,
            typed_at: now,
            told: (0, 0),
            bar_key: 0,
            seen: (0, 0),
        }
    }

    /// Dónde se ve la pantalla, en píxeles desde el final.
    fn pos(&self, ch: f32) -> f32 {
        self.term.view as f32 * ch + self.frac
    }

    fn go(&mut self, px: f32, ch: f32) {
        let max = self.term.grid.history() as f32 * ch;
        let px = px.clamp(0.0, max);
        self.term.view = (px / ch) as usize;
        self.frac = px - self.term.view as f32 * ch;
    }

    /// Se mueve `px` para atrás (negativo: hacia el final). `smooth`: deslizándose.
    pub fn scroll(&mut self, px: f32, ch: usize, smooth: bool, now: f64) {
        let ch = ch as f32;
        self.moved_at = now;
        if smooth {
            let max = self.term.grid.history() as f32 * ch;
            let to = (self.pos(ch) + self.pending + px).clamp(0.0, max);
            self.pending = to - self.pos(ch);
        } else {
            self.pending = 0.0;
            self.go(self.pos(ch) + px, ch);
        }
    }

    /// Va derecho al final (al escribir).
    pub fn to_bottom(&mut self) -> bool {
        let was = self.term.view != 0 || self.frac != 0.0 || self.pending != 0.0;
        (self.pending, self.frac, self.term.view) = (0.0, 0.0, 0);
        was
    }

    /// Muestra la línea `abs` a un tercio de la pantalla, si no se ve.
    pub fn reveal(&mut self, abs: usize, always: bool, now: f64) {
        let top = self.term.view_top();
        let rows = self.term.rows();
        if always || abs < top || abs >= top + rows {
            (self.pending, self.frac) = (0.0, 0.0);
            let at = if always { 1 } else { rows / 3 };
            self.term.show_line(abs, at);
            self.moved_at = now;
        }
    }

    /// Adelanta los movimientos. Devuelve si hay que seguir dibujando.
    pub fn tick(&mut self, dt: f32, cell: (usize, usize), smooth_cursor: bool, now: f64) -> bool {
        let (cw, ch) = (cell.0 as f32, cell.1 as f32);
        let mut busy = false;
        if self.pending != 0.0 {
            let step = self.pending * (1.0 - (-dt * 22.0).exp());
            if (self.pending - step).abs() < 0.5 {
                let to = self.pos(ch) + self.pending;
                self.pending = 0.0;
                self.go(to.round(), ch);
            } else {
                self.pending -= step;
                let before = self.pos(ch);
                self.go(before + step, ch);
                if step != 0.0 && self.pos(ch) == before {
                    self.pending = 0.0;
                }
            }
            self.moved_at = now;
            busy = true;
        }
        if self.term.view == 0 && self.term.grid.history() == 0 {
            self.frac = 0.0;
        }
        let (x, y) = self.term.cursor();
        let to = (x as f32 * cw, y as f32 * ch);
        let was = self.place.replace(to);
        busy |= self.trip.is_some();
        // Solo viaja al escribir: con un programa dibujando sería un mosquito por la pantalla.
        let human = now - self.typed_at < 0.25;
        if !smooth_cursor || self.term.view != 0 || self.frac != 0.0 {
            self.trip = None;
        } else if let Some(t) = &mut self.trip {
            let k = 1.0 - (-dt * 34.0).exp();
            *t = (t.0 + (to.0 - t.0) * k, t.1 + (to.1 - t.1) * k);
            if (t.0 - to.0).abs() < 0.6 && (t.1 - to.1).abs() < 0.6 {
                self.trip = None;
            }
        } else if let Some(w) = was.filter(|w| *w != to && human) {
            let k = 1.0 - (-dt.min(0.02) * 34.0).exp();
            self.trip = Some((w.0 + (to.0 - w.0) * k, w.1 + (to.1 - w.1) * k));
        }
        busy | self.trip.is_some()
    }

    /// Dónde dibujar el cursor, si no está en su celda.
    pub fn cursor_at(&self) -> Option<(f32, f32)> {
        self.trip
    }

    pub fn moving(&self) -> bool {
        self.pending != 0.0 || self.trip.is_some()
    }

    /// La celda bajo (`x`, `y`) en píxeles: línea absoluta y borde entre celdas más cercano.
    pub fn edge_at(&self, x: f32, y: f32, cell: (usize, usize)) -> (usize, usize) {
        let (l, _) = self.cell_at(x, y, cell);
        let col = ((x - self.text.x0 as f32) / cell.0 as f32).round().clamp(0.0, self.term.cols() as f32);
        (l, col as usize)
    }

    /// La línea absoluta y la columna bajo ese punto.
    pub fn cell_at(&self, x: f32, y: f32, cell: (usize, usize)) -> (usize, usize) {
        let col = ((x - self.text.x0 as f32) / cell.0 as f32).floor().clamp(0.0, (self.term.cols() - 1) as f32);
        let row = ((y - self.text.y0 as f32 - self.frac.round()) / cell.1 as f32).floor();
        let l = (self.term.view_top() as f32 + row.min((self.term.rows() - 1) as f32)).max(0.0);
        let (min, max) = self.term.grid.span();
        ((l as usize).clamp(min, max - 1), col as usize)
    }

    /// El número que está corriendo, si el intérprete avisa.
    pub fn running(&self) -> Option<u32> {
        match self.term.shell {
            Shell::Running(id) => Some(id),
            _ => None,
        }
    }

    /// ¿Se perdería algo al cerrarlo?
    pub fn busy(&self) -> bool {
        self.ended.is_none()
            && match self.term.shell {
                Shell::Running(_) => true,
                Shell::Unknown => self.proc.busy,
                _ => false,
            }
    }

    /// La carpeta donde está, si es de este equipo.
    pub fn folder(&self) -> String {
        let c = &self.term.cwd;
        if !c.is_empty() && self.proc.remote.is_none() && Path::new(c).is_dir() {
            return c.clone();
        }
        self.proc.cwd.clone()
    }

    /// Cómo se llama: lo que corre o, si nada, dónde está.
    pub fn title(&self, home: &Path) -> String {
        let t = self.term.title.trim();
        if let Some(c) = self.running().and_then(|id| self.term.command(id)) {
            // Un programa que se pone título sabe mejor qué está haciendo.
            return if self.term.in_alt() && !t.is_empty() { t.into() } else { c.text.clone() };
        }
        if self.term.shell == Shell::Unknown && !t.is_empty() {
            return t.into();
        }
        let cwd = self.term.cwd.as_str();
        let cwd = if cwd.is_empty() { self.proc.cwd.as_str() } else { cwd };
        let name = short_path(cwd, home);
        let name = if name.is_empty() { self.proc.name.clone() } else { name };
        match &self.proc.remote {
            Some(r) => format!("{r}: {name}"),
            None => name,
        }
    }
}

/// El último tramo de un camino, con «~» para la carpeta personal.
pub fn short_path(cwd: &str, home: &Path) -> String {
    let p = Path::new(cwd);
    if p == home {
        return "~".into();
    }
    p.file_name().map_or(cwd.to_string(), |n| n.to_string_lossy().into_owned())
}
