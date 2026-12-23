//! A pane: its terminal, where it is being looked at and what is selected.

use crate::app::live::Live;
use crate::app::secret::Secret;
use crate::app::work::Job;
use crate::geom::Rect;
use crate::layout::PaneId;
use crate::sysinfo::Vitals;
use crate::view::{Area, View};
use crate::welcome::{ENTER, Sheet};
use std::path::Path;
use termkyn_vt::Term;
use termkyn_vt::select::{Link, Match, Selection};
use termkyn_vt::term::Shell;

/// What the app finds out about the program running inside.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Proc {
    pub name: String,
    pub root: bool,
    /// Connected to another machine, and to which.
    pub remote: Option<String>,
    /// Something is running besides the shell.
    pub busy: bool,
    pub cwd: String,
}

pub struct Pane {
    pub id: PaneId,
    pub term: Term,
    pub view: View,
    /// Its whole place in the window, and where the text goes (in pixels).
    pub rect: Rect,
    pub text: Area,
    pub selection: Option<Selection>,
    pub link: Option<Link>,
    pub found: Vec<Match>,
    pub found_now: Option<usize>,
    pub proc: Proc,
    /// The last command, if it went wrong, and its error.
    pub slip: Option<(String, i32)>,
    /// How many points its letters were made larger, or smaller.
    pub grown: f32,
    /// The bell rang or something finished while nobody was looking.
    pub alert: bool,
    pub flash: f64,
    /// It finished: with what number.
    pub ended: Option<i32>,
    pub born: f64,
    /// What is left to scroll down (positive: up) and the leftover of a row, in pixels.
    pending: f32,
    pub frac: f32,
    /// When the view last moved.
    pub moved_at: f64,
    /// Where the cursor is on its way, if it travels.
    trip: Option<(f32, f32)>,
    place: Option<(f32, f32)>,
    /// When the last key was pressed.
    pub typed_at: f64,
    /// The last size the program was told.
    pub told: (usize, usize),
    pub bar_key: u64,
    /// The bar is visible and will fade out by itself: it still has to be erased.
    pub bar_on: bool,
    /// What was being looked at in the last frame.
    pub seen: (Option<usize>, i32),
    pub hello: Hello,
    /// What it is doing, if it is one of the things that take a while.
    pub job: Option<Box<Job>>,
    /// The rows that show how much is left.
    pub live: Live,
    /// The password being typed.
    pub secret: Secret,
}

/// The welcome of the pane.
#[derive(Default)]
pub enum Hello {
    /// It has none, or it is already gone.
    #[default]
    No,
    /// Waiting for the machine's data, until when: the shell starts afterwards.
    Waiting(Option<f64>),
    Shown(Box<Shown>),
}

pub struct Shown {
    pub sheet: Sheet,
    /// The drawing that goes under the text.
    pub key: u64,
    pub t0: f64,
    /// When it was drawn, and whether something changed that forces a redo (the font, the colors).
    pub at: f64,
    pub stale: bool,
    /// The terminal became narrower than the drawing: it is not shown until it fits again.
    pub hidden: bool,
    /// What the meters show, which gradually approaches the last known values.
    pub seen: Vitals,
    pub want: Vitals,
    /// When it was last asked how much is in use.
    pub asked: f64,
}

impl Shown {
    /// Is any of the drawing visible? It is tied to its first row.
    pub fn seen_in(&self, term: &Term) -> bool {
        let top = term.view_top();
        term.image_line(self.key, (top + 1).saturating_sub(self.sheet.rows)..top + term.rows()).is_some()
    }

    /// The pane is going to have `cols` columns, or already does: what is written adapts to that
    /// width, so no row wraps and the drawing stays whole.
    pub fn fit(&mut self, term: &mut Term, cols: usize) {
        if let Some(new) = self.sheet.fitted(cols).filter(|n| n.cols != self.sheet.cols)
            && term.rewrite(self.key, &self.sheet.cells(), &new.cells())
        {
            (self.sheet, self.stale) = (new, true);
        }
    }

    /// Is it moving?
    pub fn moving(&self, now: f64) -> bool {
        now - self.t0 < ENTER || self.stale || self.gap() > 0.002
    }

    fn gap(&self) -> f32 {
        (self.want.cpu.unwrap_or(0.0) - self.seen.cpu.unwrap_or(0.0)).abs()
    }

    /// Brings the meters closer to their value.
    pub fn step(&mut self, dt: f32, anim: bool) {
        let to = self.want.cpu.unwrap_or(0.0);
        let from = self.seen.cpu.unwrap_or(0.0);
        let k = if anim && self.gap() > 0.006 { 1.0 - (-dt * 7.0).exp() } else { 1.0 };
        self.seen = Vitals { cpu: Some(from + (to - from) * k), ..self.want };
    }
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
            slip: None,
            grown: 0.0,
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
            bar_on: false,
            seen: (None, 0),
            hello: Hello::No,
            job: None,
            live: Live::default(),
            secret: Secret::default(),
        }
    }

    /// Where the screen is seen, in pixels from the end.
    fn pos(&self, ch: f32) -> f32 {
        self.term.view as f32 * ch + self.frac
    }

    /// Stops where it is, at a whole row: the letters are about to change size.
    pub fn still(&mut self) {
        (self.pending, self.frac, self.trip) = (0.0, 0.0, None);
    }

    fn go(&mut self, px: f32, ch: f32) {
        let max = self.term.grid.history() as f32 * ch;
        let px = px.clamp(0.0, max);
        self.term.view = (px / ch) as usize;
        self.frac = px - self.term.view as f32 * ch;
    }

    /// Moves `px` back (negative: toward the end). `smooth`: sliding.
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

    /// Goes straight to the end (when typing).
    pub fn to_bottom(&mut self) -> bool {
        let was = self.term.view != 0 || self.frac != 0.0 || self.pending != 0.0;
        (self.pending, self.frac, self.term.view) = (0.0, 0.0, 0);
        was
    }

    /// Shows line `abs` a third of the way down the screen, if it is not in view.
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

    /// Advances the movements. Returns whether drawing has to go on.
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
        // It only travels when typing: with a program drawing it would be a mosquito around the screen.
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

    /// Where to draw the cursor, if it is not in its cell.
    pub fn cursor_at(&self) -> Option<(f32, f32)> {
        self.secret.cursor.filter(|_| self.term.view == 0 && self.frac == 0.0).or(self.trip)
    }

    pub fn moving(&self) -> bool {
        self.pending != 0.0 || self.trip.is_some()
    }

    /// The cell under (`x`, `y`) in pixels: absolute line and nearest edge between cells.
    pub fn edge_at(&self, x: f32, y: f32, cell: (usize, usize)) -> (usize, usize) {
        let (l, _) = self.cell_at(x, y, cell);
        let col = ((x - self.text.x0 as f32) / cell.0 as f32).round().clamp(0.0, self.term.cols() as f32);
        (l, col as usize)
    }

    /// The absolute line and the column under that point.
    pub fn cell_at(&self, x: f32, y: f32, cell: (usize, usize)) -> (usize, usize) {
        let col = ((x - self.text.x0 as f32) / cell.0 as f32).floor().clamp(0.0, (self.term.cols() - 1) as f32);
        let row = ((y - self.text.y0 as f32 - self.frac.round()) / cell.1 as f32).floor();
        let l = (self.term.view_top() as f32 + row.min((self.term.rows() - 1) as f32)).max(0.0);
        let (min, max) = self.term.grid.span();
        ((l as usize).clamp(min, max - 1), col as usize)
    }

    /// The number that is running, if the shell reports it.
    pub fn running(&self) -> Option<u32> {
        match self.term.shell {
            Shell::Running(id) => Some(id),
            _ => None,
        }
    }

    /// Would anything be lost by closing it?
    pub fn busy(&self) -> bool {
        self.ended.is_none()
            && match self.term.shell {
                Shell::Running(_) => true,
                Shell::Unknown => self.proc.busy,
                _ => false,
            }
    }

    /// The folder it is in, if it is on this machine.
    pub fn folder(&self) -> String {
        let c = &self.term.cwd;
        if !c.is_empty() && self.proc.remote.is_none() && Path::new(c).is_dir() {
            return c.clone();
        }
        self.proc.cwd.clone()
    }

    /// What it is called: what is running or, if nothing, where it is.
    pub fn title(&self, home: &Path) -> String {
        let t = self.term.title.trim();
        if let Some(c) = self.running().and_then(|id| self.term.command(id)) {
            // A program that sets its own title knows better what it is doing.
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

/// The last part of a path, with “~” for the home folder.
pub fn short_path(cwd: &str, home: &Path) -> String {
    let p = Path::new(cwd);
    if p == home {
        return "~".into();
    }
    p.file_name().map_or(cwd.to_string(), |n| n.to_string_lossy().into_owned())
}
