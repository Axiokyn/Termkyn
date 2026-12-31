//! The program: brings the windows, the panes and the desktop together in a single loop.

use crate::install;
use crate::ipc::{self, Door, Only};
use crate::out;
use crate::place::{Place, Sizes};
use crate::pty::{Done, Pty};
use crate::screen::{Conf, Ev, Kindw, Ready, Screen, Shape, Spec, WinId};
use crate::shell;
use crate::util::now;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use termkyn_core::app::{App, Cmd, Pointer};
use termkyn_core::chrome::TABS_H;
use termkyn_core::config::{Config, Greeting};
use termkyn_core::face::{Due, Face};
use termkyn_core::fontdb;
use termkyn_core::hints::{self, Folder, Shelf, Stamp};
use termkyn_core::layout::PaneId;
use termkyn_core::settings_ui::{self, Info, SettingsWin};
use termkyn_core::sysinfo::{self, Facts, Sampler};
use termkyn_core::termfont::Wake;
use termkyn_core::text::Fonts;
use termkyn_core::theme::{SystemLook, background};
use termkyn_core::trf;
use termkyn_core::view::Area;
use termkyn_core::xdg;
use termkyn_vt::term::Decoders;

/// How long programs are read, at most, before attending to the rest again.
const READ_BUDGET: f64 = 0.004;
/// After the last output, how long to wait in case there is more (so it is not seen half done),
/// and the most a frame is delayed for that.
const SETTLE: f64 = 0.0007;
const SETTLE_MAX: f64 = 0.006;
/// How often what the machine is like is read again (packages change), when opening a window.
const FACTS_AGE: f64 = 120.0;
/// And the shell history.
const SHELF_AGE: f64 = 60.0;
/// How many folders of programs are looked at.
const MAX_DIRS: usize = 100;
/// How long after the last frame a window is considered still.
const STILL: f64 = 3.0;
/// The most that is pasted at once.
const MAX_PASTE: usize = 64 << 20;

/// What a window is opened with.
#[derive(Clone, Debug, Default)]
pub struct Open {
    pub cwd: String,
    pub argv: Vec<String>,
    /// The first one reopens what was there last time.
    pub first: bool,
    pub token: Option<String>,
    pub dropdown: bool,
}

/// What is seen in a window.
enum View {
    Term(Box<App>),
    Settings(Box<SettingsWin>),
}

impl View {
    fn face(&self) -> &dyn Face {
        match self {
            View::Term(a) => &**a,
            View::Settings(s) => &**s,
        }
    }

    fn face_mut(&mut self) -> &mut dyn Face {
        match self {
            View::Term(a) => &mut **a,
            View::Settings(s) => &mut **s,
        }
    }

    fn take(&mut self) -> Vec<Cmd> {
        match self {
            View::Term(a) => a.take(),
            View::Settings(s) => s.take(),
        }
    }
}

struct Win {
    id: WinId,
    view: View,
    /// The last thing the desktop said, and what size it ended up with (without the shadow).
    conf: Option<Conf>,
    size: Sizes,
    shape: Option<Shape>,
    pointer: Pointer,
    /// Changes that could not be shown yet.
    owed: Vec<Area>,
    /// The desktop had no image free to draw on.
    stuck: bool,
    /// When to give back the memory that is only needed while things move.
    rest_at: Option<f64>,
    /// Output arrived and it is worth waiting a little: since when, and the last one.
    fed: Option<(f64, f64)>,
    /// When it asked to be drawn again.
    due: Due,
    maximized: bool,
    fullscreen: bool,
    /// The drop-down, while it is not visible.
    hidden: bool,
}

/// Something being read from the clipboard.
struct Incoming {
    win: WinId,
    fd: OwnedFd,
    data: Vec<u8>,
    files: bool,
    since: f64,
}

/// A notification that was clicked: which pane it was from and the permission to come to the
/// front.
type Clicked = (PaneId, Option<String>);

pub struct Host {
    screen: Box<dyn Screen>,
    pub cfg: Config,
    sys: SystemLook,
    fonts: Fonts,
    wins: Vec<Win>,
    ptys: HashMap<PaneId, Pty>,
    done: (Sender<Done>, Receiver<Done>),
    /// Notifications that were clicked: which pane they were from.
    clicked: (Sender<Clicked>, Receiver<Clicked>),
    /// What is known about the machine, for the welcome. It is read in another thread.
    facts: (Sender<Facts>, Receiver<Facts>),
    known: Option<Arc<Facts>>,
    /// When it was last requested, and for which shell.
    facts_at: Option<(f64, String)>,
    /// What was already used and the programs there are, for suggestions; and the folders that were
    /// looked at. Everything is read in another thread.
    shelf: (Sender<(Shelf, Stamp)>, Receiver<(Shelf, Stamp)>),
    shelf_known: Option<Arc<Shelf>>,
    shelf_at: Option<f64>,
    /// Where the programs are, and when each folder had last changed when it was read.
    dirs: Vec<String>,
    stamp: Stamp,
    folders: (Sender<Folder>, Receiver<Folder>),
    sampler: Sampler,
    pipe: (OwnedFd, Arc<OwnedFd>),
    incoming: Vec<Incoming>,
    watch: Option<out::Watch>,
    /// Where the other Termkyns ask for the drop-down and for the settings, if they are here.
    pub ipc: Option<Door>,
    settings_door: Option<Door>,
    next_id: WinId,
    session_at: Option<f64>,
    /// The size of the last window, not saved yet.
    place: Option<Place>,
    /// What was chosen in the settings and not saved yet.
    wanted: Option<Config>,
    /// From when what is being dragged can be applied again.
    live_at: f64,
    /// When the drop-down hid by itself.
    hidden_at: f64,
    buf: Vec<u8>,
    pub quit: bool,
}

impl Win {
    fn app(&self) -> Option<&App> {
        match &self.view {
            View::Term(a) => Some(a),
            View::Settings(_) => None,
        }
    }

    fn app_mut(&mut self) -> Option<&mut App> {
        match &mut self.view {
            View::Term(a) => Some(a),
            View::Settings(_) => None,
        }
    }

    /// The whole window, in pixels.
    fn all(&self) -> Area {
        let (w, h) = self.view.face().pixels();
        Area::new(0, 0, w as i32, h as i32)
    }

    /// The terminal where that pane is.
    fn holding(&mut self, id: PaneId) -> Option<&mut App> {
        self.app_mut().filter(|a| a.panes.contains_key(&id))
    }
}

/// Tells the desktop what shape the pointer has, if it changed.
fn show_pointer(screen: &mut dyn Screen, w: &mut Win) {
    let p = w.view.face().pointer();
    if w.pointer != p {
        w.pointer = p;
        screen.pointer(w.id, p);
    }
}

/// Where the programs are, before any shell says so.
fn program_dirs() -> Vec<String> {
    let home = xdg::home();
    // These are added by the shell on startup.
    let own = [".local/bin", ".cargo/bin", "bin"].map(|d| home.join(d).to_string_lossy().into_owned());
    let path = std::env::var("PATH").unwrap_or_default();
    path.split(':').filter(|d| d.starts_with('/')).map(str::to_string).chain(own).collect()
}

impl Host {
    pub fn new(screen: Box<dyn Screen>, cfg: Config, fonts: Fonts) -> Result<Host, String> {
        use rustix::pipe::{PipeFlags, pipe_with};
        let (rd, wr) = pipe_with(PipeFlags::CLOEXEC | PipeFlags::NONBLOCK).map_err(|e| e.to_string())?;
        shell::prepare();
        let sys = SystemLook::detect();
        shell::style(&cfg, &sys);
        let mut h = Host {
            screen,
            sys,
            fonts,
            cfg,
            wins: Vec::new(),
            ptys: HashMap::new(),
            done: channel(),
            clicked: channel(),
            facts: channel(),
            known: None,
            facts_at: None,
            shelf: channel(),
            shelf_known: None,
            shelf_at: None,
            dirs: program_dirs(),
            stamp: Stamp::new(),
            folders: channel(),
            sampler: Sampler::default(),
            pipe: (rd, Arc::new(wr)),
            incoming: Vec::new(),
            watch: out::Watch::new(),
            ipc: None,
            settings_door: None,
            next_id: 1,
            session_at: None,
            place: None,
            wanted: None,
            live_at: 0.0,
            hidden_at: f64::MIN,
            buf: vec![0; 64 << 10],
            quit: false,
        };
        // As early as possible: by the time the desktop sets up the window, it has been read.
        if h.cfg.welcome.style != Greeting::None {
            h.read_facts();
        }
        Ok(h)
    }

    /// Reads what the machine is like, if it has not been looked at for a while.
    fn read_facts(&mut self) {
        let sh = shell::name(&self.cfg);
        let t = now();
        if self.facts_at.as_ref().is_some_and(|(at, s)| t - at < FACTS_AGE && *s == sh) {
            return;
        }
        self.facts_at = Some((t, sh.clone()));
        let (to, wake) = (self.facts.0.clone(), self.waker());
        std::thread::spawn(move || {
            let _ = to.send(sysinfo::read(Path::new("/"), &xdg::home(), &sh));
            wake();
        });
    }

    /// For suggestions: what was already read, and if that was a while ago, it is read again.
    fn read_shelf(&mut self, win: WinId) {
        if let Some(s) = self.shelf_known.clone() {
            self.with(win, |w| w.app_mut().into_iter().for_each(|a| a.set_shelf(s.clone())));
        }
        let t = now();
        // Shortly after, only if there is something new among the programs.
        let recent = self.shelf_at.is_some_and(|at| t - at < SHELF_AGE);
        if !recent {
            self.shelf_at = Some(t);
        }
        let (to, wake, sh) = (self.shelf.0.clone(), self.waker(), shell::name(&self.cfg));
        let (path, old) = (self.dirs.join(":"), self.stamp.clone());
        std::thread::spawn(move || {
            let stamp = hints::stamp(&path);
            if !recent || stamp != old {
                let _ = to.send((hints::read(&xdg::home(), &sh, &path), stamp));
                wake();
            }
        });
    }

    /// The folders where a shell looks for programs: those of an environment, for example.
    fn add_dirs(&mut self, path: &str, win: WinId) {
        let before = self.dirs.len();
        for d in path.split(':').filter(|d| d.starts_with('/')) {
            if self.dirs.len() < MAX_DIRS && !self.dirs.iter().any(|k| k == d) {
                self.dirs.push(d.into());
            }
        }
        // If nobody asked yet, there is no hurry.
        if self.dirs.len() > before && self.shelf_at.is_some() {
            self.read_shelf(win);
        }
    }

    /// Checks whether those programs are asking for a password.
    fn look_secrets(&mut self, ids: impl IntoIterator<Item = PaneId>) {
        for id in ids {
            let Some(on) = self.ptys.get(&id).map(Pty::secret) else { continue };
            if let Some(a) = self.wins.iter_mut().find_map(|w| w.holding(id)) {
                a.set_secret(id, on);
            }
        }
    }

    /// Before something typed reaches a window.
    fn before_typing(&mut self, id: WinId) {
        let panes = self.win(id).and_then(|w| w.app()).map(|a| a.panes.keys().copied().collect::<Vec<_>>());
        self.look_secrets(panes.unwrap_or_default());
    }

    /// Something that wakes the loop from another thread.
    fn waker(&self) -> Wake {
        let fd = self.pipe.1.clone();
        Arc::new(move || {
            let _ = rustix::io::write(&*fd, &[1]);
        })
    }

    pub fn open_window(&mut self, o: Open) {
        let mut app = App::new(self.cfg.clone(), self.sys.clone(), self.fonts.clone(), Some(self.waker()));
        app.decoders = Some(Decoders { image: out::decode_image, inflate: out::inflate });
        app.dropdown = o.dropdown;
        app.used = out::read_used();
        if self.cfg.welcome.style != Greeting::None {
            self.read_facts();
            if let Some(f) = &self.known {
                app.set_facts(f.clone());
            }
        }
        let saved = if o.first && self.cfg.tabs.restore && o.argv.is_empty() && o.cwd.is_empty() {
            out::read_session()
        } else {
            Vec::new()
        };
        if saved.is_empty() {
            app.open_tab(o.cwd, o.argv);
        } else {
            app.open_session(saved);
        }
        let (w, h) = app.natural(out::cells().0, out::cells().1);
        let m = 2.0 * app.chrome.margin();
        let min = (240.0, TABS_H + 60.0);
        // As the last one was left. Maximized, only if there is no other: it would cover it.
        let last = if o.dropdown { None } else { self.place.or_else(out::read_place) };
        let size = last.map_or((w - m, h - m), |p| (p.size.0.max(min.0), p.size.1.max(min.1)));
        let alone = !self.wins.iter().any(|w| w.app().is_some_and(|a| !a.dropdown));
        let maximized = alone && last.is_some_and(|p| p.maximized);
        let id = self.next_id;
        self.next_id += 1;
        let kind = if o.dropdown { drop_kind(&self.cfg) } else { Kindw::Window };
        let spec = Spec { title: "Termkyn".into(), kind, size, min, maximized, token: o.token };
        self.add(id, View::Term(Box::new(app)), &spec);
    }

    fn add(&mut self, id: WinId, view: View, spec: &Spec) {
        self.screen.open(id, spec);
        self.wins.push(Win {
            id,
            view,
            conf: None,
            size: Sizes::new(spec.size),
            shape: None,
            pointer: Pointer::Arrow,
            owed: Vec::new(),
            stuck: false,
            rest_at: None,
            fed: None,
            due: Due::default(),
            maximized: false,
            fullscreen: false,
            hidden: false,
        });
    }

    /// The settings window: only one, here or in another Termkyn; if it is already there, it comes
    /// to the front.
    pub fn open_settings(&mut self, token: Option<String>) {
        if let Some(w) = self.wins.iter().find(|w| w.app().is_none()) {
            self.screen.raise(w.id, token);
            return;
        }
        if ipc::ask(Only::Settings, token.as_deref()) {
            return;
        }
        self.settings_door = ipc::listen(Only::Settings);
        // So that the previews of the welcome are of this machine.
        self.read_facts();
        let win = SettingsWin::new(self.cfg.clone(), self.sys.clone(), self.info(), self.fonts.clone());
        let id = self.next_id;
        self.next_id += 1;
        let title = trf!("{} Settings", "Termkyn");
        let (size, min) = (settings_ui::SIZE, settings_ui::MIN);
        let spec = Spec { title, kind: Kindw::Window, size, min, maximized: false, token };
        self.add(id, View::Settings(Box::new(win)), &spec);
    }

    /// What the machine has, for the settings window.
    fn info(&self) -> Info {
        Info {
            fonts: fontdb::monospaced(),
            installed: install::installed(),
            flatpak: crate::flatpak::launcher().is_some(),
            main: install::is_main(),
            blur: self.screen.has_blur(),
            dropdown: self.screen.has_edges(),
        }
    }

    /// What was chosen in the settings: it is saved and applied to everything open. While a slider
    /// is being dragged it shows as you go, and it is saved only on release.
    fn new_config(&mut self, t: f64) {
        if self.sliding() {
            if t >= self.live_at
                && let Some(c) = self.wanted.as_ref().map(|c| c.while_dragging(&self.cfg))
                && c != self.cfg
            {
                self.apply(c, self.sys.clone());
            }
        } else if let Some(cfg) = self.save_wanted() {
            self.apply(cfg, self.sys.clone());
        }
    }

    fn save_wanted(&mut self) -> Option<Config> {
        let cfg = self.wanted.take()?;
        if let Err(e) = cfg.save_to(&Config::path()) {
            eprintln!("termkyn: {e}");
        }
        Some(cfg)
    }

    /// A settings slider is being held.
    fn sliding(&self) -> bool {
        self.wins.iter().any(|w| matches!(&w.view, View::Settings(s) if s.dragging()))
    }

    fn apply(&mut self, cfg: Config, sys: SystemLook) {
        termkyn_core::i18n::set(cfg.general.language);
        // Its colors are shifted if they do not stand out from the background.
        let paper = |c: &Config, s: &SystemLook| background(c, s).bytes();
        if self.cfg.prompt != cfg.prompt || paper(&self.cfg, &self.sys) != paper(&cfg, &sys) {
            shell::style(&cfg, &sys);
        }
        let moved = drop_kind(&self.cfg) != drop_kind(&cfg);
        (self.sys, self.cfg) = (sys, cfg);
        for w in &mut self.wins {
            match &mut w.view {
                View::Term(a) => a.set_config(self.cfg.clone(), self.sys.clone()),
                // What is being dragged is already there, and more up to date.
                View::Settings(s) if s.dragging() => {}
                View::Settings(s) => s.set_config(self.cfg.clone(), self.sys.clone()),
            }
        }
        // The drop-down takes its new place.
        if moved && let Some(i) = self.wins.iter().position(|w| !w.hidden && w.app().is_some_and(|a| a.dropdown)) {
            self.hide(i);
            self.show(i, None);
        }
        self.shapes();
    }

    fn win(&mut self, id: WinId) -> Option<&mut Win> {
        self.wins.iter_mut().find(|w| w.id == id)
    }

    /// Runs until the last window is closed.
    pub fn run(&mut self) -> Result<(), String> {
        while !(self.wins.is_empty() || self.quit) {
            let busy = self.screen.before_wait()?;
            let t = now();
            let until = if busy { Some(t) } else { self.next(t) };
            let timeout = until.map(|u| {
                let s = (u - t).max(0.0);
                Timespec { tv_sec: s as i64, tv_nsec: ((s.fract()) * 1.0e9) as i64 }
            });
            // The order: the screen, the notice from other threads, the files, the requests from another
            // Termkyn, what is being pasted and the programs.
            let mut ids: Vec<PaneId> = Vec::with_capacity(self.ptys.len());
            let ready: Vec<PollFlags> = {
                let mut fds = vec![
                    PollFd::from_borrowed_fd(self.screen.fd(), PollFlags::IN),
                    PollFd::new(&self.pipe.0, PollFlags::IN),
                ];
                fds.extend(self.watch.iter().map(|w| PollFd::new(&w.fd, PollFlags::IN)));
                fds.extend(self.ipc.iter().chain(&self.settings_door).map(|d| PollFd::new(&d.l, PollFlags::IN)));
                fds.extend(self.incoming.iter().map(|i| PollFd::new(&i.fd, PollFlags::IN)));
                for (id, p) in self.ptys.iter().filter(|(_, p)| !p.over) {
                    let w = if p.pending() { PollFlags::OUT } else { PollFlags::empty() };
                    fds.push(PollFd::new(&p.fd, PollFlags::IN | w));
                    ids.push(*id);
                }
                match poll(&mut fds, timeout.as_ref()) {
                    Ok(_) | Err(rustix::io::Errno::INTR) => {}
                    Err(e) => return Err(e.to_string()),
                }
                fds.iter().map(PollFd::revents).collect()
            };
            let mut it = ready.into_iter();
            let mut on = || it.next().is_some_and(|r| !r.is_empty());
            let (screen, woke) = (on(), on());
            let files = self.watch.is_some() && on();
            let asked = [self.ipc.is_some() && on(), self.settings_door.is_some() && on()].contains(&true);
            let coming: Vec<bool> = self.incoming.iter().map(|_| on()).collect();
            let programs: Vec<PaneId> = ids.into_iter().filter(|_| on()).collect();

            self.screen.after_wait(screen)?;
            let t = now();
            for e in self.screen.events(t) {
                self.event(e, t);
            }
            if woke {
                let mut b = [0u8; 64];
                while rustix::io::read(&self.pipe.0, &mut b).is_ok_and(|n| n == b.len()) {}
            }
            if files {
                self.files_changed();
            }
            if asked {
                self.asked();
            }
            self.read_incoming(&coming, t);
            self.read_programs(&programs);
            self.look_secrets(programs);
            while let Ok(Done(id, code)) = self.done.1.try_recv() {
                self.finished(id, code);
            }
            while let Ok((pane, token)) = self.clicked.1.try_recv() {
                self.bring(pane, token);
            }
            while let Ok(f) = self.facts.1.try_recv() {
                let f = Arc::new(f);
                sysinfo::remember(&f);
                for w in &mut self.wins {
                    match &mut w.view {
                        View::Term(a) => a.set_facts(f.clone()),
                        View::Settings(s) => s.renew(),
                    }
                }
                self.known = Some(f);
            }
            while let Ok((s, stamp)) = self.shelf.1.try_recv() {
                let s = Arc::new(s);
                self.stamp = stamp;
                self.wins.iter_mut().filter_map(Win::app_mut).for_each(|a| a.set_shelf(s.clone()));
                self.shelf_known = Some(s);
            }
            while let Ok(f) = self.folders.1.try_recv() {
                self.wins.iter_mut().filter_map(Win::app_mut).for_each(|a| a.set_folder(f.clone()));
            }
            self.look_programs();
            for w in self.wins.iter_mut().filter(|w| w.conf.is_some()) {
                w.view.face_mut().settle(t);
            }
            self.obey();
            self.new_config(t);
            self.draw();
            self.obey();
            // Changing the font with a lot of history takes its time: while dragging, this leaves room for
            // the slider to keep following the pointer.
            let spent = now() - t;
            if self.wanted.is_some() && spent > 0.02 {
                self.live_at = now() + spent * 4.0;
            }
            if self.session_at.is_some_and(|s| now() >= s) {
                self.session_at = None;
                self.save_session();
            }
        }
        self.save_wanted();
        self.save_session();
        Ok(())
    }

    /// When to come back, even if nothing happens.
    fn next(&mut self, t: f64) -> Option<f64> {
        let mut at = self.screen.deadline();
        let mut sooner = |x: f64| at = Some(at.map_or(x, |a: f64| a.min(x)));
        for w in &mut self.wins {
            if w.conf.is_none() {
                continue;
            }
            if let Some(r) = w.rest_at {
                sooner(r);
            }
            let wish = if w.owed.is_empty() { w.due.ask(w.view.face(), t) } else { Some(t) };
            let Some(mut wish) = wish else { continue };
            if let Some(f) = w.fed {
                wish = wish.max(settle(f));
            }
            match self.screen.ready(w.id, t) {
                Ready::Now => sooner(if w.owed.is_empty() && !w.stuck { wish } else { wish.max(t + 0.004) }),
                Ready::At(r) => sooner(wish.max(r)),
                Ready::Later => {}
            }
        }
        for p in self.ptys.values().filter(|p| p.stale && !p.over) {
            sooner(p.looked + 0.3);
        }
        if let Some(s) = self.session_at {
            sooner(s);
        }
        if let Some(c) = &self.wanted {
            if !self.sliding() {
                sooner(t);
            } else if c.while_dragging(&self.cfg) != self.cfg {
                sooner(self.live_at);
            }
        }
        for i in &self.incoming {
            sooner(i.since + 5.0);
        }
        at
    }

    fn event(&mut self, e: Ev, t: f64) {
        match e {
            Ev::Configure(id, c) => self.configure(id, c),
            Ev::Key(id, s, kind) => {
                self.before_typing(id);
                if let Some(w) = self.win(id) {
                    w.view.face_mut().key(&s.input(kind), t);
                }
                // What is typed goes out right away, without waiting for the rest.
                self.obey();
            }
            Ev::Commit(id, text) => {
                self.before_typing(id);
                self.with(id, |w| w.view.face_mut().commit(&text, t));
            }
            Ev::Compose(id, text) => self.with(id, |w| w.view.face_mut().compose(&text)),
            Ev::Motion(id, x, y) => self.with(id, |w| w.view.face_mut().motion(x, y, t)),
            Ev::Leave(id) => self.with(id, |w| w.view.face_mut().leave(t)),
            Ev::Press(id, b, x, y) => {
                self.with(id, |w| w.view.face_mut().press(b, x, y, t));
                // Moving and resizing the window have to go out with this same click.
                self.obey();
            }
            Ev::Release(id, b, x, y) => self.with(id, |w| w.view.face_mut().release(b, x, y, t)),
            Ev::Wheel { win, dx, dy, exact } => self.with(win, |w| w.view.face_mut().wheel(dx, dy, exact, t)),
            Ev::Close(id) => self.with(id, |w| w.view.face_mut().close()),
            Ev::Paste(id, text) => {
                self.before_typing(id);
                self.with(id, |w| w.view.face_mut().paste(&text));
            }
            Ev::Pipe { win, fd, files } => {
                let _ = rustix::io::ioctl_fionbio(&fd, true);
                self.incoming.push(Incoming { win, fd, data: Vec::new(), files, since: t });
            }
            Ev::Ready => {}
            Ev::Expose(id) => self.with(id, |w| {
                if w.view.face().pixmap().is_some() {
                    w.owed = vec![w.all()];
                }
            }),
            Ev::Blur => {
                for w in &mut self.wins {
                    w.shape = None;
                }
                self.shapes();
            }
        }
    }

    fn with(&mut self, id: WinId, f: impl FnOnce(&mut Win)) {
        if let Some(w) = self.win(id) {
            f(w);
        }
    }

    fn configure(&mut self, id: WinId, c: Conf) {
        let hide_on_blur = self.cfg.dropdown.hide_on_blur;
        let Some(i) = self.wins.iter().position(|w| w.id == id) else { return };
        let w = &mut self.wins[i];
        let first = w.conf.is_none();
        let lost = w.conf.is_some_and(|o| o.state.active) && !c.state.active;
        if lost && hide_on_blur && w.app().is_some_and(|a| a.dropdown) {
            self.hide(i);
            self.hidden_at = now();
            return;
        }
        w.conf = Some(c);
        let left = w.size.chosen(w.maximized);
        (w.maximized, w.fullscreen) = (c.state.maximized, c.state.fullscreen);
        w.view.face_mut().set_window(c.state);
        let m = 2.0 * w.view.face().chrome().margin();
        w.size.configure(&c, m, now());
        let size = w.size.now;
        w.view.face_mut().resize(size.0 + m, size.1 + m, c.scale);
        if first {
            // The desktop has nothing of it yet, even if the drawing is the same as before hiding.
            w.owed = vec![w.all()];
        }
        if w.size.chosen(w.maximized) != left {
            self.remember(i);
        }
        self.shapes();
    }

    /// The next window opens with the size of this one, if somebody changed it.
    fn remember(&mut self, i: usize) {
        let w = &self.wins[i];
        if let Some(p) = w.size.chosen(w.maximized).filter(|_| w.app().is_some_and(|a| !a.dropdown)) {
            self.place = Some(p);
            self.session_at.get_or_insert(now() + 2.0);
        }
    }

    /// Tells the desktop which part is window and which part is shadow.
    fn shapes(&mut self) {
        let blur = self.cfg.look.blur && self.screen.has_blur();
        for w in &mut self.wins {
            if w.conf.is_none() {
                continue;
            }
            let c = w.view.face().chrome();
            let m = 2.0 * c.margin();
            let size = (w.size.now.0 + m, w.size.now.1 + m);
            let window = c.window(size.0, size.1);
            // The drop-down is not resized: around it, clicks belong to whatever is behind.
            let drop = w.app().is_some_and(|a| a.dropdown);
            let s = Shape {
                size,
                window,
                input: c.input_rect(size.0, size.1).map(|r| if drop { window } else { r }),
                radius: c.radius(),
                blur: blur && w.view.face().see_through(),
            };
            if w.shape != Some(s) {
                w.shape = Some(s);
                self.screen.shape(w.id, s);
            }
        }
    }

    fn read_programs(&mut self, ids: &[PaneId]) {
        let start = now();
        let mut left: Vec<PaneId> = ids.to_vec();
        for id in ids {
            if let Some(p) = self.ptys.get_mut(id) {
                p.flush();
            }
        }
        // A little from each one, so one that spews text does not drown out the others.
        while !left.is_empty() && now() - start < READ_BUDGET {
            left.retain(|id| {
                let Some(p) = self.ptys.get_mut(id) else { return false };
                // Whatever there is, and on to interpret it: the program keeps writing meanwhile. If
                // more were gathered first, each would wait for the other in turns.
                let Some(n) = p.read(&mut self.buf) else { return false };
                p.stale = true;
                let t = now();
                for w in &mut self.wins {
                    if let Some(a) = w.holding(*id) {
                        a.output(*id, &self.buf[..n]);
                        w.fed = Some((w.fed.map_or(t, |f| f.0), t));
                        break;
                    }
                }
                true
            });
        }
    }

    /// A program finished: first the last thing it said is shown.
    fn finished(&mut self, id: PaneId, code: i32) {
        let Some(mut p) = self.ptys.remove(&id) else { return };
        let Some(a) = self.wins.iter_mut().find_map(|w| w.holding(id)) else { return };
        for _ in 0..256 {
            match p.read(&mut self.buf) {
                Some(n) => a.output(id, &self.buf[..n]),
                None => break,
            }
        }
        a.ended(id, code);
    }

    /// What is running in each pane: it is checked a while after there is activity.
    fn look_programs(&mut self) {
        let t = now();
        for (id, p) in &mut self.ptys {
            if !p.stale || t - p.looked < 0.3 {
                continue;
            }
            (p.stale, p.looked) = (false, t);
            let (proc, secret) = (p.look(), p.secret());
            if let Some(a) = self.wins.iter_mut().find_map(|w| w.holding(*id)) {
                a.set_proc(*id, proc);
                a.set_secret(*id, secret);
            }
        }
    }

    fn read_incoming(&mut self, ready: &[bool], t: f64) {
        let mut done = Vec::new();
        for (i, x) in self.incoming.iter_mut().enumerate() {
            let mut over = t - x.since > 5.0;
            while ready.get(i) == Some(&true) && x.data.len() < MAX_PASTE {
                match rustix::io::read(&x.fd, &mut self.buf) {
                    Ok(0) => {
                        over = true;
                        break;
                    }
                    Ok(n) => {
                        x.data.extend_from_slice(&self.buf[..n]);
                        x.since = t;
                    }
                    Err(rustix::io::Errno::AGAIN | rustix::io::Errno::INTR) => break,
                    Err(_) => {
                        over = true;
                        break;
                    }
                }
            }
            if over || x.data.len() >= MAX_PASTE {
                done.push(i);
            }
        }
        for i in done.into_iter().rev() {
            let x = self.incoming.remove(i);
            let text = String::from_utf8_lossy(&x.data).into_owned();
            let text = if x.files { out::dropped(&text) } else { text };
            self.before_typing(x.win);
            self.with(x.win, |w| w.view.face_mut().paste(&text));
        }
    }

    /// Does what the windows asked for.
    fn obey(&mut self) {
        for _ in 0..8 {
            let mut all: Vec<(WinId, Cmd)> = Vec::new();
            for w in &mut self.wins {
                let id = w.id;
                all.extend(w.view.take().into_iter().map(|c| (id, c)));
            }
            // Programs that are waiting to know their size do not count.
            if all.is_empty() {
                return;
            }
            for (id, c) in all {
                self.command(id, c);
            }
        }
    }

    fn command(&mut self, win: WinId, c: Cmd) {
        match c {
            Cmd::Spawn { pane, cwd, argv, size } => {
                let l = shell::plan(&self.cfg, &argv, &cwd);
                let wake = self.waker();
                match Pty::spawn(pane, &l, size, self.done.0.clone(), move || wake()) {
                    Ok(p) => drop(self.ptys.insert(pane, p)),
                    Err(e) => {
                        let name = l.argv.first().cloned().unwrap_or_default();
                        if let Some(a) = self.wins.iter_mut().find_map(|w| w.holding(pane)) {
                            a.output(pane, format!("\x1b[31m{name}: {e}\x1b[0m\r\n").as_bytes());
                            a.ended(pane, 127);
                        }
                    }
                }
            }
            Cmd::Write(p, b) => {
                if let Some(p) = self.ptys.get_mut(&p) {
                    // When a password ends, the program may say nothing.
                    p.stale |= p.secret();
                    p.write(&b);
                }
            }
            Cmd::Resize(p, s) => {
                if let Some(p) = self.ptys.get(&p) {
                    p.resize(s);
                }
            }
            // When its terminal closes, the system notifies the program.
            Cmd::Kill(p) => drop(self.ptys.remove(&p)),
            Cmd::Copy { text, primary } => self.screen.copy(text, primary),
            Cmd::Ask { primary } => self.screen.ask(win, primary),
            Cmd::Open(target) => {
                let token = self.screen.token(win);
                out::open(&target, token);
            }
            Cmd::Save(text) => {
                let said = out::save_text(&text);
                self.say(win, &said, "download");
            }
            Cmd::NewWindow(cwd) => {
                let token = self.screen.token(win);
                self.open_window(Open { cwd, token, ..Open::default() });
            }
            Cmd::Settings => {
                let token = self.screen.token(win);
                self.open_settings(token);
            }
            Cmd::Config(c) => self.wanted = Some(*c),
            Cmd::DropDown => self.toggle(None),
            Cmd::Install => self.installed(win, install::install()),
            Cmd::Uninstall => self.installed(win, install::uninstall()),
            Cmd::MainTerminal => self.installed(win, install::make_main()),
            Cmd::Notify { title, body, pane } => {
                let (to, wake) = (self.clicked.0.clone(), self.waker());
                out::notify(&title, &body, move |token| {
                    let _ = to.send((pane, token));
                    wake();
                });
            }
            Cmd::Vitals => {
                let v = self.sampler.sample(Path::new("/"), &xdg::home());
                self.with(win, |w| {
                    if let Some(a) = w.app_mut() {
                        a.set_vitals(v);
                    }
                });
            }
            Cmd::Shelf => self.read_shelf(win),
            Cmd::Path(p) => self.add_dirs(&p, win),
            Cmd::List(path) => {
                let (to, wake) = (self.folders.0.clone(), self.waker());
                std::thread::spawn(move || {
                    let _ = to.send(hints::list(&path));
                    wake();
                });
            }
            Cmd::Title(t) => self.screen.title(win, &t),
            Cmd::Minimize => self.screen.minimize(win),
            Cmd::Maximize => {
                let on = self.win(win).is_some_and(|w| !w.maximized);
                self.screen.maximize(win, on);
            }
            Cmd::Fullscreen => {
                let on = self.win(win).is_some_and(|w| !w.fullscreen);
                self.screen.fullscreen(win, on);
            }
            Cmd::Close => {
                let at = self.wins.iter().position(|w| w.id == win);
                if let Some(i) = at {
                    self.remember(i);
                }
                if self.wins.len() == 1 {
                    self.save_session();
                }
                if let Some(i) = at {
                    let w = self.wins.remove(i);
                    if let Some(a) = w.app() {
                        out::write_used(&a.used);
                        for p in a.panes.keys() {
                            self.ptys.remove(p);
                        }
                    } else {
                        self.settings_door = None;
                    }
                }
                self.screen.close(win);
            }
            Cmd::Move => self.screen.start_move(win),
            Cmd::Resizing(e) => self.screen.start_resize(win, e),
            Cmd::Session => self.session_at = Some(now() + 2.0),
        }
    }

    fn say(&mut self, win: WinId, text: &str, glyph: &'static str) {
        if let Some(a) = self.win(win).and_then(Win::app_mut) {
            a.say(text, glyph);
        }
    }

    /// Something about the installation changed: how it went is reported and the buttons are
    /// updated.
    fn installed(&mut self, _win: WinId, r: Result<(), String>) {
        if let Err(e) = r {
            eprintln!("termkyn: {e}");
        }
        let info = self.info();
        for w in &mut self.wins {
            if let View::Settings(s) = &mut w.view {
                s.set_info(info.clone());
            }
        }
    }

    fn save_session(&mut self) {
        if let Some(p) = self.place.take() {
            out::write_place(p);
        }
        if let Some(a) = self.wins.iter().filter_map(Win::app).find(|a| !a.dropdown) {
            if self.cfg.tabs.restore {
                out::write_session(&a.session());
            }
            out::write_used(&a.used);
        }
    }

    fn draw(&mut self) {
        let t = now();
        for w in &mut self.wins {
            // Without waiting for the next frame: moving from one side to the other may not change the
            // drawing.
            show_pointer(self.screen.as_mut(), w);
            if w.rest_at.is_some_and(|r| r <= t) {
                w.rest_at = None;
                self.screen.rest(w.id);
            }
            if w.conf.is_none() || self.screen.ready(w.id, t) != Ready::Now {
                continue;
            }
            if w.fed.is_some_and(|f| settle(f) > t) {
                continue;
            }
            if w.owed.is_empty() && !w.due.is_now(w.view.face(), t) {
                w.fed = None;
                continue;
            }
            w.fed = None;
            let face = w.view.face_mut();
            // Straight on what the desktop reads, unless the window needed an image of its own.
            let direct = self.screen.lends() && face.pixmap().is_none();
            if direct {
                let lent = self.screen.lend(w.id, face.pixels(), face.whole());
                w.stuck = lent.is_none();
                let Some((mut pm, blank)) = lent else { continue };
                face.render_to(&mut pm, blank, t);
            } else {
                face.render(t);
            }
            w.owed.extend(face.damage());
            w.due.done();
            show_pointer(self.screen.as_mut(), w);
            if w.owed.is_empty() {
                continue;
            }
            if let Some(r) = w.view.face().caret() {
                self.screen.caret(w.id, r);
            }
            let shown = match w.view.face().pixmap() {
                _ if direct => self.screen.show(w.id, &w.owed),
                Some(pm) => self.screen.present(w.id, pm, &w.owed),
                None => false,
            };
            if shown {
                w.owed.clear();
                w.rest_at = Some(t + STILL);
                if self.screen.lends() {
                    w.view.face_mut().drop_image();
                }
            }
        }
    }

    /// The configuration changed (the settings window touched it) or the look of the desktop did.
    fn files_changed(&mut self) {
        let Some(w) = &mut self.watch else { return };
        if !w.changed() {
            return;
        }
        let sys = SystemLook::detect();
        // With something being chosen in the settings, the file is behind.
        let read = if self.wanted.is_none() { Config::read(&Config::path()).ok() } else { None };
        let cfg = read.unwrap_or_else(|| self.cfg.clone());
        if sys == self.sys && cfg == self.cfg {
            return;
        }
        self.apply(cfg, sys);
    }

    /// Another Termkyn asks to show or hide the drop-down, or for the settings.
    fn asked(&mut self) {
        let of = |d: &Option<Door>| d.as_ref().map(ipc::requests).unwrap_or_default();
        let (toggles, settings) = (of(&self.ipc), of(&self.settings_door));
        for token in toggles {
            self.toggle(token);
        }
        for token in settings {
            self.open_settings(token);
        }
    }

    /// Brings the pane of a notification to the front.
    fn bring(&mut self, pane: PaneId, token: Option<String>) {
        let Some(i) = self.wins.iter_mut().position(|w| w.holding(pane).is_some()) else { return };
        if let Some(a) = self.wins[i].app_mut() {
            a.show_pane(pane);
        }
        if self.wins[i].hidden {
            self.show(i, token);
        } else {
            let id = self.wins[i].id;
            let token = token.or_else(|| self.screen.token(id));
            self.screen.raise(id, token);
        }
    }

    /// Shows or hides the drop-down. When hidden, everything keeps running.
    fn toggle(&mut self, token: Option<String>) {
        if let Some(i) = self.wins.iter().position(|w| w.app().is_some_and(|a| a.dropdown)) {
            if !self.wins[i].hidden {
                self.hide(i);
            } else if now() - self.hidden_at > 0.3 {
                self.show(i, token);
            }
            // If it just hid by itself, it is because the same click that asks for it took its focus away.
        } else if self.ipc.is_some() {
            self.open_window(Open { dropdown: true, token, ..Open::default() });
        } else if !ipc::ask(Only::DropDown, token.as_deref())
            && let Ok(me) = std::env::current_exe()
            && let Some(me) = me.to_str()
        {
            out::launch(&[me, "--dropdown"], token.as_deref());
        }
    }

    fn hide(&mut self, i: usize) {
        let w = &mut self.wins[i];
        (w.hidden, w.conf, w.shape) = (true, None, None);
        w.owed.clear();
        w.rest_at = None;
        self.screen.close(w.id);
    }

    /// Opens it again, with whatever size the configuration says now.
    fn show(&mut self, i: usize, token: Option<String>) {
        let id = self.next_id;
        self.next_id += 1;
        let w = &mut self.wins[i];
        (w.id, w.hidden) = (id, false);
        w.pointer = Pointer::Arrow;
        let spec = Spec {
            title: "Termkyn".into(),
            kind: drop_kind(&self.cfg),
            size: w.size.now,
            min: (240.0, TABS_H + 60.0),
            maximized: false,
            token,
        };
        self.screen.open(id, &spec);
    }

    pub fn say_all(&mut self, text: &str, glyph: &'static str) {
        for a in self.wins.iter_mut().filter_map(Win::app_mut) {
            a.say(text, glyph);
        }
    }
}

fn drop_kind(cfg: &Config) -> Kindw {
    let d = &cfg.dropdown;
    Kindw::DropDown { edge: d.edge, w: d.width, h: d.height }
}

/// When what arrived can be drawn.
fn settle((first, last): (f64, f64)) -> f64 {
    (last + SETTLE).min(first + SETTLE_MAX)
}
