//! Una ventana de la terminal: pestañas, paneles y lo que flota encima. No sabe nada de Wayland ni
//! de X11: recibe lo que pasa, dibuja en una imagen y pide lo demás con `Cmd`.

pub mod demo;
mod draw;
mod input;
#[cfg(test)]
pub mod tests;

use crate::actions::{Action, Keymap};
use crate::chrome::{self, ButtonStyle, Chrome, ResizeEdge};
use crate::config::{Bell, Config, OpenWith};
use crate::field::Field;
use crate::geom::Rect;
use crate::gfx::Res;
use crate::i18n::tr;
use crate::layout::{Dir, Divider, Node, PaneId, neighbor};
use crate::menu::{Entry, Menu, Pick};
use crate::palette::{Choice, CommandPalette, Item};
use crate::pane::{Pane, Proc};
use crate::termfont::{TermFont, Wake};
use crate::text::Fonts;
use crate::theme::{self, Palette, SystemLook};
use crate::trf;
use crate::ui::Input;
use crate::view::{Area, Tones};
use crate::xdg;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use termkyn_vt::Term;
use termkyn_vt::select::Selection;
use termkyn_vt::term::{Decoders, Event, Progress};
use tiny_skia::Pixmap;

/// Lo que la ventana le pide al programa.
#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    /// Abrir un intérprete (o `argv`) para ese panel.
    Spawn {
        pane: PaneId,
        cwd: String,
        argv: Vec<String>,
        size: Size,
    },
    Write(PaneId, Vec<u8>),
    Resize(PaneId, Size),
    Kill(PaneId),
    Copy {
        text: String,
        primary: bool,
    },
    /// Traer lo copiado; llega después con `App::paste`.
    Ask {
        primary: bool,
    },
    Open(String),
    Save(String),
    NewWindow(String),
    Settings,
    Notify {
        title: String,
        body: String,
        pane: PaneId,
    },
    Title(String),
    Minimize,
    Maximize,
    Fullscreen,
    Close,
    Move,
    Resizing(ResizeEdge),
    /// La última carpeta y las pestañas abiertas cambiaron (para volver a abrirlas).
    Session,
    // De la ventana de ajustes.
    Config(Box<Config>),
    /// Mostrar o esconder la desplegable.
    DropDown,
    Install,
    Uninstall,
    /// Que sea la terminal que abre el escritorio.
    MainTerminal,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
    pub w: u16,
    pub h: u16,
}

impl Size {
    /// El de tantas columnas y filas, con celdas de ese tamaño.
    pub fn of((cols, rows): (usize, usize), (cw, ch): (usize, usize)) -> Size {
        let n = |v: usize| v.min(65535) as u16;
        Size { cols: n(cols), rows: n(rows), w: n(cols * cw), h: n(rows * ch) }
    }
}

/// La forma del puntero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Pointer {
    #[default]
    Arrow,
    Text,
    Hand,
    Grabbing,
    Cols,
    Rows,
    Edge(Edge),
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Edge {
    N,
    S,
    E,
    W,
    Ne,
    Nw,
    Se,
    Sw,
}

pub struct Tab {
    pub id: u64,
    pub root: Node,
    pub focus: PaneId,
    /// El panel con foco ocupa todo.
    pub zoomed: bool,
    /// Se escribe en todos a la vez.
    pub all: bool,
    pub name: Option<String>,
    /// Dónde se dibuja (para que se deslice al cambiar de lugar).
    x: f32,
    w: f32,
}

/// Lo que se abre encima de todo y toma el teclado.
enum Modal {
    Menu(Menu),
    Palette(Box<CommandPalette>),
    Ask(Dialog),
    /// Letras sobre cada enlace a la vista.
    Links(Vec<(String, termkyn_vt::select::Link)>, String),
}

/// Una pregunta con dos botones.
struct Dialog {
    title: String,
    text: Vec<String>,
    /// Lo que se va a pegar, o dónde escribir un nombre.
    sample: Option<String>,
    field: Option<Field>,
    yes: String,
    danger: bool,
    then: Then,
    focus_yes: bool,
    t0: f64,
}

#[derive(Clone, Debug, PartialEq)]
enum Then {
    Paste(Vec<PaneId>, String),
    ClosePane(PaneId),
    CloseTab(u64),
    CloseWindow,
    CloseOthers(u64),
    Rename(u64),
}

/// La búsqueda en el panel.
struct Find {
    pane: PaneId,
    field: Field,
    /// Cuándo se buscó por última vez y con qué contenido.
    at: f64,
    stale: bool,
}

struct Toast {
    text: String,
    glyph: &'static str,
    t0: f64,
}

impl Toast {
    /// Cuánto se queda: lo que lleva leerlo.
    fn stay(&self) -> f64 {
        (0.9 + 0.055 * self.text.chars().count() as f64).clamp(1.5, 7.0)
    }
}

/// Qué se está arrastrando.
#[derive(Clone, Debug, PartialEq)]
enum Drag {
    Select(PaneId),
    Divider(Divider),
    Bar(PaneId, f32),
    Tab {
        id: u64,
        grab: f32,
        moved: bool,
    },
    /// El programa recibe el mouse.
    App(PaneId),
    /// La barra de arriba: a la primera que se corre, se mueve la ventana.
    Window,
    Modal,
}

pub struct App {
    pub cfg: Config,
    pub sys: SystemLook,
    pub keys: Keymap,
    pal: Palette,
    /// Los de los botones de la ventana y los menús.
    res: Res,
    font: TermFont,
    /// Cuánto se agrandó la letra en esta ventana.
    pub zoom: f32,
    wake: Option<Wake>,
    pub decoders: Option<Decoders>,
    pub chrome: Chrome,
    pub fullscreen: bool,
    /// Es el desplegable: sin botones de ventana ni bordes para estirar.
    pub dropdown: bool,
    size: (f32, f32),
    pub scale: f32,
    pm: Option<Pixmap>,
    base: draw::Base,
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub panes: HashMap<PaneId, Pane>,
    dividers: Vec<Divider>,
    modal: Option<Modal>,
    find: Option<Find>,
    toast: Option<Toast>,
    ui: Input,
    mods: termkyn_vt::keys::Mods,
    drag: Option<Drag>,
    clicks: (f64, f32, f32, u32),
    pub pointer: Pointer,
    hidden_pointer: bool,
    /// El comando bajo el puntero.
    hover_command: Option<(PaneId, u32)>,
    wheel: f32,
    tab_scroll: f32,
    preedit: String,
    cmds: Vec<Cmd>,
    damage: Vec<Area>,
    /// Qué hay que volver a hacer.
    dirty: draw::Dirty,
    last: f64,
    now: f64,
    blink_on: bool,
    typing: bool,
    title: String,
    home: PathBuf,
    /// Dónde se dibujó cada cosa que flota.
    over: Vec<Rect>,
    buttons: Vec<(Rect, input::Spot)>,
    hover_spot: Option<input::Spot>,
    hover_since: f64,
    /// Ya se hizo clic: el cartelito con el nombre no vuelve hasta salir del botón.
    tip_done: bool,
    /// La barra de desplazamiento bajo el puntero.
    hover_bar: Option<PaneId>,
    pressed: Option<input::Spot>,
    pressed_link: Option<termkyn_vt::select::Link>,
    /// El botón del mouse que está apretado, y la última celda que se le dijo al programa.
    held: Option<termkyn_vt::keys::Button>,
    last_cell: Option<(PaneId, (usize, usize))>,
    /// Donde van las pestañas.
    strip: Rect,
    /// ¿Hay lugar para el «+»?
    roomy: bool,
    /// Los comandos ya usados, del más nuevo al más viejo.
    pub used: Vec<String>,
}

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl App {
    pub fn new(cfg: Config, sys: SystemLook, fonts: Fonts, wake: Option<Wake>) -> App {
        let pal = Palette::over_terminal(&cfg, &sys);
        let font = TermFont::new(&cfg.text, cfg.text.size, 1.0, wake.clone());
        let mut a = App {
            keys: Keymap::new(&cfg),
            pal,
            res: Res::new(fonts),
            font,
            zoom: 1.0,
            wake,
            decoders: None,
            chrome: Chrome { top: chrome::TABS_H, ..Chrome::default() },
            fullscreen: false,
            dropdown: false,
            size: (0.0, 0.0),
            scale: 1.0,
            pm: None,
            base: draw::Base::default(),
            tabs: Vec::new(),
            active: 0,
            panes: HashMap::new(),
            dividers: Vec::new(),
            modal: None,
            find: None,
            toast: None,
            ui: Input::default(),
            mods: termkyn_vt::keys::Mods::default(),
            drag: None,
            clicks: (-9.0, 0.0, 0.0, 0),
            pointer: Pointer::Arrow,
            hidden_pointer: false,
            hover_command: None,
            wheel: 0.0,
            tab_scroll: 0.0,
            preedit: String::new(),
            cmds: Vec::new(),
            damage: Vec::new(),
            dirty: draw::Dirty::default(),
            last: 0.0,
            now: 0.0,
            blink_on: true,
            typing: true,
            title: String::new(),
            home: xdg::home(),
            over: Vec::new(),
            buttons: Vec::new(),
            hover_spot: None,
            hover_since: 0.0,
            tip_done: false,
            hover_bar: None,
            pressed: None,
            pressed_link: None,
            held: None,
            last_cell: None,
            strip: Rect::default(),
            roomy: true,
            used: Vec::new(),
            cfg,
            sys,
        };
        a.style_window();
        a
    }

    /// Lo que se pidió desde la última vez.
    pub fn take(&mut self) -> Vec<Cmd> {
        let v = std::mem::take(&mut self.cmds);
        // Un programa no arranca hasta saber cuánto mide su panel: si no, dibuja dos veces.
        let unplaced = |c: &Cmd| match c {
            Cmd::Spawn { pane, .. } => self.panes.get(pane).is_some_and(|p| p.told == (0, 0)),
            _ => false,
        };
        let (later, v): (Vec<Cmd>, Vec<Cmd>) = v.into_iter().partition(unplaced);
        self.cmds = later;
        v
    }

    /// El tamaño justo para tantas columnas y filas, con el marco.
    pub fn natural(&self, cols: usize, rows: usize) -> (f32, f32) {
        let f = TermFont::new(&self.cfg.text, self.cfg.text.size, 1.0, None);
        let (l, t, r, b) = self.paddings();
        let m = 2.0 * self.chrome.margin();
        ((cols * f.m.w) as f32 + l + r + m, (rows * f.m.h) as f32 + t + b + self.bar_h().max(chrome::TABS_H) + m)
    }

    /// Cambió la configuración o el aspecto del sistema.
    pub fn set_config(&mut self, cfg: Config, sys: SystemLook) {
        let font = cfg.text.font != self.cfg.text.font
            || cfg.text.size != self.cfg.text.size
            || cfg.text.line_height != self.cfg.text.line_height
            || cfg.text.ligatures != self.cfg.text.ligatures;
        let history = cfg.r#use.history != self.cfg.r#use.history;
        (self.cfg, self.sys) = (cfg, sys);
        self.keys = Keymap::new(&self.cfg);
        self.pal = Palette::over_terminal(&self.cfg, &self.sys);
        if font {
            self.remake_font();
        }
        let colors = theme::terminal(&self.cfg, &self.sys);
        for p in self.panes.values_mut() {
            p.term.set_theme(colors.clone());
            if history {
                p.term.set_history(self.cfg.r#use.history as usize);
            }
            let reply = std::mem::take(&mut p.term.reply);
            if !reply.is_empty() {
                self.cmds.push(Cmd::Write(p.id, reply));
            }
        }
        self.style_window();
        self.dirty.everything();
    }

    fn style_window(&mut self) {
        self.chrome.style = ButtonStyle::of(self.cfg.general.window_buttons);
        (self.chrome.can_minimize, self.chrome.can_maximize) = (!self.dropdown, !self.dropdown);
    }

    fn remake_font(&mut self) {
        let size = (self.cfg.text.size * self.zoom).clamp(5.0, 72.0);
        self.font = TermFont::new(&self.cfg.text, size, self.scale, self.wake.clone());
        self.dirty.layout = true;
        self.dirty.everything();
    }

    /// Nuevo tamaño (en puntos lógicos, con el margen de la sombra) y escala.
    pub fn resize(&mut self, w: f32, h: f32, scale: f32) {
        if self.size == (w, h) && self.scale == scale && self.pm.is_some() {
            return;
        }
        let rescale = self.scale != scale;
        (self.size, self.scale) = ((w, h), scale);
        let px = |v: f32| (v * scale).round().max(1.0) as u32;
        self.pm = Pixmap::new(px(w), px(h));
        if rescale {
            self.remake_font();
        }
        self.dirty.layout = true;
        self.dirty.everything();
    }

    /// Cambió algo del marco (foco, maximizada, quién lo dibuja).
    pub fn window_changed(&mut self) {
        self.dirty.layout = true;
        self.dirty.everything();
    }

    pub fn set_focus(&mut self, on: bool) {
        if self.chrome.active == on {
            return;
        }
        self.chrome.active = on;
        self.hidden_pointer = false;
        if !on {
            self.ui.pos = None;
            self.mods = termkyn_vt::keys::Mods::default();
            self.preedit.clear();
        }
        if let Some(p) = self.current_mut() {
            p.alert = false;
            if p.term.modes.focus {
                let (id, b) = (p.id, if on { b"\x1b[I".to_vec() } else { b"\x1b[O".to_vec() });
                self.cmds.push(Cmd::Write(id, b));
            }
        }
        self.blink_on = true;
        self.dirty.everything();
    }

    // ------------------------------------------------------------ pestañas y paneles

    pub fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    pub fn current(&self) -> Option<&Pane> {
        self.panes.get(&self.tab()?.focus)
    }

    fn current_mut(&mut self) -> Option<&mut Pane> {
        let id = self.tab()?.focus;
        self.panes.get_mut(&id)
    }

    fn new_pane(&mut self, cwd: String, argv: Vec<String>) -> PaneId {
        let id = next_id();
        let mut t = Term::new(80, 24, self.cfg.r#use.history as usize);
        t.set_theme(theme::terminal(&self.cfg, &self.sys));
        t.decoders = self.decoders;
        let mut p = Pane::new(id, t, self.now);
        p.proc.cwd.clone_from(&cwd);
        self.panes.insert(id, p);
        // Con el tamaño que le toque: se manda al acomodar los paneles.
        self.cmds.push(Cmd::Spawn { pane: id, cwd, argv, size: Size::default() });
        self.dirty.layout = true;
        self.dirty.everything();
        id
    }

    /// Abre una pestaña. Con `cwd` vacío, donde diga la configuración.
    pub fn open_tab(&mut self, cwd: String, argv: Vec<String>) -> PaneId {
        let cwd = if cwd.is_empty() && self.cfg.tabs.open_in == OpenWith::Same {
            self.current().map(Pane::folder).unwrap_or_default()
        } else {
            cwd
        };
        let pane = self.new_pane(cwd, argv);
        let tab = Tab {
            id: next_id(),
            root: Node::Leaf(pane),
            focus: pane,
            zoomed: false,
            all: false,
            name: None,
            x: f32::NAN,
            w: 0.0,
        };
        let at = (self.active + 1).min(self.tabs.len());
        self.tabs.insert(at, tab);
        self.select_tab(at);
        self.cmds.push(Cmd::Session);
        pane
    }

    /// Las pestañas de la última vez.
    pub fn open_session(&mut self, tabs: Vec<(String, Option<String>)>) {
        for (cwd, name) in tabs.into_iter().take(50) {
            self.open_tab(cwd, Vec::new());
            if let Some(t) = self.tabs.get_mut(self.active) {
                t.name = name;
            }
        }
        self.select_tab(0);
    }

    pub fn select_tab(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        let old = self.current().filter(|p| p.term.modes.focus).map(|p| p.id);
        self.active = i;
        if self.find.as_ref().is_some_and(|f| !self.tabs[i].root.leaves().contains(&f.pane)) {
            self.find = None;
        }
        let new = self.current_mut().and_then(|p| {
            p.alert = false;
            p.term.modes.focus.then_some(p.id)
        });
        if old != new && self.chrome.active {
            self.cmds.extend(old.map(|id| Cmd::Write(id, b"\x1b[O".to_vec())));
            self.cmds.extend(new.map(|id| Cmd::Write(id, b"\x1b[I".to_vec())));
        }
        for id in self.tabs[i].root.leaves() {
            if let Some(p) = self.panes.get_mut(&id) {
                p.alert = false;
                p.view.forget();
            }
        }
        self.hover_command = None;
        self.dirty.layout = true;
        self.dirty.everything();
    }

    fn focus_pane(&mut self, id: PaneId) {
        let Some(t) = self.tabs.get_mut(self.active).filter(|t| t.focus != id) else { return };
        let old = std::mem::replace(&mut t.focus, id);
        let zoomed = t.zoomed;
        for (p, b) in [(old, b"\x1b[O"), (id, b"\x1b[I")] {
            if self.panes.get(&p).is_some_and(|p| p.term.modes.focus) && self.chrome.active {
                self.cmds.push(Cmd::Write(p, b.to_vec()));
            }
        }
        if let Some(p) = self.panes.get_mut(&id) {
            p.alert = false;
        }
        self.dirty.layout |= zoomed;
        self.dirty.everything();
    }

    fn split(&mut self, side: bool) {
        let Some(at) = self.tab().map(|t| t.focus) else { return };
        let cwd = match self.cfg.tabs.open_in {
            OpenWith::Same => self.current().map(Pane::folder).unwrap_or_default(),
            OpenWith::Home => String::new(),
        };
        let new = self.new_pane(cwd, Vec::new());
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.root.split(at, new, side);
            (t.focus, t.zoomed) = (new, false);
        }
    }

    /// Saca un panel (terminó, o se cerró). Con el último se va la pestaña, y con la última, la
    /// ventana.
    pub fn remove_pane(&mut self, id: PaneId) {
        let Some(i) = self.tabs.iter().position(|t| t.root.leaves().contains(&id)) else { return };
        if self.panes.remove(&id).is_some_and(|p| p.ended.is_none()) {
            self.cmds.push(Cmd::Kill(id));
        }
        if self.find.as_ref().is_some_and(|f| f.pane == id) {
            self.find = None;
        }
        if matches!(&self.drag, Some(Drag::Select(p) | Drag::App(p) | Drag::Bar(p, _)) if *p == id) {
            self.drag = None;
        }
        self.hover_command = None;
        let t = &mut self.tabs[i];
        let next = t.root.leaves().into_iter().rfind(|p| *p != id);
        match std::mem::replace(&mut t.root, Node::Leaf(id)).remove(id) {
            Some(root) => {
                t.root = root;
                t.zoomed = false;
                if t.focus == id {
                    t.focus = next.unwrap_or(id);
                }
                if t.root.leaves().len() < 2 {
                    t.all = false;
                }
            }
            None => {
                self.tabs.remove(i);
                if self.tabs.is_empty() {
                    self.cmds.push(Cmd::Close);
                    return;
                }
                let a = if i < self.active || self.active >= self.tabs.len() { self.active - 1 } else { self.active };
                self.select_tab(a);
            }
        }
        self.dirty.layout = true;
        self.dirty.everything();
        self.cmds.push(Cmd::Session);
    }

    fn close_tab(&mut self, id: u64) {
        let Some(t) = self.tabs.iter().find(|t| t.id == id) else { return };
        for p in t.root.leaves() {
            self.remove_pane(p);
        }
    }

    fn working(&self, panes: &[PaneId]) -> Vec<String> {
        let busy = panes.iter().filter_map(|p| self.panes.get(p)).filter(|p| p.busy());
        busy.map(|p| p.title(&self.home)).collect()
    }

    /// Cierra, o pregunta si hay algo trabajando.
    fn close_asking(&mut self, then: Then) {
        let panes: Vec<PaneId> = match &then {
            Then::ClosePane(p) => vec![*p],
            Then::CloseTab(id) => self.tabs.iter().filter(|t| t.id == *id).flat_map(|t| t.root.leaves()).collect(),
            Then::CloseOthers(id) => self.tabs.iter().filter(|t| t.id != *id).flat_map(|t| t.root.leaves()).collect(),
            _ => self.tabs.iter().flat_map(|t| t.root.leaves()).collect(),
        };
        let busy = if self.cfg.tabs.confirm { self.working(&panes) } else { Vec::new() };
        if busy.is_empty() {
            self.finish(then, None);
            return;
        }
        let text = if busy.len() == 1 {
            vec![trf!("Todavía está trabajando: {}", busy[0])]
        } else {
            vec![trf!("Hay {} programas trabajando.", busy.len())]
        };
        self.ask(Dialog {
            title: tr("¿Cerrar igual?").into(),
            text,
            sample: None,
            field: None,
            yes: tr("Cerrar").into(),
            danger: true,
            then,
            focus_yes: true,
            t0: self.now,
        });
    }

    /// El botón de cerrar la ventana (o cerrarla desde afuera).
    pub fn close_window(&mut self) {
        self.close_asking(Then::CloseWindow);
    }

    fn ask(&mut self, d: Dialog) {
        self.modal = Some(Modal::Ask(d));
        self.dirty.over = true;
    }

    /// Se aceptó una pregunta.
    fn finish(&mut self, then: Then, field: Option<String>) {
        match then {
            Then::Paste(panes, text) => self.paste_into(&panes, &text),
            Then::ClosePane(p) => self.remove_pane(p),
            Then::CloseTab(id) => self.close_tab(id),
            Then::CloseOthers(id) => {
                for t in self.tabs.iter().map(|t| t.id).filter(|t| *t != id).collect::<Vec<_>>() {
                    self.close_tab(t);
                }
            }
            Then::CloseWindow => self.cmds.push(Cmd::Close),
            Then::Rename(id) => {
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
                    t.name = field.map(|f| f.trim().to_string()).filter(|f| !f.is_empty());
                    self.dirty.bar = true;
                    self.cmds.push(Cmd::Session);
                }
            }
        }
    }

    // ------------------------------------------------------------ lo que llega de los programas

    /// Salida de un programa.
    pub fn output(&mut self, id: PaneId, data: &[u8]) {
        let shown = self.tab().is_some_and(|t| t.root.leaves().contains(&id));
        let Some(p) = self.panes.get_mut(&id) else { return };
        p.term.feed(data);
        if p.selection.is_some_and(|s| !s.still_valid(&p.term)) {
            // Se movió la pantalla, o cambió lo seleccionado.
            let keep = p.selection.filter(|s| s.end.0 < p.term.grid.top()).map(|mut s| {
                s.refresh(&p.term);
                s
            });
            p.selection = keep.or(None);
        }
        if self.find.as_ref().is_some_and(|f| f.pane == id) {
            self.find.iter_mut().for_each(|f| f.stale = true);
        }
        let reply = std::mem::take(&mut p.term.reply);
        if !reply.is_empty() {
            self.cmds.push(Cmd::Write(id, reply));
        }
        let events = std::mem::take(&mut p.term.events);
        for e in events {
            self.event(id, e, shown);
        }
        self.dirty.text |= shown;
    }

    fn event(&mut self, id: PaneId, e: Event, shown: bool) {
        let seen = self.chrome.active && self.tab().is_some_and(|t| t.focus == id);
        self.dirty.bar = true;
        let now = self.now;
        let Some(p) = self.panes.get_mut(&id) else { return };
        match e {
            Event::Title(_) | Event::Progress(_) => {}
            Event::Cwd(_) => self.cmds.push(Cmd::Session),
            Event::Colors => p.view.forget(),
            Event::Bell => match self.cfg.r#use.bell {
                Bell::None => {}
                Bell::Flash => p.flash = now,
                Bell::Mark => p.alert = !seen,
            },
            Event::Copy(text, primary) => self.cmds.push(Cmd::Copy { text, primary }),
            Event::Notify { title, body } => {
                p.alert = !seen;
                if !seen {
                    let title = if title.is_empty() { p.title(&self.home) } else { title };
                    self.cmds.push(Cmd::Notify { title, body, pane: id });
                }
            }
            Event::CommandStarted(n) => {
                if let Some(c) = p.term.command(n).map(|c| c.text.trim().to_string()).filter(|c| !c.is_empty()) {
                    self.used.retain(|u| *u != c);
                    self.used.insert(0, c);
                    self.used.truncate(400);
                }
            }
            Event::CommandDone(n) => {
                let Some(c) = p.term.command(n) else { return };
                let took = c.took.unwrap_or_default();
                let k = &self.cfg.commands;
                if !seen && took.as_secs_f32() >= k.notify_secs {
                    p.alert = !shown || !self.chrome.active;
                    if k.notify && !self.chrome.active {
                        let time = crate::view::duration(took);
                        let body = match c.exit {
                            Some(0) | None => trf!("Terminó bien, en {}.", time),
                            Some(e) => trf!("Terminó con el error {}, en {}.", e, time),
                        };
                        self.cmds.push(Cmd::Notify { title: c.text.clone(), body, pane: id });
                    }
                }
            }
        }
    }

    /// Terminó el programa de un panel.
    pub fn ended(&mut self, id: PaneId, code: i32) {
        let now = self.now;
        let Some(p) = self.panes.get_mut(&id) else { return };
        p.ended = Some(code);
        // Si no llegó a arrancar, que se vea por qué.
        if code != 0 && now - p.born < 2.0 {
            let text = trf!("El programa terminó con el error {}. Con Entrar se cierra.", code);
            p.term.feed(format!("\r\n\x1b[2m{text}\x1b[0m\x1b[?25l").as_bytes());
            self.dirty.text = true;
            return;
        }
        self.remove_pane(id);
    }

    /// Lo que se averiguó del programa que corre.
    pub fn set_proc(&mut self, id: PaneId, proc: Proc) {
        if let Some(p) = self.panes.get_mut(&id).filter(|p| p.proc != proc) {
            p.proc = proc;
            self.dirty.bar = true;
        }
    }

    /// Muestra ese panel (al tocar un aviso).
    pub fn show_pane(&mut self, id: PaneId) {
        if let Some(i) = self.tabs.iter().position(|t| t.root.leaves().contains(&id)) {
            self.select_tab(i);
            self.focus_pane(id);
        }
    }

    // ------------------------------------------------------------ copiar y pegar

    /// Los paneles que reciben lo que se escribe.
    fn targets(&self) -> Vec<PaneId> {
        match self.tab() {
            Some(t) if t.all => t.root.leaves(),
            Some(t) => vec![t.focus],
            None => Vec::new(),
        }
    }

    /// Llegó lo copiado.
    pub fn paste(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if let Some(Modal::Palette(_) | Modal::Ask(_)) = self.modal {
            self.ui.type_str(text.lines().next().unwrap_or_default());
            self.dirty.over = true;
            return;
        }
        if self.find_focused() {
            self.ui.type_str(text.lines().next().unwrap_or_default());
            self.dirty.over = true;
            return;
        }
        let to = self.targets();
        let body = text.trim_end_matches(['\n', '\r']);
        let lines = body.lines().count();
        // Un programa que sabe que es un pegado no ejecuta nada; el intérprete con varias líneas, tampoco.
        let safe = to.iter().all(|p| self.panes.get(p).is_some_and(|p| p.term.modes.paste || p.term.in_alt()));
        if self.cfg.r#use.paste_warning && (lines > 1 || text.len() > body.len()) && !safe {
            let sample: String = body.lines().take(7).map(|l| format!("{l}\n")).collect();
            let title = if lines == 1 { tr("¿Pegar y ejecutar?").into() } else { trf!("¿Pegar {} líneas?", lines) };
            self.ask(Dialog {
                title,
                text: vec![tr("Cada línea se ejecuta apenas se pega.").into()],
                sample: Some(sample),
                field: None,
                yes: tr("Pegar").into(),
                danger: false,
                then: Then::Paste(to, text.into()),
                focus_yes: true,
                t0: self.now,
            });
            return;
        }
        self.paste_into(&to, text);
    }

    fn paste_into(&mut self, panes: &[PaneId], text: &str) {
        for id in panes {
            if let Some(p) = self.panes.get_mut(id) {
                let b = termkyn_vt::keys::paste(text, &p.term.modes);
                p.to_bottom();
                p.selection = None;
                self.cmds.push(Cmd::Write(*id, b));
            }
        }
        self.dirty.text = true;
    }

    fn copy(&mut self) -> bool {
        let Some(p) = self.current_mut() else { return false };
        let Some(s) = p.selection.take().filter(|s| !s.is_empty()) else { return false };
        let text = s.text(&p.term);
        if text.is_empty() {
            return false;
        }
        self.cmds.push(Cmd::Copy { text, primary: false });
        self.say(tr("Copiado"), "copy");
        self.dirty.text = true;
        true
    }

    fn copy_text(&mut self, text: String) {
        if !text.is_empty() {
            self.cmds.push(Cmd::Copy { text, primary: false });
            self.say(tr("Copiado"), "copy");
        }
    }

    pub fn say(&mut self, text: &str, glyph: &'static str) {
        self.toast = Some(Toast { text: text.into(), glyph, t0: self.now });
        self.dirty.over = true;
    }

    // ------------------------------------------------------------ acciones

    /// Hace algo. `false`: ahora no se puede (y la tecla es para el programa).
    pub fn act(&mut self, a: Action) -> bool {
        use Action::*;
        let alt = self.current().is_some_and(|p| p.term.in_alt());
        let panes = self.tab().map_or(0, |t| t.root.leaves().len());
        let ch = self.font.m.h as f32;
        match a {
            NewTab => {
                self.open_tab(String::new(), Vec::new());
            }
            NewWindow => {
                let cwd = self.current().map(Pane::folder).unwrap_or_default();
                self.cmds.push(Cmd::NewWindow(cwd));
            }
            SplitRight => self.split(true),
            SplitDown => self.split(false),
            Close => {
                if let Some(id) = self.tab().map(|t| t.focus) {
                    self.close_asking(Then::ClosePane(id));
                }
            }
            Copy => {
                if !self.copy() {
                    self.say(tr("No hay nada seleccionado"), "info");
                }
            }
            Paste => self.cmds.push(Cmd::Ask { primary: false }),
            PastePrimary => self.cmds.push(Cmd::Ask { primary: true }),
            SelectAll => {
                if let Some(p) = self.current_mut() {
                    let (a, b) = p.term.grid.span();
                    let last =
                        (a..b).rev().find(|l| p.term.grid.line(*l).is_some_and(|r| r.text_len() > 0)).unwrap_or(a);
                    let end = p.term.grid.line(last).map_or(0, |r| r.text_len());
                    p.selection = Some(Selection::range(&p.term, (a, 0), (last, end)));
                    self.dirty.text = true;
                }
            }
            Find => self.open_find(),
            Palette => self.open_palette(),
            CopyOutput => {
                let out = self.current().and_then(|p| {
                    let c = p.term.commands.iter().rev().find(|c| c.took.is_some())?;
                    p.term.command_output(c.id)
                });
                match out {
                    Some(t) if !t.trim().is_empty() => self.copy_text(t),
                    _ => self.say(tr("Todavía no hay ninguna salida para copiar"), "info"),
                }
            }
            Links => self.open_links(),
            PrevCommand | NextCommand => {
                let now = self.now;
                let Some(p) = self.current_mut().filter(|_| !alt) else { return false };
                let top = p.term.view_top();
                let at = if p.term.view == 0 && a == PrevCommand { top + p.term.rows() } else { top + 1 };
                let to = p.term.prompt_near(at, a == PrevCommand);
                match to {
                    Some(l) => p.reveal(l, true, now),
                    None if a == NextCommand => {
                        p.to_bottom();
                    }
                    None => return false,
                }
                self.dirty.text = true;
            }
            Clear => {
                let Some(p) = self.current_mut().filter(|_| !alt) else { return false };
                p.term.clear_all();
                p.selection = None;
                p.to_bottom();
                // Sin saber dónde está el aviso, que lo vuelva a mostrar el intérprete.
                if p.term.shell == termkyn_vt::term::Shell::Unknown {
                    let id = p.id;
                    self.cmds.push(Cmd::Write(id, b"\x0c".to_vec()));
                }
                self.dirty.text = true;
            }
            Reset => {
                if let Some(p) = self.current_mut() {
                    p.term.reset();
                    p.to_bottom();
                    self.dirty.text = true;
                }
            }
            ZoomPane => {
                if panes < 2 {
                    return false;
                }
                if let Some(t) = self.tabs.get_mut(self.active) {
                    t.zoomed = !t.zoomed;
                }
                self.dirty.layout = true;
                self.dirty.everything();
            }
            Broadcast => {
                if panes < 2 {
                    self.say(tr("Hace falta más de un panel"), "info");
                    return true;
                }
                let Some(t) = self.tabs.get_mut(self.active) else { return false };
                t.all = !t.all;
                let text =
                    if t.all { tr("Se escribe en todos los paneles") } else { tr("Se escribe en un solo panel") };
                self.say(text, "broadcast");
                self.dirty.everything();
            }
            FocusLeft => return self.walk(Dir::Left),
            FocusRight => return self.walk(Dir::Right),
            FocusUp => return self.walk(Dir::Up),
            FocusDown => return self.walk(Dir::Down),
            GrowLeft => return self.nudge(Dir::Left),
            GrowRight => return self.nudge(Dir::Right),
            GrowUp => return self.nudge(Dir::Up),
            GrowDown => return self.nudge(Dir::Down),
            NextTab | PrevTab => {
                let n = self.tabs.len();
                if n < 2 {
                    return false;
                }
                self.select_tab((self.active + if a == NextTab { 1 } else { n - 1 }) % n);
            }
            MoveTabLeft | MoveTabRight => {
                let n = self.tabs.len();
                let to = if a == MoveTabRight { self.active + 1 } else { self.active.wrapping_sub(1) };
                if n < 2 || to >= n {
                    return false;
                }
                self.tabs.swap(self.active, to);
                self.active = to;
                self.dirty.bar = true;
                self.cmds.push(Cmd::Session);
            }
            RenameTab => {
                let Some((id, name)) = self.tab().map(|t| (t.id, t.name.clone())) else { return false };
                let now = name.unwrap_or_else(|| self.tab_title(self.active));
                self.ask(Dialog {
                    title: tr("Nombre de la pestaña").into(),
                    text: vec![tr("Vacío, vuelve a ser el de siempre.").into()],
                    sample: None,
                    field: Some(Field::new(&now)),
                    yes: tr("Guardar").into(),
                    danger: false,
                    then: Then::Rename(id),
                    focus_yes: true,
                    t0: self.now,
                });
            }
            Tab1 | Tab2 | Tab3 | Tab4 | Tab5 | Tab6 | Tab7 | Tab8 | LastTab => {
                let n = self.tabs.len();
                let i = a.tab().unwrap_or(n.saturating_sub(1));
                if n < 2 || i >= n {
                    return false;
                }
                self.select_tab(i);
            }
            PageUp | PageDown | Top | Bottom => {
                if alt {
                    return false;
                }
                let (now, smooth) = (self.now, self.cfg.r#use.smooth_scroll);
                let Some(p) = self.current_mut() else { return false };
                let page = (p.term.rows().saturating_sub(2)).max(1) as f32 * ch;
                let all = p.term.grid.history() as f32 * ch + page;
                let by = match a {
                    PageUp => page,
                    PageDown => -page,
                    Top => all,
                    _ => -all,
                };
                p.scroll(by, ch as usize, smooth, now);
                self.dirty.text = true;
            }
            Bigger => self.set_zoom(self.zoom * 1.1),
            Smaller => self.set_zoom(self.zoom / 1.1),
            NormalSize => self.set_zoom(1.0),
            Fullscreen => self.cmds.push(Cmd::Fullscreen),
            OpenFolder => {
                if let Some(d) = self.current().map(Pane::folder).filter(|d| !d.is_empty()) {
                    self.cmds.push(Cmd::Open(d));
                }
            }
            SaveText => {
                if let Some(t) = self.current().map(|p| p.term.all_text()) {
                    self.cmds.push(Cmd::Save(t));
                }
            }
            Settings => self.cmds.push(Cmd::Settings),
        }
        true
    }

    fn walk(&mut self, d: Dir) -> bool {
        let Some(t) = self.tab() else { return false };
        let (panes, _) = t.root.place(self.body());
        let Some(id) = neighbor(&panes, t.focus, d) else { return false };
        self.focus_pane(id);
        true
    }

    fn nudge(&mut self, d: Dir) -> bool {
        let area = self.body();
        let px = 24.0;
        let Some(t) = self.tabs.get_mut(self.active).filter(|t| !t.zoomed) else { return false };
        let focus = t.focus;
        let did = t.root.nudge(focus, d, area, px);
        self.dirty.layout |= did;
        if did {
            self.dirty.everything();
        }
        did
    }

    fn set_zoom(&mut self, z: f32) {
        let z = if (z - 1.0).abs() < 0.04 { 1.0 } else { z.clamp(0.4, 4.0) };
        if z != self.zoom {
            self.zoom = z;
            self.remake_font();
        }
        let text = crate::i18n::percent(self.zoom * 100.0);
        self.say(&text, if z < 1.0 { "zoom-out" } else { "zoom-in" });
    }

    fn pick(&mut self, p: Pick) {
        match p {
            Pick::Do(a) => {
                self.act(a);
            }
            Pick::OpenLink(l) => self.open_link(&l),
            Pick::CopyText(t) => self.copy_text(t),
            Pick::Again(id) => {
                let Some(p) = self.current_mut() else { return };
                let Some(text) = p.term.command(id).map(|c| c.text.clone()) else { return };
                let pane = p.id;
                p.to_bottom();
                let mut b = termkyn_vt::keys::paste(&text, &p.term.modes);
                b.push(b'\r');
                self.cmds.push(Cmd::Write(pane, b));
                self.dirty.text = true;
            }
            Pick::CopyCommand(id) => {
                let t = self.current().and_then(|p| p.term.command(id)).map(|c| c.text.clone());
                self.copy_text(t.unwrap_or_default());
            }
            Pick::CopyResult(id) => match self.current().and_then(|p| p.term.command_output(id)) {
                Some(t) if !t.trim().is_empty() => self.copy_text(t),
                _ => self.say(tr("Ese comando no mostró nada"), "info"),
            },
            Pick::CloseOthers => {
                if let Some(id) = self.tab().map(|t| t.id) {
                    self.close_asking(Then::CloseOthers(id));
                }
            }
            Pick::Shut => {}
        }
    }

    // ------------------------------------------------------------ lo que se abre encima

    fn open_menu(&mut self, entries: Vec<Entry>, at: (f32, f32)) {
        let area = self.chrome.window(self.size.0, self.size.1);
        self.modal = Some(Modal::Menu(Menu::new(entries, at, area, &self.res.fonts, self.now)));
        (self.ui.just_pressed, self.ui.right_pressed, self.ui.press_pos) = (false, false, None);
        self.dirty.over = true;
    }

    /// El menú del clic derecho en el texto.
    fn pane_menu(&mut self, at: (f32, f32), link: Option<termkyn_vt::select::Link>, command: Option<u32>) {
        let Some(p) = self.current() else { return };
        let k = &self.keys;
        let mut v = Vec::new();
        if let Some(l) = link {
            let label = if l.url { tr("Abrir el enlace") } else { tr("Abrir el archivo") };
            v.push(Entry::new(label, "globe", Pick::OpenLink(l.clone())));
            v.push(Entry::new(tr("Copiar el enlace"), "link", Pick::CopyText(l.target)));
            v.push(Entry::Separator);
        }
        v.push(Entry::action(Action::Copy, k).only_if(p.selection.is_some_and(|s| !s.is_empty())));
        v.push(Entry::action(Action::Paste, k));
        v.push(Entry::action(Action::SelectAll, k));
        if let Some(id) = command.filter(|id| p.term.command(*id).is_some_and(|c| c.took.is_some())) {
            v.push(Entry::Separator);
            v.push(Entry::new(tr("Copiar la salida"), "copy-out", Pick::CopyResult(id)));
            v.push(Entry::new(tr("Copiar el comando"), "copy", Pick::CopyCommand(id)));
            v.push(Entry::new(tr("Repetir el comando"), "repeat", Pick::Again(id)));
        }
        v.push(Entry::Separator);
        v.push(Entry::action(Action::SplitRight, k));
        v.push(Entry::action(Action::SplitDown, k));
        if self.tab().is_some_and(|t| t.root.leaves().len() > 1) {
            v.push(Entry::action(Action::ZoomPane, k));
            v.push(Entry::action(Action::Broadcast, k).checked(self.tab().is_some_and(|t| t.all)));
        }
        v.push(Entry::Separator);
        v.push(Entry::action(Action::Find, k));
        v.push(Entry::action(Action::OpenFolder, k).only_if(!p.folder().is_empty()));
        v.push(Entry::Separator);
        v.push(Entry::action(Action::Settings, k));
        v.push(Entry::action(Action::Close, k).red());
        self.open_menu(v, at);
    }

    /// El de los tres puntos de la barra.
    fn window_menu(&mut self, at: (f32, f32)) {
        let k = &self.keys;
        let v = vec![
            Entry::action(Action::NewTab, k),
            Entry::action(Action::NewWindow, k),
            Entry::action(Action::SplitRight, k),
            Entry::action(Action::SplitDown, k),
            Entry::Separator,
            Entry::action(Action::Palette, k),
            Entry::action(Action::Find, k),
            Entry::action(Action::SaveText, k),
            Entry::Separator,
            Entry::action(Action::Bigger, k),
            Entry::action(Action::Smaller, k),
            Entry::action(Action::NormalSize, k),
            Entry::action(Action::Fullscreen, k).checked(self.fullscreen),
            Entry::Separator,
            Entry::action(Action::Settings, k),
        ];
        self.open_menu(v, at);
    }

    fn tab_menu(&mut self, at: (f32, f32)) {
        let k = &self.keys;
        let many = self.tabs.len() > 1;
        let v = vec![
            Entry::action(Action::RenameTab, k),
            Entry::action(Action::NewTab, k),
            Entry::Separator,
            Entry::action(Action::MoveTabLeft, k).only_if(self.active > 0),
            Entry::action(Action::MoveTabRight, k).only_if(self.active + 1 < self.tabs.len()),
            Entry::Separator,
            Entry::new(tr("Cerrar las demás"), "layers", Pick::CloseOthers).only_if(many),
            Entry::action(Action::Close, k).red(),
        ];
        self.open_menu(v, at);
    }

    fn open_find(&mut self) {
        let Some(p) = self.current() else { return };
        let chosen = p.selection.map(|s| s.text(&p.term)).filter(|t| !t.is_empty() && !t.contains('\n'));
        let old = self.find.as_ref().map(|f| f.field.text.clone());
        let id = p.id;
        let text = chosen.or(old).unwrap_or_default();
        self.find = Some(Find { pane: id, field: Field::new(&text), at: -9.0, stale: true });
        self.dirty.over = true;
    }

    fn close_find(&mut self) {
        if let Some(f) = self.find.take()
            && let Some(p) = self.panes.get_mut(&f.pane)
        {
            // Lo que se estaba mirando queda seleccionado.
            let m = p.found_now.and_then(|i| p.found.get(i).copied());
            p.selection = m.map(|(a, b)| Selection::range(&p.term, a, b)).or(p.selection);
            p.found.clear();
            p.found_now = None;
        }
        self.dirty.over = true;
        self.dirty.text = true;
    }

    /// La búsqueda tiene el teclado.
    fn find_focused(&self) -> bool {
        self.modal.is_none() && self.find.as_ref().is_some_and(|f| self.tab().is_some_and(|t| t.focus == f.pane))
    }

    /// Busca de nuevo. `jump`: va a lo encontrado más cercano.
    fn search(&mut self, jump: bool) {
        let now = self.now;
        let Some(f) = &mut self.find else { return };
        let Some(p) = self.panes.get_mut(&f.pane) else { return };
        (f.at, f.stale) = (now, false);
        let was = p.found_now.and_then(|i| p.found.get(i).copied());
        p.found = p.term.find(&f.field.text, 20_000);
        // El mismo de antes o, si no está, el último que se ve o el anterior.
        let bottom = p.term.view_top() + p.term.rows();
        let same = was.filter(|_| !jump).and_then(|w| p.found.binary_search(&w).ok());
        p.found_now = same
            .or_else(|| p.found.partition_point(|m| m.0.0 < bottom).checked_sub(1))
            .or((!p.found.is_empty()).then_some(0));
        if jump && let Some(m) = p.found_now.and_then(|i| p.found.get(i)) {
            p.reveal(m.0.0, false, now);
        }
        self.dirty.text = true;
        self.dirty.over = true;
    }

    fn find_step(&mut self, back: bool) {
        let now = self.now;
        let Some(p) = self.find.as_ref().and_then(|f| self.panes.get_mut(&f.pane)) else { return };
        let n = p.found.len();
        if n == 0 {
            return;
        }
        let i = p.found_now.unwrap_or(0);
        let i = if back { (i + n - 1) % n } else { (i + 1) % n };
        p.found_now = Some(i);
        p.reveal(p.found[i].0.0, false, now);
        self.dirty.text = true;
        self.dirty.over = true;
    }

    fn open_links(&mut self) {
        let Some(p) = self.current() else { return };
        let top = p.term.view_top();
        let mut links = p.term.links_in(top, top + p.term.rows());
        links.truncate(26 * 26);
        if links.is_empty() {
            self.say(tr("No hay enlaces a la vista"), "info");
            return;
        }
        // Primero las letras más cómodas, y los de más abajo primero.
        let letters = "asdfghjklqwertyuiopzxcvbnm".chars().collect::<Vec<_>>();
        let two = links.len() > letters.len();
        let name = |i: usize| match two {
            true => [letters[i / 26], letters[i % 26]].iter().collect::<String>(),
            false => letters[i].to_string(),
        };
        let v = links.into_iter().rev().enumerate().map(|(i, l)| (name(i), l)).collect();
        self.modal = Some(Modal::Links(v, String::new()));
        self.dirty.over = true;
    }

    fn open_palette(&mut self) {
        let mut items = Vec::new();
        for (i, t) in self.tabs.iter().enumerate().filter(|(i, _)| *i != self.active) {
            items.push(Item {
                label: self.tab_title(i),
                glyph: "tab",
                hint: tr("Pestaña").into(),
                what: Choice::Tab(t.id),
                also: "pestana tab",
            });
        }
        let skip = |a: &Action| matches!(a, Action::Palette) || a.tab().is_some() || *a == Action::LastTab;
        for a in Action::ALL.iter().filter(|a| !skip(a)) {
            items.push(Item {
                label: a.label().into(),
                glyph: a.glyph(),
                hint: self.keys.of(*a).map(|c| c.label()).unwrap_or_default(),
                what: Choice::Pick(Pick::Do(*a)),
                also: "",
            });
        }
        for h in ssh_hosts() {
            items.push(Item {
                label: trf!("Conectarse a {}", h),
                glyph: "server",
                hint: "ssh".into(),
                what: Choice::Run(vec!["ssh".into(), h]),
                also: "ssh conexion",
            });
        }
        for c in self.used.iter().filter(|c| !c.contains('\n')).take(200) {
            items.push(Item {
                label: c.clone(),
                glyph: "history",
                hint: tr("Ya usado").into(),
                what: Choice::Type(c.clone()),
                also: "",
            });
        }
        let area = self.chrome.window(self.size.0, self.size.1);
        self.modal = Some(Modal::Palette(Box::new(CommandPalette::new(items, area, self.now))));
        self.dirty.over = true;
    }

    fn choose(&mut self, c: Choice) {
        match c {
            Choice::Pick(p) => self.pick(p),
            Choice::Tab(id) => {
                if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
                    self.select_tab(i);
                }
            }
            Choice::Type(t) => {
                let to = self.targets();
                self.paste_into(&to, &t);
            }
            Choice::Run(argv) => {
                self.open_tab(String::new(), argv);
            }
        }
    }

    // ------------------------------------------------------------ títulos

    pub fn tab_title(&self, i: usize) -> String {
        let Some(t) = self.tabs.get(i) else { return String::new() };
        let own = t.name.clone().or_else(|| self.panes.get(&t.focus).map(|p| p.title(&self.home)));
        own.filter(|n| !n.is_empty()).unwrap_or_else(|| "Termkyn".into())
    }

    fn tab_progress(&self, t: &Tab) -> Option<Progress> {
        t.root.leaves().iter().filter_map(|p| self.panes.get(p)).find_map(|p| p.term.progress)
    }

    /// La barra de arriba se puede esconder cuando no hace falta.
    fn bar_h(&self) -> f32 {
        if (self.fullscreen || !self.chrome.csd) && self.tabs.len() < 2 { 0.0 } else { chrome::TABS_H }
    }

    /// Lo que queda para los paneles.
    fn body(&self) -> Rect {
        let w = self.chrome.window(self.size.0, self.size.1);
        let top = self.bar_h();
        Rect::new(w.x, w.y + top, w.w, (w.h - top).max(0.0))
    }

    /// Espacio alrededor del texto: izquierda, arriba, derecha, abajo.
    fn paddings(&self) -> (f32, f32, f32, f32) {
        let p = self.cfg.look.padding;
        let top = if self.bar_h() > 0.0 { (p * 0.35).max(3.0) } else { p };
        (p, top, p.max(11.0), p.max(4.0))
    }

    fn tones(&self, focus: bool) -> Tones {
        let pal = &self.pal;
        Tones {
            selection: pal.accent.with_alpha(if pal.dark { 0.38 } else { 0.28 }),
            found: pal.warn.with_alpha(0.28),
            found_now: pal.warn.with_alpha(0.65),
            good: pal.good,
            bad: pal.bad,
            busy: pal.warn,
            readable: self.cfg.look.readable,
            bold_bright: self.cfg.text.bold_bright,
            strength: if focus || !self.cfg.tabs.dim { 1.0 } else { 0.66 },
            marks: self.cfg.commands.marks,
        }
    }
}

/// Los equipos anotados en `~/.ssh/config`.
fn ssh_hosts() -> Vec<String> {
    let text = std::fs::read_to_string(xdg::home().join(".ssh/config")).unwrap_or_default();
    hosts_in(&text)
}

fn hosts_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for l in text.lines() {
        let l = l.trim();
        let Some((k, v)) = l.split_once([' ', '\t', '=']) else { continue };
        if k.eq_ignore_ascii_case("host") {
            let ok = |h: &&str| !h.contains(['*', '?', '!', '"']) && !h.starts_with('-');
            out.extend(v.split_whitespace().filter(ok).map(String::from));
        }
    }
    out.dedup();
    out.truncate(200);
    out
}
