//! A terminal window: tabs, panes and what floats on top. It knows nothing about Wayland or
//! X11: it receives what happens, draws into an image and asks for the rest with `Cmd`.

pub mod demo;
mod draw;
mod ghost;
mod greet;
mod input;
pub(crate) mod live;
#[cfg(test)]
pub(crate) mod monkey;
pub(crate) mod secret;
#[cfg(test)]
pub mod tests;
pub(crate) mod work;

use crate::actions::{Action, Keymap};
use crate::chrome::{self, ButtonStyle, Chrome, ResizeEdge, WinButton};
use crate::config::{Bell, BoldColor, Config, OpenWith};
use crate::field::Field;
use crate::geom::Rect;
use crate::gfx::Res;
use crate::hints::{Book, Folder, Shelf};
use crate::i18n::tr;
use crate::layout::{Dir, Divider, Node, PaneId, neighbor};
use crate::menu::{Entry, Menu, Pick};
use crate::palette::{Choice, CommandPalette, Item};
use crate::pane::{Hello, Pane, Proc};
use crate::sysinfo::{Facts, Vitals};
use crate::termfont::{Sizes, TermFont, Wake};
use crate::text::Fonts;
use crate::theme::{self, Palette, SystemLook};
use crate::trf;
use crate::ui::Input;
use crate::view::{Area, Bold, Tones};
use crate::xdg;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use termkyn_vt::Term;
use termkyn_vt::select::Selection;
use termkyn_vt::term::{Decoders, Event, Progress};
use tiny_skia::Pixmap;

/// What the window asks of the program.
#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    /// Open a shell (or `argv`) for that pane.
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
    /// Fetch what was copied; it arrives later through `App::paste`.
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
    /// Check how much of the machine is in use; it arrives through `App::set_vitals`.
    Vitals,
    /// Read what was already used and which programs exist; it arrives through `App::set_shelf`.
    Shelf,
    /// Read what is in that folder; it arrives through `App::set_folder`.
    List(String),
    /// The folders where a shell looks for programs.
    Path(String),
    /// The last folder and the open tabs changed (to open them again).
    Session,
    // From the settings window.
    Config(Box<Config>),
    /// Show or hide the drop-down.
    DropDown,
    Install,
    Uninstall,
    /// Make it the terminal the desktop opens.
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
    /// The one for that many columns and rows, with cells of that size.
    pub fn of((cols, rows): (usize, usize), (cw, ch): (usize, usize)) -> Size {
        let n = |v: usize| v.min(65535) as u16;
        Size { cols: n(cols), rows: n(rows), w: n(cols * cw), h: n(rows * ch) }
    }
}

/// The shape of the pointer.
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
    /// The focused pane takes up everything.
    pub zoomed: bool,
    /// Typing goes to all of them at once.
    pub all: bool,
    pub name: Option<String>,
    /// Where it is drawn (so that it slides when it changes place).
    x: f32,
    w: f32,
}

/// What opens on top of everything and takes the keyboard.
enum Modal {
    Menu(Menu),
    Palette(Box<CommandPalette>),
    Ask(Dialog),
    /// Letters over each link in view.
    Links(Vec<(String, termkyn_vt::select::Link)>, String),
}

/// A question with two buttons.
struct Dialog {
    title: String,
    text: Vec<String>,
    /// What is going to be pasted, or where to type a name.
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

/// The search in the pane.
struct Find {
    pane: PaneId,
    field: Field,
    /// When it was last searched and with what content.
    at: f64,
    stale: bool,
}

struct Toast {
    text: String,
    glyph: &'static str,
    t0: f64,
}

impl Toast {
    /// How long it stays: as long as it takes to read.
    fn stay(&self) -> f64 {
        (0.9 + 0.055 * self.text.chars().count() as f64).clamp(1.5, 7.0)
    }
}

/// What is being dragged.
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
    /// The program receives the mouse.
    App(PaneId),
    /// The top bar: as soon as the pointer moves, the window is moved.
    Window,
    Modal,
}

pub struct App {
    pub cfg: Config,
    pub sys: SystemLook,
    pub keys: Keymap,
    pal: Palette,
    /// The resources for the window buttons and the menus.
    res: Res,
    sizes: Sizes,
    /// The pane whose size is being told, in columns and rows, and since when.
    hint: Option<(PaneId, f64)>,
    wake: Option<Wake>,
    pub decoders: Option<Decoders>,
    pub chrome: Chrome,
    pub fullscreen: bool,
    /// It is the drop-down: no window buttons and no edges to resize.
    pub dropdown: bool,
    size: (f32, f32),
    pub scale: f32,
    /// The window, when it is not drawn straight on what the desktop reads.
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
    /// The command under the pointer.
    hover_command: Option<(PaneId, u32)>,
    wheel: f32,
    tab_scroll: f32,
    preedit: String,
    cmds: Vec<Cmd>,
    damage: Vec<Area>,
    /// What has to be redone.
    dirty: draw::Dirty,
    last: f64,
    now: f64,
    blink_on: bool,
    /// The color of the line that tells where you are, as it was drawn.
    warned: Option<crate::color::Rgba>,
    typing: bool,
    /// The window button drawn lit, and whether it is drawn pressed.
    lit: Option<(WinButton, bool)>,
    /// Something that floats was drawn halfway through its animation.
    moving: bool,
    title: String,
    /// The names of the tabs, as they were drawn.
    names: Vec<String>,
    home: PathBuf,
    /// Where each floating thing was drawn.
    over: Vec<Rect>,
    buttons: Vec<(Rect, input::Spot)>,
    hover_spot: Option<input::Spot>,
    hover_since: f64,
    /// Already clicked: the tooltip with the name does not come back until the pointer leaves the
    /// button.
    tip_done: bool,
    /// The scrollbar under the pointer.
    hover_bar: Option<PaneId>,
    pressed: Option<input::Spot>,
    pressed_link: Option<termkyn_vt::select::Link>,
    /// The mouse button that is pressed, and the last cell reported to the program.
    held: Option<termkyn_vt::keys::Button>,
    last_cell: Option<(PaneId, (usize, usize))>,
    /// Where the tabs go.
    strip: Rect,
    /// Is there room for the “+”?
    roomy: bool,
    /// The commands already used, from newest to oldest.
    pub used: Vec<String>,
    /// What is known for suggesting, and what is being suggested.
    book: Book,
    ghost: Option<ghost::Ghost>,
    asked: ghost::Asked,
    /// What is known about the machine, for the welcome.
    facts: Option<Arc<Facts>>,
    vitals: Option<Vitals>,
    /// There was already one in this window.
    greeted: bool,
    /// The hour on the clock, if it is not the real one (tests and previews).
    hour: Option<u32>,
}

/// The smallest and the largest the letters can get, in points.
const SIZES: (f32, f32) = (6.0, 72.0);

/// How many points over `size` it ends up being, without going past the limits.
fn grown(size: f32, by: f32) -> f32 {
    (((size + by).clamp(SIZES.0, SIZES.1) - size) * 100.0).round() / 100.0
}

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl App {
    pub fn new(cfg: Config, sys: SystemLook, fonts: Fonts, wake: Option<Wake>) -> App {
        let pal = Palette::over_terminal(&cfg, &sys);
        let sizes = Sizes::new(|_| TermFont::new(&cfg.text, cfg.text.size, 1.0, wake.clone()));
        let mut a = App {
            keys: Keymap::new(&cfg),
            pal,
            res: Res::new(fonts),
            sizes,
            hint: None,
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
            warned: None,
            typing: true,
            lit: None,
            title: String::new(),
            names: Vec::new(),
            moving: false,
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
            book: Book::default(),
            ghost: None,
            asked: ghost::Asked::default(),
            facts: None,
            vitals: None,
            greeted: false,
            hour: None,
            cfg,
            sys,
        };
        a.style_window();
        a
    }

    /// What was asked for since the last time.
    pub fn take(&mut self) -> Vec<Cmd> {
        let v = std::mem::take(&mut self.cmds);
        // A program does not start until the size of its pane is known: otherwise it draws twice.
        let unplaced = |c: &Cmd| match c {
            // Nor until the welcome was written, which goes first.
            Cmd::Spawn { pane, .. } => {
                self.panes.get(pane).is_some_and(|p| p.told == (0, 0) || matches!(p.hello, Hello::Waiting(_)))
            }
            _ => false,
        };
        let (later, v): (Vec<Cmd>, Vec<Cmd>) = v.into_iter().partition(unplaced);
        self.cmds = later;
        v
    }

    /// The exact size for that many columns and rows, with the frame.
    pub fn natural(&self, cols: usize, rows: usize) -> (f32, f32) {
        let cell = |f: &TermFont| (f.m.w, f.m.h);
        let (cw, ch) = if self.scale == 1.0 {
            cell(self.sizes.of(0.0))
        } else {
            cell(&TermFont::new(&self.cfg.text, self.cfg.text.size, 1.0, None))
        };
        let (l, t, r, b) = self.paddings();
        let m = 2.0 * self.chrome.margin();
        ((cols * cw) as f32 + l + r + m, (rows * ch) as f32 + t + b + self.bar_h().max(chrome::TABS_H) + m)
    }

    /// The configuration or the look of the system changed.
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
            self.remake_fonts();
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
        self.share_programs();
        self.style_window();
        self.redraw_greetings();
        self.dirty.everything();
    }

    fn style_window(&mut self) {
        self.chrome.style = ButtonStyle::of(self.cfg.general.window_buttons);
        (self.chrome.can_minimize, self.chrome.can_maximize) = (!self.dropdown, !self.dropdown);
    }

    /// The letters of each size in use: the ones missing are made, and all of them if `anew`.
    fn make_fonts(&mut self, anew: bool) {
        let (text, scale, wake) = (&self.cfg.text, self.scale, &self.wake);
        let make = |grown: f32| TermFont::new(text, text.size + grown, scale, wake.clone());
        if anew {
            self.sizes = Sizes::new(make);
        }
        let used: Vec<f32> = self.panes.values().map(|p| p.grown).collect();
        self.sizes.keep(&used, make);
    }

    fn remake_fonts(&mut self) {
        // The chosen size may have changed: none goes past the limits.
        let size = self.cfg.text.size;
        self.panes.values_mut().for_each(|p| p.grown = grown(size, p.grown));
        self.make_fonts(true);
        self.redraw_greetings();
        self.dirty.layout = true;
        self.dirty.everything();
    }

    /// New size (in logical points, with the shadow margin) and scale.
    pub fn resize(&mut self, w: f32, h: f32, scale: f32) {
        if self.size == (w, h) && self.scale == scale {
            return;
        }
        let rescale = self.scale != scale;
        (self.size, self.scale) = ((w, h), scale);
        self.pm = None;
        if rescale {
            self.remake_fonts();
        }
        self.dirty.layout = true;
        self.dirty.everything();
    }

    /// Something about the frame changed (focus, maximized, who draws it).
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

    // ------------------------------------------------------------ tabs and panes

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
        self.share_programs();
        // With whatever size it gets: it is sent when the panes are laid out.
        self.cmds.push(Cmd::Spawn { pane: id, cwd, argv, size: Size::default() });
        self.dirty.layout = true;
        self.dirty.everything();
        id
    }

    /// Opens a tab. With an empty `cwd`, wherever the configuration says.
    pub fn open_tab(&mut self, cwd: String, argv: Vec<String>) -> PaneId {
        let cwd = if cwd.is_empty() && self.cfg.tabs.open_in == OpenWith::Same {
            self.current().map(Pane::folder).unwrap_or_default()
        } else {
            cwd
        };
        let alone = argv.is_empty();
        let pane = self.new_pane(cwd, argv);
        if alone {
            self.greet(pane);
        }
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

    /// The tabs from last time.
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

    /// Removes a pane (it finished, or was closed). With the last one goes the tab, and with the
    /// last tab, the window.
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

    /// Closes, or asks if something is working.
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
            vec![trf!("Still running: {}", busy[0])]
        } else {
            vec![trf!("{} programs are running.", busy.len())]
        };
        self.ask(Dialog {
            title: tr("Close anyway?").into(),
            text,
            sample: None,
            field: None,
            yes: tr("Close").into(),
            danger: true,
            then,
            focus_yes: true,
            t0: self.now,
        });
    }

    /// The button that closes the window (or closing it from outside).
    pub fn close_window(&mut self) {
        self.close_asking(Then::CloseWindow);
    }

    fn ask(&mut self, d: Dialog) {
        self.modal = Some(Modal::Ask(d));
        self.dirty.over = true;
    }

    /// A question was accepted.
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

    // ------------------------------------------------------------ what comes from the programs

    /// Output from a program.
    pub fn output(&mut self, id: PaneId, data: &[u8]) {
        let shown = self.tab().is_some_and(|t| t.root.leaves().contains(&id));
        let Some(p) = self.panes.get_mut(&id) else { return };
        p.term.feed(data);
        p.live.fresh = true;
        if let Some(j) = &mut p.job {
            j.fresh = true;
        }
        if p.selection.is_some_and(|s| !s.still_valid(&p.term)) {
            // The screen moved, or what was selected changed.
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
            Event::Title(_) => {}
            Event::Progress(v) => self.job_told(id, v),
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
            Event::Path(p) => self.cmds.push(Cmd::Path(p)),
            Event::CommandStarted(n) => {
                p.slip = None;
                let Some(c) = p.term.command(n).filter(|c| !c.text.is_empty()) else { return };
                let (text, private, cwd) = (c.text.clone(), c.private, c.cwd.clone());
                self.job_started(id, n, &text);
                // A leading space means it should not be recorded: not here either.
                if !private {
                    self.book.ran(&text, &cwd);
                    self.used.retain(|u| *u != text);
                    self.used.insert(0, text);
                    self.used.truncate(400);
                }
            }
            Event::CommandDone(n) => {
                let Some(c) = p.term.command(n) else { return };
                self.book.stale();
                // It may have installed something, or written a new name.
                self.asked.again();
                p.slip = c.exit.filter(|e| *e != 0 && !c.private).map(|e| (c.text.clone(), e));
                if c.exit == Some(127) {
                    self.book.forget(&c.text);
                }
                let took = c.took.unwrap_or_default();
                let k = &self.cfg.commands;
                if !seen && took.as_secs_f32() >= k.notify_secs {
                    p.alert = !shown || !self.chrome.active;
                    if k.notify && !self.chrome.active {
                        let time = crate::view::duration(took);
                        let body = match c.exit {
                            Some(0) | None => trf!("Finished fine in {}.", time),
                            Some(e) => trf!("Ended with error {} in {}.", e, time),
                        };
                        self.cmds.push(Cmd::Notify { title: c.text.clone(), body, pane: id });
                    }
                }
                self.job_done(id, n);
            }
        }
    }

    /// The program of a pane finished.
    pub fn ended(&mut self, id: PaneId, code: i32) {
        let now = self.now;
        let Some(p) = self.panes.get_mut(&id) else { return };
        p.ended = Some(code);
        // If it never got to start, let the reason show.
        if code != 0 && now - p.born < 2.0 {
            let text = trf!("The program ended with error {}. Press Enter to close.", code);
            p.term.feed(format!("\r\n\x1b[2m{text}\x1b[0m\x1b[?25l").as_bytes());
            self.dirty.text = true;
            return;
        }
        self.remove_pane(id);
    }

    /// What was found out about the running program.
    pub fn set_proc(&mut self, id: PaneId, proc: Proc) {
        if let Some(p) = self.panes.get_mut(&id).filter(|p| p.proc != proc) {
            p.proc = proc;
            self.dirty.bar = true;
            self.share_programs();
        }
    }

    /// Shows that pane (when a notification is clicked).
    pub fn show_pane(&mut self, id: PaneId) {
        if let Some(i) = self.tabs.iter().position(|t| t.root.leaves().contains(&id)) {
            self.select_tab(i);
            self.focus_pane(id);
        }
    }

    // ------------------------------------------------------------ copy and paste

    /// The panes that receive what is typed.
    fn targets(&self) -> Vec<PaneId> {
        match self.tab() {
            Some(t) if t.all => t.root.leaves(),
            Some(t) => vec![t.focus],
            None => Vec::new(),
        }
    }

    /// What was copied arrived.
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
        // A program that knows it is a paste runs nothing; neither does the shell with several lines.
        let safe = to.iter().all(|p| self.panes.get(p).is_some_and(|p| p.term.modes.paste || p.term.in_alt()));
        if self.cfg.r#use.paste_warning && (lines > 1 || text.len() > body.len()) && !safe {
            let sample: String = body.lines().take(7).map(|l| format!("{l}\n")).collect();
            let title = if lines == 1 { tr("Paste and run?").into() } else { trf!("Paste {} lines?", lines) };
            self.ask(Dialog {
                title,
                text: vec![tr("Each line runs as soon as it is pasted.").into()],
                sample: Some(sample),
                field: None,
                yes: tr("Paste").into(),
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
                p.secret.typed(&b, self.now);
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
        self.say(tr("Copied"), "copy");
        self.dirty.text = true;
        true
    }

    fn copy_text(&mut self, text: String) {
        if !text.is_empty() {
            self.cmds.push(Cmd::Copy { text, primary: false });
            self.say(tr("Copied"), "copy");
        }
    }

    pub fn say(&mut self, text: &str, glyph: &'static str) {
        self.toast = Some(Toast { text: text.into(), glyph, t0: self.now });
        self.dirty.over = true;
    }

    // ------------------------------------------------------------ actions

    /// Does something. `false`: not possible right now (and the key is for the program).
    pub fn act(&mut self, a: Action) -> bool {
        use Action::*;
        let alt = self.current().is_some_and(|p| p.term.in_alt());
        let panes = self.tab().map_or(0, |t| t.root.leaves().len());
        let ch = self.metrics().h as f32;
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
                    self.say(tr("Nothing is selected"), "info");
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
                    _ => self.say(tr("There is no output to copy yet"), "info"),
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
                // Without knowing where the prompt is, let the shell show it again.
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
                    self.say(tr("You need more than one pane"), "info");
                    return true;
                }
                let Some(t) = self.tabs.get_mut(self.active) else { return false };
                t.all = !t.all;
                let text = if t.all { tr("Typing in every pane") } else { tr("Typing in one pane") };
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
                    title: tr("Tab name").into(),
                    text: vec![tr("Leave it empty for the usual one.").into()],
                    sample: None,
                    field: Some(Field::new(&now)),
                    yes: tr("Save").into(),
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
            Bigger | Smaller | NormalSize => {
                let Some(id) = self.tab().map(|t| t.focus) else { return false };
                self.grow(
                    id,
                    match a {
                        Bigger => Some(1.0),
                        Smaller => Some(-1.0),
                        _ => None,
                    },
                );
            }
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

    /// Makes the letters of a pane that many points larger, or leaves them as they were chosen. The
    /// window keeps its size: what changes is how many columns and rows fit.
    fn grow(&mut self, id: PaneId, by: Option<f32>) {
        let size = self.cfg.text.size;
        let Some(p) = self.panes.get_mut(&id) else { return };
        let to = by.map_or(0.0, |by| grown(size, p.grown + by));
        self.hint = Some((id, self.now));
        self.dirty.over = true;
        if to == p.grown {
            return;
        }
        p.grown = to;
        p.still();
        p.view.forget();
        if let Hello::Shown(s) = &mut p.hello {
            s.stale = true;
        }
        self.make_fonts(false);
        self.dirty.layout = true;
        self.dirty.everything();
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
                _ => self.say(tr("That command printed nothing"), "info"),
            },
            Pick::CloseOthers => {
                if let Some(id) = self.tab().map(|t| t.id) {
                    self.close_asking(Then::CloseOthers(id));
                }
            }
            Pick::Shut => {}
        }
    }

    // ------------------------------------------------------------ what opens on top

    fn open_menu(&mut self, entries: Vec<Entry>, at: (f32, f32)) {
        let area = self.chrome.window(self.size.0, self.size.1);
        self.modal = Some(Modal::Menu(Menu::new(entries, at, area, &self.res.fonts, self.now)));
        (self.ui.just_pressed, self.ui.right_pressed, self.ui.press_pos) = (false, false, None);
        self.dirty.over = true;
    }

    /// The right-click menu on the text.
    fn pane_menu(&mut self, at: (f32, f32), link: Option<termkyn_vt::select::Link>, command: Option<u32>) {
        let Some(p) = self.current() else { return };
        let k = &self.keys;
        let mut v = Vec::new();
        if let Some(l) = link {
            let label = if l.url { tr("Open the link") } else { tr("Open the file") };
            v.push(Entry::new(label, "globe", Pick::OpenLink(l.clone())));
            v.push(Entry::new(tr("Copy the link"), "link", Pick::CopyText(l.target)));
            v.push(Entry::Separator);
        }
        v.push(Entry::action(Action::Copy, k).only_if(p.selection.is_some_and(|s| !s.is_empty())));
        v.push(Entry::action(Action::Paste, k));
        v.push(Entry::action(Action::SelectAll, k));
        if let Some(id) = command.filter(|id| p.term.command(*id).is_some_and(|c| c.took.is_some())) {
            v.push(Entry::Separator);
            v.push(Entry::new(tr("Copy the output"), "copy-out", Pick::CopyResult(id)));
            v.push(Entry::new(tr("Copy the command"), "copy", Pick::CopyCommand(id)));
            v.push(Entry::new(tr("Run the command again"), "repeat", Pick::Again(id)));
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

    /// The one of the three dots in the bar.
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
            Entry::new(tr("Close the others"), "layers", Pick::CloseOthers).only_if(many),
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
            // What was being looked at stays selected.
            let m = p.found_now.and_then(|i| p.found.get(i).copied());
            p.selection = m.map(|(a, b)| Selection::range(&p.term, a, b)).or(p.selection);
            p.found.clear();
            p.found_now = None;
        }
        self.dirty.over = true;
        self.dirty.text = true;
    }

    /// The search has the keyboard.
    fn find_focused(&self) -> bool {
        self.modal.is_none() && self.find.as_ref().is_some_and(|f| self.tab().is_some_and(|t| t.focus == f.pane))
    }

    /// Searches again. `jump`: goes to the nearest match.
    fn search(&mut self, jump: bool) {
        let now = self.now;
        let Some(f) = &mut self.find else { return };
        let Some(p) = self.panes.get_mut(&f.pane) else { return };
        (f.at, f.stale) = (now, false);
        let was = p.found_now.and_then(|i| p.found.get(i).copied());
        p.found = p.term.find(&f.field.text, 20_000);
        // The same one as before or, if it is gone, the last one in view or the previous one.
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
            self.say(tr("There are no links in view"), "info");
            return;
        }
        // The most comfortable letters first, and the lowest links first.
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
                hint: tr("Tab").into(),
                what: Choice::Tab(t.id),
                also: "tab",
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
                label: trf!("Connect to {}", h),
                glyph: "server",
                hint: "ssh".into(),
                what: Choice::Run(vec!["ssh".into(), h]),
                also: "ssh connection",
            });
        }
        for c in self.used.iter().filter(|c| !c.contains('\n')).take(200) {
            items.push(Item {
                label: c.clone(),
                glyph: "history",
                hint: tr("Used before").into(),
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

    // ------------------------------------------------------------ titles

    pub fn tab_title(&self, i: usize) -> String {
        let Some(t) = self.tabs.get(i) else { return String::new() };
        let own = t.name.clone().or_else(|| self.panes.get(&t.focus).map(|p| p.title(&self.home)));
        own.filter(|n| !n.is_empty()).unwrap_or_else(|| "Termkyn".into())
    }

    fn tab_progress(&self, t: &Tab) -> Option<Progress> {
        t.root.leaves().iter().filter_map(|p| self.panes.get(p)).find_map(|p| self.pane_progress(p))
    }

    /// The top bar can be hidden when it is not needed.
    fn bar_h(&self) -> f32 {
        if (self.fullscreen || !self.chrome.csd) && self.tabs.len() < 2 { 0.0 } else { chrome::TABS_H }
    }

    /// What is left for the panes.
    fn body(&self) -> Rect {
        let w = self.chrome.window(self.size.0, self.size.1);
        let top = self.bar_h();
        Rect::new(w.x, w.y + top, w.w, (w.h - top).max(0.0))
    }

    /// Space around the text: left, top, right, bottom.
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
            bold: match self.cfg.text.bold {
                BoldColor::Color => Bold::Ink(pal.bold.bytes()),
                BoldColor::Bright => Bold::Bright,
                BoldColor::Same => Bold::Same,
            },
            strength: if focus || !self.cfg.tabs.dim { 1.0 } else { 0.66 },
            marks: self.cfg.commands.marks,
        }
    }
}

/// The machines listed in `~/.ssh/config`.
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
