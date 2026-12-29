//! The terminal: applies what was parsed to the screen and answers what the programs ask.

mod csi;
mod kitty;
mod osc;
#[cfg(test)]
mod tests;

use crate::cell::{Attr, Cell, Clusters, Color, Extra, Extras};
use crate::grid::{Grid, Head, split_wide};
use crate::image::{self, Image, Placement};
use crate::parser::{Params, Parser, Sink};
pub use osc::percent_decode;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthChar;

/// What the window has to know.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Title(String),
    Cwd(String),
    Bell,
    /// Copy this to the clipboard (`true`: to the primary selection).
    Copy(String, bool),
    Notify {
        title: String,
        body: String,
    },
    /// The progress of a task changed.
    Progress(Option<Progress>),
    /// A command started or finished (its number).
    CommandStarted(u32),
    CommandDone(u32),
    /// The program changed some color.
    Colors,
    /// The folders where the shell looks for programs.
    Path(String),
}

/// The progress a program reports (OSC 9;4).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Progress {
    Percent(u8),
    Error(u8),
    Paused(u8),
    /// Working, without saying how much is left.
    Busy,
}

/// A command that was run, if the shell marks them.
#[derive(Clone, Debug)]
pub struct Command {
    pub id: u32,
    pub text: String,
    /// It was typed with a leading space: that is so it does not get recorded.
    pub private: bool,
    pub cwd: String,
    pub started: Instant,
    pub took: Option<Duration>,
    pub exit: Option<i32>,
}

/// What the shell is up to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shell {
    /// It does not report, or has not reported anything yet.
    Unknown,
    /// It is showing its prompt.
    Prompt,
    /// Waiting for typing: from which column and absolute line.
    Input(usize, usize),
    /// Running a command.
    Running(u32),
    /// One finished and the prompt has not been shown yet.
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
    /// Press only (X10).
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
    /// xterm's `modifyOtherKeys`.
    pub other_keys: u8,
    /// Blinking requested by the program, if it said so.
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

/// The base colors, set by the window, to answer when asked.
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
    /// Color `i` of the 256.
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

/// Colors the program changed.
#[derive(Clone, Default)]
pub struct Overrides {
    pub palette: HashMap<u8, [u8; 3]>,
    pub fg: Option<[u8; 3]>,
    pub bg: Option<[u8; 3]>,
    pub cursor: Option<[u8; 3]>,
}

/// To open images and compressed data: the application provides it.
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

/// What each screen (the main one and the alternate one) keeps on its own.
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

/// Everything but the parser, which has to lend it out while it reads.
pub struct Core {
    pub grid: Grid,
    /// The screen that is not shown (the main one, while a program uses the alternate one).
    other: Option<Box<Screen>>,
    pub clusters: Clusters,
    pub extras: Extras,
    x: usize,
    y: usize,
    /// The last column was written: the next letter goes to the row below.
    pending: bool,
    saved: Saved,
    pen: Cell,
    pen_extra: Extra,
    /// Which of the four character sets is the line drawing one.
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
    /// How many lines back is being looked at (0: the end).
    pub view: usize,
    /// What has to be sent to the program.
    pub reply: Vec<u8>,
    pub events: Vec<Event>,
    /// The program asked for no drawing until it finishes.
    pub sync: Option<Instant>,
    pub shell: Shell,
    prompt_id: u32,
    /// The shell redraws only the last row of its prompt.
    redraw_last: bool,
    redraws: bool,
    /// Where the “continues below” row of a multi-line command starts.
    secondary: Option<usize>,
    /// The width changed: from this line on, what is seen is from before, until the shell redraws.
    stale: Option<usize>,
    pub commands: VecDeque<Command>,
    pub progress: Option<Progress>,
    /// Size of a cell in pixels.
    pub cell_px: (u16, u16),
    pub decoders: Option<Decoders>,
    /// The programs of the computer, in order, to color what is typed. `None`: it is left alone.
    pub programs: Option<Arc<Vec<String>>>,
    /// What the shell itself has, in order: its own commands, the aliases, the functions.
    names: Vec<String>,
    images: kitty::Store,
    /// The images on the screen and in the scrollback, in the order they came, what they take up at
    /// most, and how much they can.
    placed: VecDeque<Weak<Image>>,
    placed_bytes: usize,
    image_room: usize,
    next_key: u64,
}

const MAX_COMMANDS: usize = 5000;
const MAX_TITLE: usize = 512;
const IMAGE_ROOM: usize = 512 << 20;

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
                stale: None,
                commands: VecDeque::new(),
                progress: None,
                cell_px: (8, 16),
                decoders: None,
                programs: None,
                names: Vec::new(),
                images: kitty::Store::default(),
                placed: VecDeque::new(),
                placed_bytes: 0,
                image_room: IMAGE_ROOM,
                next_key: 1,
            },
        }
    }

    pub fn feed(&mut self, data: &[u8]) {
        // The old prompt stays in view until the new one arrives: emptying it when the size
        // changes would make it blink.
        if let Some(line) = self.core.stale.take_if(|_| !data.is_empty()) {
            self.core.grid.empty_from(line);
        }
        self.parser.feed(data, &mut self.core);
    }

    /// Puts everything back as it was on opening (what is in the history stays).
    pub fn reset(&mut self) {
        self.parser = Parser::default();
        self.core.full_reset();
    }

    /// Changes the size.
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

    /// Column and row of the cursor.
    pub fn cursor(&self) -> (usize, usize) {
        (self.x, self.y)
    }

    /// Is there a full-screen program?
    pub fn in_alt(&self) -> bool {
        self.other.is_some()
    }

    /// What the program asked for the keyboard (Kitty protocol).
    pub fn kitty_flags(&self) -> u8 {
        self.kitty.last().copied().unwrap_or(0)
    }

    /// The absolute number of the first line being looked at.
    pub fn view_top(&self) -> usize {
        self.grid.top() - self.view.min(self.grid.history())
    }

    /// Moves through the history (positive: back).
    pub fn scroll_view(&mut self, by: isize) {
        self.view = self.view.saturating_add_signed(by).min(self.grid.history());
    }

    /// Shows absolute line `abs` at row `at` of the view.
    pub fn show_line(&mut self, abs: usize, at: usize) {
        let top = abs.saturating_sub(at);
        self.view = self.grid.top().saturating_sub(top).min(self.grid.history());
    }

    pub fn command(&self, id: u32) -> Option<&Command> {
        let i = self.commands.binary_search_by_key(&id, |c| c.id).ok()?;
        self.commands.get(i)
    }

    /// The main screen, shown or not.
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

    /// Clears the history and what is on screen, except the row being typed on.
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

    /// The row where the prompt being shown starts.
    fn prompt_row(&self) -> Option<usize> {
        if !matches!(self.shell, Shell::Prompt | Shell::Input(..)) {
            return None;
        }
        (0..=self.y).rev().find(|&y| self.grid.row(y).prompt == self.prompt_id)
    }

    /// Forgets the commands that are no longer in the history.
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
        let redraw = self.redraw_from(cols).map(|y| self.grid.top() + y);
        let redraw = self.stale.into_iter().chain(redraw).min();
        match &mut self.other {
            Some(main) => {
                (main.x, main.y) = main.grid.resize(cols, rows, (main.x, main.y), None);
                main.pending = false;
                main.saved.x = main.saved.x.min(cols - 1);
                main.saved.y = main.saved.y.min(rows - 1);
                // If it shrinks, the cursor should stay in view.
                let over = (self.y + 1).saturating_sub(rows);
                if over > 0 {
                    self.grid.scroll_up(0, self.grid.rows - 1, over, Cell::default(), false);
                    self.y -= over;
                }
                self.grid.resize_plain(cols, rows);
            }
            None => {
                let input = if let Shell::Input(x, line) = self.shell { Some((x, line)) } else { None };
                // Those lines keep their distance to the cursor.
                let here = self.grid.top() + self.y;
                (self.x, self.y) = self.grid.resize(cols, rows, (self.x, self.y), redraw);
                let now = self.grid.top() + self.y;
                let moved = |line: usize| now.saturating_sub(here.saturating_sub(line));
                if let Some((x, line)) = input {
                    self.shell = Shell::Input(x.min(cols - 1), moved(line));
                }
                self.stale = redraw.map(moved);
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

    /// From which row the shell is going to redraw if the width changes.
    fn redraw_from(&self, cols: usize) -> Option<usize> {
        if self.in_alt() || cols == self.cols() || !self.redraws {
            return None;
        }
        let first = self.prompt_row()?;
        if !self.redraw_last {
            return Some(first);
        }
        // The last row of the prompt, from where that line starts.
        let Shell::Input(_, line) = self.shell else { return None };
        let line = self.secondary.unwrap_or(line);
        let mut y = line.checked_sub(self.grid.top())?.min(self.y);
        while y > first && self.grid.row(y - 1).wrapped {
            y -= 1;
        }
        Some(y)
    }

    /// The font size changed: the images go along with it and keep taking the same cells.
    /// Tells whether it changed.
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
            // Zero means “whatever the cells measure”.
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

    /// Reports a change between light and dark, if the program asked for it.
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

    /// Records the link and the underline color in use.
    fn set_extra(&mut self) {
        let id = self.extras.intern(&self.pen_extra).or_else(|| {
            // Table full: drop the ones no longer on any line.
            let used = |g: &Grid| {
                let mut all = std::collections::HashSet::new();
                g.lines().for_each(|(_, r)| all.extend(r.cells.iter().map(|c| c.extra)));
                all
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

    /// The place of the last character written, to add something to it.
    fn previous(&self) -> Option<(usize, usize)> {
        let x = if self.pending { self.x } else { self.x.checked_sub(1)? };
        let x = if self.grid.row(self.y).at(x).attr.has(Attr::SPACER) { x.checked_sub(1)? } else { x };
        Some((x, self.y))
    }

    /// Adds `c` to the previous character (a loose accent, the variant of an emoji).
    fn combine(&mut self, c: char) {
        let Some((x, y)) = self.previous() else { return };
        let cols = self.cols();
        let row = self.grid.row_mut(y);
        let Some(cell) = row.cells.get_mut(x) else { return };
        self.clusters.append(cell, c);
        // With cluster mode, an emoji that turns to color takes two places.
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

    /// With cluster mode: does `c` continue the previous character? (families, flags, skin tones)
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

    /// Enters or leaves the alternate screen.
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
        self.stale = None;
        self.progress = None;
        self.images = kitty::Store::default();
        self.events.push(Event::Progress(None));
        self.events.push(Event::Colors);
    }

    /// Puts an image where the cursor is, scrolling the screen as much as needed.
    /// `after`: the cursor ends up to the right of the image (otherwise, below its start).
    fn place(&mut self, mut p: Placement, after: Option<bool>) {
        self.make_room(&p.image);
        p.col = self.x as u16;
        p.key = self.next_key;
        self.next_key += 1;
        let (cols, rows) = (p.cols, usize::from(p.rows.max(1)));
        let y = self.y;
        let row = self.grid.row_mut(y);
        let list = row.images.get_or_insert_default();
        // One that covers another replaces it.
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

    /// Counts one more image. If they no longer fit, the oldest leave the screen and the scrollback:
    /// a few bytes are enough to ask for a huge one, and a text can bring thousands.
    fn make_room(&mut self, new: &Rc<Image>) {
        let size = |im: &Rc<Image>| im.bytes() + size_of::<Placement>();
        self.placed_bytes += size(new);
        self.placed.push_back(Rc::downgrade(new));
        if self.placed_bytes <= self.image_room {
            return;
        }
        // The ones that are gone do not count, and each one only once, where it was last placed.
        let mut seen = HashSet::new();
        let mut live: VecDeque<_> = std::mem::take(&mut self.placed).into_iter().filter_map(|w| w.upgrade()).collect();
        live = live.into_iter().rev().filter(|im| seen.insert(Rc::as_ptr(im))).collect();
        self.placed_bytes = live.iter().map(size).sum();
        // With some to spare, so as not to go through this for each one.
        let mut gone = HashSet::new();
        while self.placed_bytes > self.image_room / 4 * 3 && live.len() > 1 {
            let Some(old) = live.pop_back() else { break };
            self.placed_bytes -= size(&old);
            gone.insert(Rc::as_ptr(&old));
        }
        self.placed = live.iter().rev().map(Rc::downgrade).collect();
        if gone.is_empty() {
            return;
        }
        let other = self.other.as_mut().map(|o| &mut o.grid);
        for g in std::iter::once(&mut self.grid).chain(other) {
            g.drop_images(|p| gone.contains(&Rc::as_ptr(&p.image)));
        }
    }

    /// How many cells something of `w`×`h` pixels takes.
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

    /// Puts an image of our own under the text, from cell (`col`, `y`) of the screen, without
    /// moving the cursor. Returns its identity, for `repaint`.
    pub fn underlay(&mut self, image: Rc<Image>, (col, y): (u16, usize), (cols, rows): (u16, u16)) -> u64 {
        let src = (0, 0, image.w, image.h);
        let key = self.next_key;
        self.next_key += 1;
        let y = y.min(self.rows() - 1);
        let p = Placement { image, id: 0, pid: 0, key, col, cols, rows, dx: 0, dy: 0, px: (0, 0), src, z: i32::MIN };
        self.grid.row_mut(y).images.get_or_insert_default().push(p);
        key
    }

    /// Changes the drawing of an `underlay` image and how many cells it takes. `false`: it is gone.
    pub fn repaint(&mut self, key: u64, image: Rc<Image>, (cols, rows): (u16, u16)) -> bool {
        let other = self.other.iter_mut().flat_map(|o| o.grid.images_mut());
        match self.grid.images_mut().chain(other).find(|p| p.key == key) {
            Some(p) => {
                p.src = (0, 0, image.w, image.h);
                (p.image, p.cols, p.rows) = (image, cols, rows);
                true
            }
            None => false,
        }
    }

    /// Changes the rows that start where that image is, only if they are still as in `old`.
    pub fn rewrite(&mut self, key: u64, old: &[Vec<Cell>], new: &[Vec<Cell>]) -> bool {
        // Letter clusters are stored separately, in each terminal.
        if new.iter().flatten().any(Cell::is_cluster) {
            return false;
        }
        let grid = self.other.as_mut().map_or(&mut self.grid, |o| &mut o.grid);
        let has = |r: &Head| r.images.iter().any(|p| p.key == key);
        let Some(from) = grid.heads().find(|(_, r)| has(r)).map(|(l, _)| l) else { return false };
        grid.rewrite(from, old, new)
    }

    /// Which line an `underlay` image is on, if it is one of those.
    pub fn image_line(&self, key: u64, lines: std::ops::Range<usize>) -> Option<usize> {
        let has = |l: &usize| self.grid.head(*l).is_some_and(|r| r.images.iter().any(|p| p.key == key));
        lines.into_iter().find(has)
    }
}

fn is_flag_half(c: char) -> bool {
    ('\u{1f1e6}'..='\u{1f1ff}').contains(&c)
}

/// How many columns `c` takes, as programs count them.
pub fn width(c: char) -> usize {
    if c < '\u{300}' { 1 } else { c.width().unwrap_or(0).min(2) }
}

/// The VT100 line drawing set.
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
            // Everything that does not fit lands in the last column.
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
    /// Writes a run that fits in the row.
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

    /// The color shown for `c` (`fg`: whether it is the text's).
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
