//! El programa: junta las ventanas, los paneles y el escritorio en un solo lazo.

use crate::install;
use crate::out;
use crate::pty::{Done, Pty};
use crate::screen::{Conf, Ev, Kindw, Ready, Screen, Shape, Spec, WinId};
use crate::shell;
use crate::util::now;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use termkyn_core::app::{App, Cmd, Pointer};
use termkyn_core::chrome::TABS_H;
use termkyn_core::config::Config;
use termkyn_core::face::Face;
use termkyn_core::fontdb;
use termkyn_core::layout::PaneId;
use termkyn_core::settings_ui::{self, Info, SettingsWin};
use termkyn_core::termfont::Wake;
use termkyn_core::text::Fonts;
use termkyn_core::theme::SystemLook;
use termkyn_core::trf;
use termkyn_core::view::Area;
use termkyn_vt::term::Decoders;

/// Cuánto se leen los programas, como mucho, antes de volver a atender lo demás.
const READ_BUDGET: f64 = 0.004;
/// Después de la última salida, cuánto se espera por si sigue (así no se ve a medias), y lo más
/// que se demora un cuadro por eso.
const SETTLE: f64 = 0.0007;
const SETTLE_MAX: f64 = 0.006;
/// Lo más que se pega de una vez.
const MAX_PASTE: usize = 64 << 20;

/// Con qué se abre una ventana.
#[derive(Clone, Debug, Default)]
pub struct Open {
    pub cwd: String,
    pub argv: Vec<String>,
    /// La primera vuelve a abrir lo de la última vez.
    pub first: bool,
    pub token: Option<String>,
    pub dropdown: bool,
}

/// Lo que se ve en una ventana.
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
    /// Lo último que dijo el escritorio, y con qué tamaño quedó (sin la sombra).
    conf: Option<Conf>,
    size: (f32, f32),
    /// El de antes de maximizar.
    free: (f32, f32),
    shape: Option<Shape>,
    pointer: Pointer,
    /// Cambios que todavía no se pudieron mostrar.
    owed: Vec<Area>,
    /// Llegó salida y conviene esperar un poquito: desde cuándo, y la última.
    fed: Option<(f64, f64)>,
    maximized: bool,
    fullscreen: bool,
    /// La desplegable, mientras no se la ve.
    hidden: bool,
}

/// Algo que se está leyendo del portapapeles.
struct Incoming {
    win: WinId,
    fd: OwnedFd,
    data: Vec<u8>,
    files: bool,
    since: f64,
}

/// Un aviso que se tocó: de qué panel era y el permiso para ponerse adelante.
type Clicked = (PaneId, Option<String>);

pub struct Host {
    screen: Box<dyn Screen>,
    pub cfg: Config,
    sys: SystemLook,
    fonts: Fonts,
    wins: Vec<Win>,
    ptys: HashMap<PaneId, Pty>,
    done: (Sender<Done>, Receiver<Done>),
    /// Avisos que se tocaron: de qué panel eran.
    clicked: (Sender<Clicked>, Receiver<Clicked>),
    pipe: (OwnedFd, Arc<OwnedFd>),
    incoming: Vec<Incoming>,
    watch: Option<out::Watch>,
    pub ipc: Option<std::os::unix::net::UnixListener>,
    next_id: WinId,
    session_at: Option<f64>,
    /// Cuándo se escondió la desplegable.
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

    /// La terminal donde está ese panel.
    fn holding(&mut self, id: PaneId) -> Option<&mut App> {
        self.app_mut().filter(|a| a.panes.contains_key(&id))
    }
}

impl Host {
    pub fn new(screen: Box<dyn Screen>, cfg: Config) -> Result<Host, String> {
        use rustix::pipe::{PipeFlags, pipe_with};
        let (rd, wr) = pipe_with(PipeFlags::CLOEXEC | PipeFlags::NONBLOCK).map_err(|e| e.to_string())?;
        shell::prepare();
        Ok(Host {
            screen,
            sys: SystemLook::detect(),
            fonts: Fonts::load(),
            cfg,
            wins: Vec::new(),
            ptys: HashMap::new(),
            done: channel(),
            clicked: channel(),
            pipe: (rd, Arc::new(wr)),
            incoming: Vec::new(),
            watch: out::Watch::new(),
            ipc: None,
            next_id: 1,
            session_at: None,
            hidden_at: f64::MIN,
            buf: vec![0; 64 << 10],
            quit: false,
        })
    }

    /// Algo que despierta al lazo desde otro hilo.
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
        let size = (w - m, h - m);
        let id = self.next_id;
        self.next_id += 1;
        let kind = if o.dropdown { drop_kind(&self.cfg) } else { Kindw::Window };
        let spec = Spec { title: "Termkyn".into(), kind, size, min: (240.0, TABS_H + 60.0), token: o.token };
        self.add(id, View::Term(Box::new(app)), &spec);
    }

    fn add(&mut self, id: WinId, view: View, spec: &Spec) {
        self.screen.open(id, spec);
        self.wins.push(Win {
            id,
            view,
            conf: None,
            size: spec.size,
            free: spec.size,
            shape: None,
            pointer: Pointer::Arrow,
            owed: Vec::new(),
            fed: None,
            maximized: false,
            fullscreen: false,
            hidden: false,
        });
    }

    /// La ventana de ajustes: una sola; si ya está, viene adelante.
    pub fn open_settings(&mut self, token: Option<String>) {
        if let Some(w) = self.wins.iter().find(|w| w.app().is_none()) {
            self.screen.raise(w.id, token);
            return;
        }
        let win = SettingsWin::new(self.cfg.clone(), self.sys.clone(), self.info(), self.fonts.clone());
        let id = self.next_id;
        self.next_id += 1;
        let title = trf!("Ajustes de {}", "Termkyn");
        let spec = Spec { title, kind: Kindw::Window, size: settings_ui::SIZE, min: settings_ui::MIN, token };
        self.add(id, View::Settings(Box::new(win)), &spec);
    }

    /// Lo que hay en el equipo, para la ventana de ajustes.
    fn info(&self) -> Info {
        Info {
            fonts: fontdb::monospaced(),
            installed: install::installed(),
            main: install::is_main(),
            blur: self.screen.has_blur(),
            dropdown: self.screen.has_edges(),
        }
    }

    /// Lo que se eligió en los ajustes: se guarda y se aplica a todo lo abierto.
    fn new_config(&mut self, cfg: Config) {
        if let Err(e) = cfg.save_to(&Config::path()) {
            eprintln!("termkyn: {e}");
        }
        self.apply(cfg, self.sys.clone());
    }

    fn apply(&mut self, cfg: Config, sys: SystemLook) {
        termkyn_core::i18n::set(cfg.general.language);
        let moved = drop_kind(&self.cfg) != drop_kind(&cfg);
        (self.sys, self.cfg) = (sys, cfg);
        for w in &mut self.wins {
            match &mut w.view {
                View::Term(a) => a.set_config(self.cfg.clone(), self.sys.clone()),
                View::Settings(s) => s.set_config(self.cfg.clone(), self.sys.clone()),
            }
        }
        // La desplegable toma su lugar nuevo.
        if moved && let Some(i) = self.wins.iter().position(|w| !w.hidden && w.app().is_some_and(|a| a.dropdown)) {
            self.hide(i);
            self.show(i, None);
        }
        self.shapes();
    }

    fn win(&mut self, id: WinId) -> Option<&mut Win> {
        self.wins.iter_mut().find(|w| w.id == id)
    }

    /// Corre hasta que se cierra la última ventana.
    pub fn run(&mut self) -> Result<(), String> {
        while !(self.wins.is_empty() || self.quit) {
            let busy = self.screen.before_wait()?;
            let t = now();
            let until = if busy { Some(t) } else { self.next(t) };
            let timeout = until.map(|u| {
                let s = (u - t).max(0.0);
                Timespec { tv_sec: s as i64, tv_nsec: ((s.fract()) * 1.0e9) as i64 }
            });
            // El orden: la pantalla, el aviso de otros hilos, los archivos, el pedido de otra
            // Termkyn, lo que se está pegando y los programas.
            let mut ids: Vec<PaneId> = Vec::with_capacity(self.ptys.len());
            let ready: Vec<PollFlags> = {
                let mut fds = vec![
                    PollFd::from_borrowed_fd(self.screen.fd(), PollFlags::IN),
                    PollFd::new(&self.pipe.0, PollFlags::IN),
                ];
                fds.extend(self.watch.iter().map(|w| PollFd::new(&w.fd, PollFlags::IN)));
                fds.extend(self.ipc.iter().map(|l| PollFd::new(l, PollFlags::IN)));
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
            let asked = self.ipc.is_some() && on();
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
            while let Ok(Done(id, code)) = self.done.1.try_recv() {
                self.finished(id, code);
            }
            while let Ok((pane, token)) = self.clicked.1.try_recv() {
                self.bring(pane, token);
            }
            self.look_programs();
            self.obey();
            self.draw();
            self.obey();
            if self.session_at.is_some_and(|s| now() >= s) {
                self.session_at = None;
                self.save_session();
            }
        }
        self.save_session();
        Ok(())
    }

    /// Cuándo hay que volver, aunque no pase nada.
    fn next(&self, t: f64) -> Option<f64> {
        let mut at = self.screen.deadline();
        let mut sooner = |x: f64| at = Some(at.map_or(x, |a: f64| a.min(x)));
        for w in &self.wins {
            if w.conf.is_none() {
                continue;
            }
            let wish = if w.owed.is_empty() { w.view.face().next(t) } else { Some(t) };
            let Some(mut wish) = wish else { continue };
            if let Some(f) = w.fed {
                wish = wish.max(settle(f));
            }
            match self.screen.ready(w.id, t) {
                Ready::Now => sooner(if w.owed.is_empty() { wish } else { wish.max(t + 0.004) }),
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
        for i in &self.incoming {
            sooner(i.since + 5.0);
        }
        at
    }

    fn event(&mut self, e: Ev, t: f64) {
        match e {
            Ev::Configure(id, c) => self.configure(id, c),
            Ev::Key(id, s, kind) => {
                if let Some(w) = self.win(id) {
                    w.view.face_mut().key(&s.input(kind), t);
                }
                // Lo que se escribe sale ya, sin esperar al resto.
                self.obey();
            }
            Ev::Commit(id, text) => self.with(id, |w| w.view.face_mut().commit(&text, t)),
            Ev::Compose(id, text) => self.with(id, |w| w.view.face_mut().compose(&text)),
            Ev::Motion(id, x, y) => self.with(id, |w| w.view.face_mut().motion(x, y, t)),
            Ev::Leave(id) => self.with(id, |w| w.view.face_mut().leave(t)),
            Ev::Press(id, b, x, y) => {
                self.with(id, |w| w.view.face_mut().press(b, x, y, t));
                // Mover y estirar la ventana tienen que salir con este mismo clic.
                self.obey();
            }
            Ev::Release(id, b, x, y) => self.with(id, |w| w.view.face_mut().release(b, x, y, t)),
            Ev::Wheel { win, dx, dy, exact } => self.with(win, |w| w.view.face_mut().wheel(dx, dy, exact, t)),
            Ev::Close(id) => self.with(id, |w| w.view.face_mut().close()),
            Ev::Paste(id, text) => self.with(id, |w| w.view.face_mut().paste(&text)),
            Ev::Pipe { win, fd, files } => {
                let _ = rustix::io::ioctl_fionbio(&fd, true);
                self.incoming.push(Incoming { win, fd, data: Vec::new(), files, since: t });
            }
            Ev::Ready => {}
            Ev::Expose(id) => self.with(id, |w| {
                if let Some(p) = w.view.face().pixmap() {
                    w.owed = vec![Area::new(0, 0, p.width() as i32, p.height() as i32)];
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
            return;
        }
        w.conf = Some(c);
        (w.maximized, w.fullscreen) = (c.state.maximized, c.state.fullscreen);
        w.view.face_mut().set_window(c.state);
        let m = 2.0 * w.view.face().chrome().margin();
        let mut size = match c.size {
            Some((a, b)) if c.whole => (a - m, b - m),
            Some(s) => s,
            // Vuelve a su tamaño de antes, sin pasarse de la pantalla.
            None => match c.bounds {
                Some(b) if first => (w.free.0.min(b.0 - 20.0), w.free.1.min(b.1 - 20.0)),
                _ => w.free,
            },
        };
        size = (size.0.max(120.0), size.1.max(80.0));
        w.size = size;
        if !c.state.maximized && !c.state.fullscreen {
            w.free = size;
        }
        w.view.face_mut().resize(size.0 + m, size.1 + m, c.scale);
        self.shapes();
    }

    /// Le dice al escritorio qué parte es ventana y qué parte sombra.
    fn shapes(&mut self) {
        let blur = self.cfg.look.blur && self.screen.has_blur();
        for w in &mut self.wins {
            if w.conf.is_none() {
                continue;
            }
            let c = w.view.face().chrome();
            let m = 2.0 * c.margin();
            let size = (w.size.0 + m, w.size.1 + m);
            let s = Shape {
                size,
                window: c.window(size.0, size.1),
                input: c.input_rect(size.0, size.1),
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
        // De a un poco cada uno, así uno que escupe texto no tapa a los demás.
        while !left.is_empty() && now() - start < READ_BUDGET {
            left.retain(|id| {
                let Some(p) = self.ptys.get_mut(id) else { return false };
                let mut n = 0;
                let mut more = true;
                while n + 4096 <= self.buf.len() {
                    match p.read(&mut self.buf[n..]) {
                        Some(k) => n += k,
                        None => {
                            more = false;
                            break;
                        }
                    }
                }
                if n > 0 {
                    p.stale = true;
                    let t = now();
                    for w in &mut self.wins {
                        if let Some(a) = w.holding(*id) {
                            a.output(*id, &self.buf[..n]);
                            w.fed = Some((w.fed.map_or(t, |f| f.0), t));
                            break;
                        }
                    }
                }
                more
            });
        }
    }

    /// Terminó un programa: primero se muestra lo último que dijo.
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

    /// Qué corre en cada panel: se mira un rato después de que haya movimiento.
    fn look_programs(&mut self) {
        let t = now();
        for (id, p) in &mut self.ptys {
            if !p.stale || t - p.looked < 0.3 {
                continue;
            }
            (p.stale, p.looked) = (false, t);
            let proc = p.look();
            if let Some(a) = self.wins.iter_mut().find_map(|w| w.holding(*id)) {
                a.set_proc(*id, proc);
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
            self.with(x.win, |w| w.view.face_mut().paste(&text));
        }
    }

    /// Hace lo que pidieron las ventanas.
    fn obey(&mut self) {
        for _ in 0..8 {
            let mut all: Vec<(WinId, Cmd)> = Vec::new();
            for w in &mut self.wins {
                let id = w.id;
                all.extend(w.view.take().into_iter().map(|c| (id, c)));
            }
            // Los programas que esperan saber su tamaño no cuentan.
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
                    p.write(&b);
                }
            }
            Cmd::Resize(p, s) => {
                if let Some(p) = self.ptys.get(&p) {
                    p.resize(s);
                }
            }
            // Al cerrarse su terminal, el sistema le avisa al programa.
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
            Cmd::Config(c) => self.new_config(*c),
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
                if self.wins.len() == 1 {
                    self.save_session();
                }
                if let Some(i) = self.wins.iter().position(|w| w.id == win) {
                    let w = self.wins.remove(i);
                    if let Some(a) = w.app() {
                        out::write_used(&a.used);
                        for p in a.panes.keys() {
                            self.ptys.remove(p);
                        }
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

    /// Cambió algo de la instalación: se cuenta cómo salió y los botones se ponen al día.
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
            if w.conf.is_none() || self.screen.ready(w.id, t) != Ready::Now {
                continue;
            }
            if w.fed.is_some_and(|f| settle(f) > t) {
                continue;
            }
            if w.owed.is_empty() && w.view.face().next(t).is_none_or(|n| n > t + 0.0005) {
                w.fed = None;
                continue;
            }
            w.fed = None;
            let face = w.view.face_mut();
            face.render(t);
            w.owed.extend(face.damage());
            let pointer = face.pointer();
            if w.pointer != pointer {
                w.pointer = pointer;
                self.screen.pointer(w.id, pointer);
            }
            if w.owed.is_empty() {
                continue;
            }
            if let Some(r) = w.view.face().caret() {
                self.screen.caret(w.id, r);
            }
            if let Some(pm) = w.view.face().pixmap()
                && self.screen.present(w.id, pm, &w.owed)
            {
                w.owed.clear();
            }
        }
    }

    /// Cambió la configuración (la tocó la ventana de ajustes) o el aspecto del escritorio.
    fn files_changed(&mut self) {
        let Some(w) = &mut self.watch else { return };
        if !w.changed() {
            return;
        }
        let sys = SystemLook::detect();
        let cfg = Config::read(&Config::path()).unwrap_or_else(|_| self.cfg.clone());
        if sys == self.sys && cfg == self.cfg {
            return;
        }
        self.apply(cfg, sys);
    }

    /// Otra Termkyn pide mostrar o esconder la desplegable.
    fn asked(&mut self) {
        let Some(l) = &self.ipc else { return };
        for token in crate::ipc::requests(l) {
            self.toggle(token);
        }
    }

    /// Trae adelante el panel de un aviso.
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

    /// Muestra o esconde la desplegable. Al esconderse sigue todo corriendo.
    fn toggle(&mut self, token: Option<String>) {
        if let Some(i) = self.wins.iter().position(|w| w.app().is_some_and(|a| a.dropdown)) {
            if !self.wins[i].hidden {
                self.hide(i);
            } else if now() - self.hidden_at > 0.3 {
                self.show(i, token);
            }
            // Si se acaba de esconder sola, es porque el mismo clic que la pide la dejó sin foco.
        } else if self.ipc.is_some() {
            self.open_window(Open { dropdown: true, token, ..Open::default() });
        } else if !crate::ipc::toggle()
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
        self.hidden_at = now();
        self.screen.close(w.id);
    }

    /// Vuelve a abrirla, con el tamaño que diga la configuración ahora.
    fn show(&mut self, i: usize, token: Option<String>) {
        let id = self.next_id;
        self.next_id += 1;
        let w = &mut self.wins[i];
        (w.id, w.hidden) = (id, false);
        w.pointer = Pointer::Arrow;
        let spec = Spec {
            title: "Termkyn".into(),
            kind: drop_kind(&self.cfg),
            size: w.size,
            min: (240.0, TABS_H + 60.0),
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

/// Cuándo se puede dibujar lo que llegó.
fn settle((first, last): (f64, f64)) -> f64 {
    (last + SETTLE).min(first + SETTLE_MAX)
}
