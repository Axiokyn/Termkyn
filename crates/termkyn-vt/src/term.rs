//! La terminal: aplica lo interpretado a la pantalla y contesta lo que preguntan los programas.

mod csi;
mod kitty;
mod osc;
#[cfg(test)]
mod tests;

use crate::cell::{Attr, Cell, Clusters, Color, Extra, Extras};
use crate::grid::{Grid, split_wide};
use crate::image::{self, Image, Placement};
use crate::parser::{Params, Parser, Sink};
pub use osc::percent_decode;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthChar;

/// Lo que la ventana tiene que saber.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Title(String),
    Cwd(String),
    Bell,
    /// Copiar esto al portapapeles (`true`: a la selección primaria).
    Copy(String, bool),
    Notify {
        title: String,
        body: String,
    },
    /// Cambió el avance de una tarea.
    Progress(Option<Progress>),
    /// Empezó o terminó un comando (su número).
    CommandStarted(u32),
    CommandDone(u32),
    /// El programa cambió algún color.
    Colors,
}

/// El avance que informa un programa (OSC 9;4).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Progress {
    Percent(u8),
    Error(u8),
    Paused(u8),
    /// Trabajando, sin decir cuánto falta.
    Busy,
}

/// Un comando ejecutado, si el intérprete los marca.
#[derive(Clone, Debug)]
pub struct Command {
    pub id: u32,
    pub text: String,
    pub cwd: String,
    pub started: Instant,
    pub took: Option<Duration>,
    pub exit: Option<i32>,
}

/// En qué anda el intérprete de comandos.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shell {
    /// No avisa, o todavía no avisó nada.
    Unknown,
    /// Está mostrando su aviso.
    Prompt,
    /// Esperando que se escriba: desde qué columna y línea absoluta.
    Input(usize, usize),
    /// Corre un comando.
    Running(u32),
    /// Terminó uno y todavía no mostró el aviso.
    Idle,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum CursorShape {
    #[default]
    Block,
    Underline,
    Bar,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MouseMode {
    #[default]
    Off,
    /// Solo apretar (X10).
    Press,
    Click,
    Drag,
    Motion,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum MouseEncoding {
    #[default]
    X10,
    Utf8,
    Sgr,
    Urxvt,
    Pixels,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Modes {
    pub app_cursor: bool,
    pub app_keypad: bool,
    pub origin: bool,
    pub wrap: bool,
    pub reverse_wrap: bool,
    pub insert: bool,
    pub newline: bool,
    pub cursor: bool,
    pub reverse_screen: bool,
    pub focus: bool,
    pub paste: bool,
    pub alt_scroll: bool,
    pub graphemes: bool,
    pub scheme_reports: bool,
    pub size_reports: bool,
    pub mouse: MouseMode,
    pub encoding: MouseEncoding,
    /// `modifyOtherKeys` de xterm.
    pub other_keys: u8,
    /// Parpadeo pedido por el programa, si lo dijo.
    pub blink: Option<bool>,
    pub shape: Option<CursorShape>,
}

impl Default for Modes {
    fn default() -> Self {
        Modes {
            app_cursor: false,
            app_keypad: false,
            origin: false,
            wrap: true,
            reverse_wrap: false,
            insert: false,
            newline: false,
            cursor: true,
            reverse_screen: false,
            focus: false,
            paste: false,
            alt_scroll: true,
            graphemes: false,
            scheme_reports: false,
            size_reports: false,
            mouse: MouseMode::Off,
            encoding: MouseEncoding::X10,
            other_keys: 0,
            blink: None,
            shape: None,
        }
    }
}

/// Los colores de base, que pone la ventana, para contestar cuando preguntan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub fg: [u8; 3],
    pub bg: [u8; 3],
    pub cursor: [u8; 3],
    pub palette: [[u8; 3]; 16],
    pub dark: bool,
}

impl Default for Theme {
    fn default() -> Self {
        Theme { fg: [0xf2; 3], bg: [0x16, 0x17, 0x1c], cursor: [0xf2; 3], palette: [[0; 3]; 16], dark: true }
    }
}

impl Theme {
    /// El color `i` de los 256.
    pub fn index(&self, i: u8) -> [u8; 3] {
        match i {
            0..=15 => self.palette[usize::from(i)],
            16..=231 => {
                let n = i - 16;
                [n / 36, n / 6 % 6, n % 6].map(|v| if v == 0 { 0 } else { 55 + v * 40 })
            }
            _ => [8 + (i - 232) * 10; 3],
        }
    }
}

/// Colores que cambió el programa.
#[derive(Clone, Default)]
pub struct Overrides {
    pub palette: HashMap<u8, [u8; 3]>,
    pub fg: Option<[u8; 3]>,
    pub bg: Option<[u8; 3]>,
    pub cursor: Option<[u8; 3]>,
}

/// Para abrir imágenes y datos comprimidos: lo pone la aplicación.
#[derive(Clone, Copy)]
pub struct Decoders {
    pub image: fn(&[u8]) -> Option<Image>,
    pub inflate: fn(&[u8], usize) -> Option<Vec<u8>>,
}

#[derive(Clone, Copy, Default)]
struct Saved {
    x: usize,
    y: usize,
    pending: bool,
    pen: Cell,
    sets: [bool; 4],
    gl: usize,
    origin: bool,
}

/// Lo que cada pantalla (la principal y la alternativa) lleva por su cuenta.
struct Screen {
    grid: Grid,
    saved: Saved,
    x: usize,
    y: usize,
    pending: bool,
    kitty: Vec<u8>,
}

pub struct Term {
    parser: Parser,
    pub core: Core,
}

/// Todo menos el intérprete, que necesita prestarlo mientras lee.
pub struct Core {
    pub grid: Grid,
    /// La pantalla que no se ve (la principal, mientras un programa usa la alternativa).
    other: Option<Box<Screen>>,
    pub clusters: Clusters,
    pub extras: Extras,
    x: usize,
    y: usize,
    /// Se escribió en la última columna: la próxima letra va al renglón de abajo.
    pending: bool,
    saved: Saved,
    pen: Cell,
    pen_extra: Extra,
    /// Cuál de los cuatro juegos de caracteres es el de líneas.
    sets: [bool; 4],
    gl: usize,
    top: usize,
    bottom: usize,
    tabs: Vec<bool>,
    last: Option<char>,
    pub modes: Modes,
    kitty: Vec<u8>,
    pub theme: Theme,
    pub colors: Overrides,
    pub title: String,
    titles: Vec<String>,
    pub cwd: String,
    /// Cuántas líneas para atrás se está mirando (0: el final).
    pub view: usize,
    /// Lo que hay que mandarle al programa.
    pub reply: Vec<u8>,
    pub events: Vec<Event>,
    /// El programa pidió que no se dibuje hasta que termine.
    pub sync: Option<Instant>,
    pub shell: Shell,
    prompt_id: u32,
    /// El intérprete dibuja de nuevo solo el último renglón de su aviso.
    redraw_last: bool,
    redraws: bool,
    /// Dónde empieza el renglón de «sigue abajo» de un comando de varias líneas.
    secondary: Option<usize>,
    pub commands: VecDeque<Command>,
    pub progress: Option<Progress>,
    /// Tamaño de una celda en píxeles.
    pub cell_px: (u16, u16),
    pub decoders: Option<Decoders>,
    images: kitty::Store,
    next_key: u64,
}

const MAX_COMMANDS: usize = 5000;
const MAX_TITLE: usize = 512;

impl Term {
    pub fn new(cols: usize, rows: usize, history: usize) -> Term {
        let (cols, rows) = (cols.max(1), rows.max(1));
        Term {
            parser: Parser::default(),
            core: Core {
                grid: Grid::new(cols, rows, history),
                other: None,
                clusters: Clusters::default(),
                extras: Extras::default(),
                x: 0,
                y: 0,
                pending: false,
                saved: Saved::default(),
                pen: Cell::default(),
                pen_extra: Extra::default(),
                sets: [false; 4],
                gl: 0,
                top: 0,
                bottom: rows - 1,
                tabs: tabs(cols),
                last: None,
                modes: Modes::default(),
                kitty: Vec::new(),
                theme: Theme::default(),
                colors: Overrides::default(),
                title: String::new(),
                titles: Vec::new(),
                cwd: String::new(),
                view: 0,
                reply: Vec::new(),
                events: Vec::new(),
                sync: None,
                shell: Shell::Unknown,
                prompt_id: 0,
                redraw_last: false,
                redraws: true,
                secondary: None,
                commands: VecDeque::new(),
                progress: None,
                cell_px: (8, 16),
                decoders: None,
                images: kitty::Store::default(),
                next_key: 1,
            },
        }
    }

    pub fn feed(&mut self, data: &[u8]) {
        self.parser.feed(data, &mut self.core);
    }

    /// Vuelve todo a como estaba al abrir (lo del historial queda).
    pub fn reset(&mut self) {
        self.parser = Parser::default();
        self.core.full_reset();
    }

    /// Cambia el tamaño.
    pub fn resize(&mut self, cols: usize, rows: usize) {
        self.core.resize(cols.max(1), rows.max(1));
    }
}

impl std::ops::Deref for Term {
    type Target = Core;
    fn deref(&self) -> &Core {
        &self.core
    }
}

impl std::ops::DerefMut for Term {
    fn deref_mut(&mut self) -> &mut Core {
        &mut self.core
    }
}

fn tabs(cols: usize) -> Vec<bool> {
    (0..cols).map(|x| x % 8 == 0).collect()
}

impl Core {
    pub fn cols(&self) -> usize {
        self.grid.cols
    }

    pub fn rows(&self) -> usize {
        self.grid.rows
    }

    /// Columna y renglón del cursor.
    pub fn cursor(&self) -> (usize, usize) {
        (self.x, self.y)
    }

    /// ¿Hay un programa a pantalla completa?
    pub fn in_alt(&self) -> bool {
        self.other.is_some()
    }

    /// Lo que pidió el programa para el teclado (protocolo de Kitty).
    pub fn kitty_flags(&self) -> u8 {
        self.kitty.last().copied().unwrap_or(0)
    }

    /// El número absoluto de la primera línea que se está mirando.
    pub fn view_top(&self) -> usize {
        self.grid.top() - self.view.min(self.grid.history())
    }

    /// Se mueve por el historial (positivo: para atrás).
    pub fn scroll_view(&mut self, by: isize) {
        self.view = self.view.saturating_add_signed(by).min(self.grid.history());
    }

    /// Muestra la línea absoluta `abs` en el renglón `at` de la vista.
    pub fn show_line(&mut self, abs: usize, at: usize) {
        let top = abs.saturating_sub(at);
        self.view = self.grid.top().saturating_sub(top).min(self.grid.history());
    }

    pub fn command(&self, id: u32) -> Option<&Command> {
        let i = self.commands.binary_search_by_key(&id, |c| c.id).ok()?;
        self.commands.get(i)
    }

    /// La pantalla principal, se vea o no.
    pub fn main_grid(&self) -> &Grid {
        self.other.as_ref().map_or(&self.grid, |o| &o.grid)
    }

    pub fn set_history(&mut self, n: usize) {
        match &mut self.other {
            Some(o) => o.grid.set_max_history(n),
            None => self.grid.set_max_history(n),
        }
        self.view = self.view.min(self.grid.history());
    }

    /// Borra el historial y lo que hay en pantalla, menos el renglón donde se está escribiendo.
    pub fn clear_all(&mut self) {
        if self.in_alt() {
            return;
        }
        let from = self.prompt_row().unwrap_or(self.y);
        let n = from;
        if n > 0 {
            self.grid.scroll_up(0, self.rows() - 1, n, Cell::default(), false);
            self.y -= n;
            self.saved.y = self.saved.y.saturating_sub(n);
        }
        self.grid.clear_history();
        self.view = 0;
        self.drop_commands();
    }

    /// El renglón donde empieza el aviso que se está mostrando.
    fn prompt_row(&self) -> Option<usize> {
        if !matches!(self.shell, Shell::Prompt | Shell::Input(..)) {
            return None;
        }
        (0..=self.y).rev().find(|&y| self.grid.row(y).prompt == self.prompt_id)
    }

    /// Olvida los comandos que ya no están en el historial.
    fn drop_commands(&mut self) {
        if let Shell::Running(_) = self.shell {
            return;
        }
        if self.grid.history() == 0 {
            let keep: Vec<u32> = (0..self.rows()).map(|y| self.grid.row(y).prompt).collect();
            self.commands.retain(|c| keep.contains(&c.id));
        }
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        if (cols, rows) == (self.cols(), self.rows()) {
            return;
        }
        let redraw = self.redraw_from(cols);
        match &mut self.other {
            Some(main) => {
                (main.x, main.y) = main.grid.resize(cols, rows, (main.x, main.y), None);
                main.pending = false;
                main.saved.x = main.saved.x.min(cols - 1);
                main.saved.y = main.saved.y.min(rows - 1);
                // Si se achica, que el cursor siga a la vista.
                let over = (self.y + 1).saturating_sub(rows);
                if over > 0 {
                    self.grid.scroll_up(0, self.grid.rows - 1, over, Cell::default(), false);
                    self.y -= over;
                }
                self.grid.resize_plain(cols, rows);
            }
            None => {
                let input = if let Shell::Input(x, line) = self.shell { Some((x, line)) } else { None };
                let up = input.map(|(_, line)| (self.grid.top() + self.y).saturating_sub(line));
                (self.x, self.y) = self.grid.resize(cols, rows, (self.x, self.y), redraw);
                if let (Some((x, _)), Some(up)) = (input, up) {
                    self.shell = Shell::Input(x.min(cols - 1), (self.grid.top() + self.y).saturating_sub(up));
                }
            }
        }
        self.x = self.x.min(cols - 1);
        self.y = self.y.min(rows - 1);
        self.pending = false;
        self.saved.x = self.saved.x.min(cols - 1);
        self.saved.y = self.saved.y.min(rows - 1);
        (self.top, self.bottom) = (0, rows - 1);
        let old = self.tabs.len();
        self.tabs.resize(cols, false);
        (old..cols).for_each(|x| self.tabs[x] = x % 8 == 0);
        self.view = self.view.min(self.grid.history());
        if self.modes.size_reports {
            self.report_size();
        }
    }

    /// Desde qué renglón va a dibujar de nuevo el intérprete si cambia el ancho.
    fn redraw_from(&self, cols: usize) -> Option<usize> {
        if self.in_alt() || cols == self.cols() || !self.redraws {
            return None;
        }
        let first = self.prompt_row()?;
        if !self.redraw_last {
            return Some(first);
        }
        // El último renglón del aviso, desde donde empieza esa línea.
        let Shell::Input(_, line) = self.shell else { return None };
        let line = self.secondary.unwrap_or(line);
        let mut y = line.checked_sub(self.grid.top())?.min(self.y);
        while y > first && self.grid.row(y - 1).wrapped {
            y -= 1;
        }
        Some(y)
    }

    /// Cambió el tamaño de la letra: las imágenes la acompañan y siguen ocupando las mismas celdas.
    /// Dice si cambió.
    pub fn set_cell_px(&mut self, new: (u16, u16)) -> bool {
        let old = std::mem::replace(&mut self.cell_px, new);
        if old == new {
            return false;
        }
        let scale = |v: u32, new: u16, old: u16| (v * u32::from(new) + u32::from(old) / 2) / u32::from(old.max(1));
        let other = self.other.iter_mut().flat_map(|o| o.grid.images_mut());
        for p in self.grid.images_mut().chain(other) {
            p.dx = scale(p.dx.into(), new.0, old.0) as u16;
            p.dy = scale(p.dy.into(), new.1, old.1) as u16;
            // Cero quiere decir «lo que midan las celdas».
            let side = |v: u32, new, old| if v == 0 { 0 } else { scale(v, new, old).max(1) };
            p.px = (side(p.px.0, new.0, old.0), side(p.px.1, new.1, old.1));
        }
        true
    }

    fn report_size(&mut self) {
        let (c, r) = (self.cols(), self.rows());
        let (w, h) = (c * usize::from(self.cell_px.0), r * usize::from(self.cell_px.1));
        self.say(&format!("\x1b[48;{r};{c};{h};{w}t"));
    }

    /// Avisa que cambió entre claro y oscuro, si el programa lo pidió.
    pub fn set_theme(&mut self, t: Theme) {
        let changed = t.dark != self.theme.dark;
        self.theme = t;
        if changed && self.modes.scheme_reports {
            self.report_scheme();
        }
        self.grid.touch_all();
    }

    fn report_scheme(&mut self) {
        self.say(if self.theme.dark { "\x1b[?997;1n" } else { "\x1b[?997;2n" });
    }

    fn say(&mut self, s: &str) {
        self.reply.extend_from_slice(s.as_bytes());
    }

    fn blank(&self) -> Cell {
        Cell { bg: self.pen.bg, ..Cell::default() }
    }

    /// Anota el enlace y el color del subrayado en uso.
    fn set_extra(&mut self) {
        let id = self.extras.intern(&self.pen_extra).or_else(|| {
            // Tabla llena: soltar los que ya no están en ninguna línea.
            let used = |g: &Grid| {
                g.lines().flat_map(|(_, r)| r.cells.iter().map(|c| c.extra)).collect::<std::collections::HashSet<_>>()
            };
            let mut all = used(&self.grid);
            if let Some(o) = &self.other {
                all.extend(used(&o.grid));
            }
            self.extras.keep_only(all.into_iter());
            self.extras.intern(&self.pen_extra)
        });
        self.pen.extra = id.unwrap_or(0);
    }

    fn linefeed(&mut self) {
        if self.y == self.bottom {
            self.scroll_up(1);
        } else if self.y + 1 < self.rows() {
            self.y += 1;
        }
    }

    fn scroll_up(&mut self, n: usize) {
        let keep = self.top == 0 && !self.in_alt();
        let blank = self.blank();
        let n = self.grid.scroll_up(self.top, self.bottom, n, blank, keep);
        if self.view > 0 {
            self.view = (self.view + n).min(self.grid.history());
        }
    }

    fn wrap_line(&mut self) {
        self.pending = false;
        let y = self.y;
        self.grid.row_mut(y).wrapped = true;
        self.linefeed();
        self.x = 0;
    }

    /// El lugar del último carácter escrito, para sumarle algo.
    fn previous(&self) -> Option<(usize, usize)> {
        let x = if self.pending { self.x } else { self.x.checked_sub(1)? };
        let x = if self.grid.row(self.y).at(x).attr.has(Attr::SPACER) { x.checked_sub(1)? } else { x };
        Some((x, self.y))
    }

    /// Suma `c` al carácter anterior (una tilde suelta, la variante de un emoji).
    fn combine(&mut self, c: char) {
        let Some((x, y)) = self.previous() else { return };
        let cols = self.cols();
        let row = self.grid.row_mut(y);
        let Some(cell) = row.cells.get_mut(x) else { return };
        self.clusters.append(cell, c);
        // Con el modo de grupos, el emoji que pasa a ser de color ocupa dos lugares.
        let widen =
            self.modes.graphemes && !cell.attr.has(Attr::WIDE) && (c == '\u{fe0f}' || is_flag_half(c)) && x + 1 < cols;
        if widen && !self.pending {
            cell.attr.set(Attr::WIDE, true);
            let spacer = Cell { attr: Attr(cell.attr.0 & !Attr::WIDE | Attr::SPACER), bg: cell.bg, ..Cell::default() };
            split_wide(&mut row.cells, x + 2);
            row.cells[x + 1] = spacer;
            if self.x + 1 < cols {
                self.x += 1;
            } else {
                self.pending = true;
            }
        }
    }

    /// Con el modo de grupos: ¿`c` sigue al carácter anterior? (familias, banderas, tonos de piel)
    fn joins(&self, c: char) -> bool {
        let Some((x, y)) = self.previous() else { return false };
        let cell = self.grid.row(y).at(x);
        if cell.is_blank() {
            return false;
        }
        let mut s = String::new();
        self.clusters.push_to(&cell, &mut s);
        s.ends_with('\u{200d}')
            || ('\u{1f3fb}'..='\u{1f3ff}').contains(&c)
            || is_flag_half(c) && s.chars().count() == 1 && s.chars().all(is_flag_half)
    }

    fn put(&mut self, c: char, w: usize) {
        let cols = self.cols();
        if self.pending && self.modes.wrap {
            self.wrap_line();
        }
        if w == 2 {
            if cols < 2 {
                return;
            }
            if self.x + 1 >= cols {
                if !self.modes.wrap {
                    return;
                }
                let (x, y) = (self.x, self.y);
                let blank = self.blank();
                let row = self.grid.row_mut(y);
                split_wide(&mut row.cells, x);
                row.cells[x] = Cell { attr: Attr(Attr::SKIP), ..blank };
                self.wrap_line();
            }
        }
        let (x, y, insert) = (self.x, self.y, self.modes.insert);
        let mut cell = self.pen;
        cell.set_char(c);
        let row = self.grid.row_mut(y);
        split_wide(&mut row.cells, x);
        if insert {
            split_wide(&mut row.cells, cols - w);
            row.cells.copy_within(x..cols - w, x + w);
        } else {
            split_wide(&mut row.cells, x + w);
        }
        if w == 2 {
            cell.attr.set(Attr::WIDE, true);
            row.cells[x] = cell;
            let mut sp = self.pen;
            sp.attr.set(Attr::SPACER, true);
            row.cells[x + 1] = sp;
        } else {
            row.cells[x] = cell;
        }
        if x + w >= cols {
            self.x = cols - 1;
            self.pending = true;
        } else {
            self.x = x + w;
        }
    }

    fn goto(&mut self, x: usize, y: usize) {
        let (min, max) = if self.modes.origin { (self.top, self.bottom) } else { (0, self.rows() - 1) };
        self.x = x.min(self.cols() - 1);
        self.y = (y + min).min(max);
        self.pending = false;
    }

    fn save_cursor(&mut self) {
        self.saved = Saved {
            x: self.x,
            y: self.y,
            pending: self.pending,
            pen: self.pen,
            sets: self.sets,
            gl: self.gl,
            origin: self.modes.origin,
        };
    }

    fn restore_cursor(&mut self) {
        let s = self.saved;
        self.x = s.x.min(self.cols() - 1);
        self.y = s.y.min(self.rows() - 1);
        self.pending = s.pending;
        self.pen = Cell { extra: self.pen.extra, ..s.pen };
        self.sets = s.sets;
        self.gl = s.gl;
        self.modes.origin = s.origin;
    }

    /// Entra o sale de la pantalla alternativa.
    fn alt_screen(&mut self, on: bool) {
        if on == self.in_alt() {
            return;
        }
        if on {
            let grid = Grid::new(self.cols(), self.rows(), 0);
            let main = Screen {
                grid: std::mem::replace(&mut self.grid, grid),
                saved: self.saved,
                x: self.x,
                y: self.y,
                pending: self.pending,
                kitty: std::mem::take(&mut self.kitty),
            };
            self.other = Some(Box::new(main));
            self.pending = false;
        } else if let Some(main) = self.other.take() {
            self.grid = main.grid;
            self.kitty = main.kitty;
            (self.x, self.y, self.pending, self.saved) = (main.x, main.y, main.pending, main.saved);
            self.grid.touch_all();
        }
        self.view = 0;
        (self.top, self.bottom) = (0, self.rows() - 1);
    }

    fn full_reset(&mut self) {
        self.alt_screen(false);
        self.grid.push_screen(Cell::default());
        (self.x, self.y, self.pending) = (0, 0, false);
        self.saved = Saved::default();
        self.pen = Cell::default();
        self.pen_extra = Extra::default();
        (self.sets, self.gl) = ([false; 4], 0);
        (self.top, self.bottom) = (0, self.rows() - 1);
        self.tabs = tabs(self.cols());
        self.modes = Modes::default();
        self.kitty.clear();
        self.colors = Overrides::default();
        self.titles.clear();
        self.view = 0;
        self.sync = None;
        self.progress = None;
        self.images = kitty::Store::default();
        self.events.push(Event::Progress(None));
        self.events.push(Event::Colors);
    }

    /// Pone una imagen donde está el cursor, corriendo la pantalla lo que haga falta.
    /// `after`: el cursor queda a la derecha de la imagen (si no, debajo de su principio).
    fn place(&mut self, mut p: Placement, after: Option<bool>) {
        p.col = self.x as u16;
        p.key = self.next_key;
        self.next_key += 1;
        let (cols, rows) = (p.cols, usize::from(p.rows.max(1)));
        let y = self.y;
        let row = self.grid.row_mut(y);
        let list = row.images.get_or_insert_default();
        // Una que tapa a otra la reemplaza.
        list.retain(|o| {
            let covered = p.col <= o.col && o.col + o.cols <= p.col + p.cols && o.rows <= p.rows;
            if p.id != 0 || o.id != 0 { (o.id, o.pid) != (p.id, p.pid) } else { !covered }
        });
        list.push(p);
        let Some(after) = after else { return };
        for _ in 1..rows {
            self.linefeed();
        }
        if after {
            self.x = (self.x + usize::from(cols)).min(self.cols() - 1);
        }
        self.pending = false;
    }

    /// Cuántas celdas ocupa algo de `w`×`h` píxeles.
    fn cells_for(&self, w: u32, h: u32) -> (u16, u16) {
        let (cw, ch) = (u32::from(self.cell_px.0.max(1)), u32::from(self.cell_px.1.max(1)));
        (w.div_ceil(cw).clamp(1, 4096) as u16, h.div_ceil(ch).clamp(1, 4096) as u16)
    }

    fn place_image(&mut self, im: Image, size: Option<(u16, u16)>, after: bool) {
        let (w, h) = (im.w, im.h);
        let (cols, rows) = size.unwrap_or_else(|| self.cells_for(w, h));
        let p = Placement {
            image: Rc::new(im),
            id: 0,
            pid: 0,
            key: 0,
            col: 0,
            cols,
            rows,
            dx: 0,
            dy: 0,
            px: if size.is_some() { (0, 0) } else { (w, h) },
            src: (0, 0, w, h),
            z: 0,
        };
        self.place(p, Some(after));
    }
}

fn is_flag_half(c: char) -> bool {
    ('\u{1f1e6}'..='\u{1f1ff}').contains(&c)
}

/// Cuántas columnas ocupa `c`, como lo cuentan los programas.
pub fn width(c: char) -> usize {
    if c < '\u{300}' { 1 } else { c.width().unwrap_or(0).min(2) }
}

/// El juego de líneas de los VT100.
fn line_set(c: u8) -> char {
    const T: [char; 31] = [
        '◆', '▒', '␉', '␌', '␍', '␊', '°', '±', '␤', '␋', '┘', '┐', '┌', '└', '┼', '⎺', '⎻', '─', '⎼', '⎽', '├', '┤',
        '┴', '┬', '│', '≤', '≥', 'π', '≠', '£', '·',
    ];
    c.checked_sub(b'`').and_then(|i| T.get(usize::from(i))).copied().unwrap_or(char::from(c))
}

impl Sink for Core {
    fn print(&mut self, c: char) {
        let w = width(c);
        if w == 0 {
            return self.combine(c);
        }
        if self.modes.graphemes && c >= '\u{300}' && self.joins(c) {
            return self.combine(c);
        }
        self.put(c, w);
        self.last = Some(c);
    }

    fn print_ascii(&mut self, mut t: &[u8]) {
        if self.sets[self.gl] {
            t.iter().for_each(|&b| self.put(line_set(b), 1));
            return;
        }
        if self.modes.insert {
            t.iter().for_each(|&b| self.put(char::from(b), 1));
            return;
        }
        self.last = t.last().map(|&b| char::from(b));
        let cols = self.cols();
        if !self.modes.wrap {
            // Todo lo que no entra cae en la última columna.
            let room = cols - self.x;
            if t.len() > room {
                let (head, tail) = t.split_at(room - 1);
                self.write_run(head);
                self.write_run(&tail[tail.len() - 1..]);
                return;
            }
        }
        while !t.is_empty() {
            if self.pending && self.modes.wrap {
                self.wrap_line();
            }
            let (head, tail) = t.split_at(t.len().min(cols - self.x));
            self.write_run(head);
            t = tail;
        }
    }

    fn control(&mut self, b: u8) {
        match b {
            0x07 => self.events.push(Event::Bell),
            0x08 => {
                if self.x > 0 && !self.pending {
                    self.x -= 1;
                } else if self.x == 0 && self.modes.reverse_wrap && self.y > 0 && self.grid.row(self.y - 1).wrapped {
                    self.y -= 1;
                    self.x = self.cols() - 1;
                } else if self.pending {
                    self.x = self.x.saturating_sub(1);
                }
                self.pending = false;
            }
            0x09 => {
                let cols = self.cols();
                self.x = (self.x + 1..cols).find(|&x| self.tabs[x]).unwrap_or(cols - 1);
                self.pending = false;
            }
            0x0a..=0x0c => {
                self.linefeed();
                if self.modes.newline {
                    self.x = 0;
                }
                self.pending = false;
            }
            0x0d => {
                self.x = 0;
                self.pending = false;
            }
            0x0e => self.gl = 1,
            0x0f => self.gl = 0,
            _ => {}
        }
    }

    fn esc(&mut self, inter: &[u8], last: u8) {
        match (inter, last) {
            (b"", b'7') => self.save_cursor(),
            (b"", b'8') => self.restore_cursor(),
            (b"", b'D') => {
                self.linefeed();
                self.pending = false;
            }
            (b"", b'E') => {
                self.linefeed();
                self.x = 0;
                self.pending = false;
            }
            (b"", b'H') => self.tabs[self.x] = true,
            (b"", b'M') => {
                if self.y == self.top {
                    let blank = self.blank();
                    self.grid.scroll_down(self.top, self.bottom, 1, blank);
                } else {
                    self.y = self.y.saturating_sub(1);
                }
                self.pending = false;
            }
            (b"", b'c') => self.full_reset(),
            (b"", b'=') => self.modes.app_keypad = true,
            (b"", b'>') => self.modes.app_keypad = false,
            (b"", b'n') => self.gl = 2,
            (b"", b'o') => self.gl = 3,
            (b"", b'Z') => self.device(),
            (b"#", b'8') => {
                let mut e = Cell::default();
                e.set_char('E');
                (0..self.rows()).for_each(|y| self.grid.row_mut(y).cells.fill(e));
                (self.top, self.bottom) = (0, self.rows() - 1);
                (self.x, self.y, self.pending) = (0, 0, false);
            }
            ([set @ (b'(' | b')' | b'*' | b'+')], which) => {
                self.sets[usize::from(set - b'(')] = which == b'0';
            }
            _ => {}
        }
    }

    fn csi(&mut self, p: &Params, prefix: u8, inter: &[u8], last: u8) {
        self.do_csi(p, prefix, inter, last);
    }

    fn osc(&mut self, data: &[u8], bel: bool) {
        self.do_osc(data, bel);
    }

    fn dcs(&mut self, p: &Params, prefix: u8, inter: &[u8], last: u8, data: &[u8]) {
        match (prefix, inter, last) {
            (0, b"", b'q') => {
                let bg = self.colors.bg.unwrap_or(self.theme.bg);
                if let Some(im) = image::sixel(data, p.raw(1) == 1, bg) {
                    self.place_image(im, None, false);
                }
            }
            (0, b"$", b'q') => self.status_string(data),
            (0, b"+", b'q') => self.capabilities(data),
            _ => {}
        }
    }

    fn apc(&mut self, data: &[u8]) {
        if let Some(rest) = data.strip_prefix(b"G") {
            self.graphics(rest);
        }
    }
}

impl Core {
    /// Escribe un tramo que entra en el renglón.
    fn write_run(&mut self, t: &[u8]) {
        if t.is_empty() {
            return;
        }
        let (x, y, n) = (self.x, self.y, t.len());
        let cols = self.cols();
        let pen = self.pen;
        let row = self.grid.row_mut(y);
        split_wide(&mut row.cells, x);
        split_wide(&mut row.cells, x + n);
        for (cell, &b) in row.cells[x..x + n].iter_mut().zip(t) {
            *cell = pen;
            cell.set_char(char::from(b));
        }
        if x + n >= cols {
            self.x = cols - 1;
            self.pending = true;
        } else {
            self.x = x + n;
        }
    }

    /// El color que se ve de `c` (`fg`: si es el del texto).
    pub fn rgb(&self, c: Color, fg: bool) -> [u8; 3] {
        use crate::cell::ColorKind;
        match c.kind() {
            ColorKind::Default if fg => self.colors.fg.unwrap_or(self.theme.fg),
            ColorKind::Default => self.colors.bg.unwrap_or(self.theme.bg),
            ColorKind::Index(i) => self.colors.palette.get(&i).copied().unwrap_or_else(|| self.theme.index(i)),
            ColorKind::Rgb(r, g, b) => [r, g, b],
        }
    }
}
