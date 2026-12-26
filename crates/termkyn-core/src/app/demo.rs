//! The real window, scaled down: the drawings in the settings come from here, so they show what
//! each option does and nothing else.

use super::*;
use crate::config::{Finish, WorkAt};
use crate::i18n::tr;
use crate::sketch::turns;
use crate::sysinfo;

/// In what situation it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shot {
    /// The whole window, over the desktop. And the same one, for its shadow.
    Window,
    Shadow,
    /// Up close, a corner: the border, the shadow and the spacing.
    Corner,
    /// Just text, with the colors.
    Colors,
    /// Colors that can barely be read.
    Faint,
    Letters,
    Lines,
    Ligatures,
    Bold,
    /// Where typing happens.
    Cursor,
    Thickness,
    Blink,
    AccentCursor,
    Scrollbar,
    /// A selected word.
    Selected,
    Gliding,
    PasteAsk,
    Bell,
    Marks,
    Toolbar,
    Root,
    Split,
    CloseAsk,
    /// The welcome, the start of each line and the progress of an update.
    Hello,
    Prompt,
    Work,
    /// The same progress, already finished and with nothing moving: that is how the big one ends.
    Done,
    /// A command and a password being typed, side by side.
    Typing,
    /// A half-typed command, with its suggestion: from the history, or a file.
    Ghost,
    GhostFaint,
    GhostFile,
    /// A command that takes color as it is typed, and one with a typo.
    Ink,
    Fix,
    /// A masked password, up close; with more shapes, for the colors; and with its padlock.
    Mask,
    MaskColor,
    Lock,
}

/// How long [`Shot::Work`] takes to get to the end and celebrate it.
pub const WORK: f64 = 7.0;
/// How long [`Shot::Typing`] lasts.
pub const TYPING: f64 = 5.2;
/// The letters of the sample password.
const LETTERS: usize = 8;

/// At the first instant the welcome is not visible yet.
const FIRST: f32 = 0.03;

/// How much of the word [`Shot::Selected`] has already selected at `t` seconds. It starts over.
pub fn selecting(t: f32) -> f32 {
    ((t % 2.4 - 0.3) / 0.6).clamp(0.0, 1.0)
}

/// What has been typed of `text` at `t` seconds, letter by letter. It starts over.
fn typed(text: &str, t: Option<f32>) -> String {
    let n = text.chars().count() as f32;
    let shown = t.map_or(n, |t| (t % (n * 0.16 + 1.6)) / 0.16);
    text.chars().take(shown as usize).collect()
}

/// How long ago the question of a preview came up: a moment later than the rest, and it starts
/// over. `None`: not yet.
fn asked(play: Option<f32>) -> Option<f64> {
    let age = play.map_or(9.0, |t| t % 2.6 - 0.5);
    (age >= 0.0).then_some(age.into())
}

struct Demo {
    a: App,
    now: f64,
}

/// A command with its result, as the shell shows it.
fn ran(cmd: &str, out: &str, exit: i32) -> String {
    let body: String = out.lines().map(|l| format!("{l}\r\n")).collect();
    format!("{}{cmd}\r\n\x1b]133;C\x07{body}\x1b]133;D;{exit}\x07", prompt())
}

fn prompt() -> &'static str {
    "\x1b]133;A\x07\x1b[32m➜\x1b[0m \x1b]133;B\x07"
}

impl Demo {
    /// A window of `w` × `h`, at scale `k`. `max`: no shadow.
    fn new(cfg: &Config, sys: &SystemLook, fonts: &Fonts, (w, h): (f32, f32), k: f32, max: bool) -> Demo {
        let mut cfg = cfg.clone();
        // What is not being shown does not distract.
        cfg.tabs.confirm = true;
        cfg.welcome.style = crate::config::Greeting::None;
        let mut a = App::new(cfg, sys.clone(), fonts.clone(), None);
        a.chrome.maximized = max;
        a.open_tab("/".into(), Vec::new());
        let m = 2.0 * a.chrome.margin();
        a.resize(w + m, h + m, k);
        let mut d = Demo { a, now: 100.0 };
        d.draw();
        d
    }

    fn draw(&mut self) {
        self.a.render(self.now);
        self.now += 1.0;
        self.a.cmds.clear();
    }

    fn say(&mut self, text: &str) {
        if let Some(id) = self.a.tab().map(|t| t.focus) {
            self.a.output(id, text.as_bytes());
        }
    }

    /// The open question came up `age` seconds ago.
    fn asked_ago(&mut self, age: f64) {
        if let Some(Modal::Ask(q)) = &mut self.a.modal {
            q.t0 = self.now - age;
        }
    }

    /// Where a cell of the focused pane is, in the window.
    fn cell(&self, x: f32, y: f32) -> (f32, f32) {
        let Some(p) = self.a.current() else { return (0.0, 0.0) };
        let (cw, ch, s) = (self.a.metrics().w as f32, self.a.metrics().h as f32, self.a.scale);
        ((p.text.x0 as f32 + (x + 0.5) * cw) / s, (p.text.y0 as f32 + (y + 0.5) * ch) / s)
    }
}

impl Demo {
    /// With the welcome from `cfg`, `play` seconds after appearing.
    fn hello(&mut self, cfg: &Config, play: Option<f32>) {
        let (_, v) = sysinfo::sample();
        let Some(id) = self.a.tab().map(|t| t.focus) else { return };
        self.a.cfg.welcome = cfg.welcome.clone();
        // Still, with everything in place.
        self.a.cfg.general.animations = play.is_some();
        self.a.hour = Some(10);
        self.a.set_facts(sysinfo::known());
        self.a.set_vitals(v);
        self.a.greet(id);
        self.a.render(self.now);
        self.a.cmds.clear();
        self.hello_at(self.now, play.unwrap_or(9.0));
        self.say(prompt());
    }

    /// The welcome that appeared at `t0`, `t` seconds later.
    fn hello_at(&mut self, t0: f64, t: f32) {
        let (_, v) = sysinfo::sample();
        if let Some(Hello::Shown(s)) = self.a.current_mut().map(|p| &mut p.hello) {
            s.seen.cpu = v.cpu.map(|c| c * (1.0 - (-t * 5.0).exp()));
            s.stale = true;
            self.now = t0 + f64::from(t.max(FIRST));
        }
    }

    /// A couple of commands with the chosen prompt.
    fn prompt(&mut self, cfg: &Config, w: f32) {
        let f = sysinfo::known();
        let small = w < 300.0;
        let logo = crate::welcome::brand(&f.ids).map(|b| b.0);
        let dir = if small { "~/web".to_string() } else { format!("~/{}", tr("project")) };
        let user = if small || f.user.is_empty() { "ana" } else { &f.user };
        let branch = if w < 120.0 { "" } else { "main" };
        let now = crate::prompt::Now { user, dir: &dir, branch, env: "", clock: "10:24", root: false, failed: false };
        // With no style, the one almost everybody has.
        let paper = crate::theme::background(cfg, &self.a.sys);
        let line = crate::prompt::render(&cfg.prompt, logo, paper, &now).unwrap_or_else(|| format!("{user}:{dir}$ "));
        self.say(&format!("{}ls\r\n\x1b[34msrc  docs\x1b[0m  {}\r\n", line.trim_start(), tr("README")));
        self.say(&line);
    }
}

impl Demo {
    /// A half-typed command, with what it takes for the rest to be suggested.
    fn ghost(&mut self, typed: &str) {
        let (Some(id), notes) = (self.a.tab().map(|t| t.focus), tr("notes")) else { return };
        let history = vec!["git push origin main".into()];
        self.a.set_shelf(Arc::new(Shelf { history, programs: vec!["git".into(), "ls".into(), "wc".into()].into() }));
        self.a.set_folder(Folder { path: "/".into(), names: vec![(format!("{notes}.txt"), false)] });
        self.a.set_proc(id, Proc { name: "bash".into(), cwd: "/".into(), ..Proc::default() });
        self.say(&format!("\r\x1b[K{}{typed}", prompt()));
        self.a.suggest_still();
    }

    /// A password with `n` letters already typed, the last one `age` seconds ago.
    fn secret(&mut self, id: PaneId, n: usize, age: f64, each: f64) {
        self.a.set_secret(id, true);
        let now = self.now;
        if let Some(p) = self.a.panes.get_mut(&id) {
            p.secret.show(n, now, age, each);
        }
    }

    /// Both things at once, at `t` seconds.
    fn typing(&mut self, t: f32) {
        const TYPED: &str = "git pu";
        // It types it, accepts it, and starts over so that it stays in view.
        let step = |from: f32| ((t - from) / 0.13).clamp(0.0, TYPED.len() as f32) as usize;
        let full = "git push origin main";
        let typed = match t {
            _ if t < 2.4 => &TYPED[..step(0.4)],
            _ if t < 3.5 => full,
            _ => &TYPED[..step(3.6)],
        };
        self.ghost(typed);
        let Some(id) = self.a.tab().and_then(|t| t.root.leaves().into_iter().find(|p| *p != t.focus)) else { return };
        let since = f64::from(t) - 0.8;
        let n = ((since / 0.24).ceil().max(0.0) as usize).min(LETTERS);
        self.secret(id, n, since - n.saturating_sub(1) as f64 * 0.24, 0.24);
    }
}

/// Where to look at the top corner from.
fn corner(a: &App) -> (f32, f32) {
    let m = a.chrome.margin();
    ((m - 14.0).max(0.0), (m - 12.0).max(0.0))
}

/// The drawing, and which part to look at (in window points): without that, all of it.
pub struct Shown {
    pub pix: Pixmap,
    /// The size of the window with its shadow, and where the part being looked at starts.
    pub size: (f32, f32),
    pub from: (f32, f32),
    /// To place something on top: where the important part ended up.
    pub spot: (f32, f32),
}

/// A running preview: the same terminal, frame by frame. Building it again for each one cost
/// more than all the rest of the window.
pub struct Reel {
    key: ReelKey,
    d: Demo,
    /// When it started, on the preview's clock, and where it is now.
    t0: f64,
    t: f32,
    from: (f32, f32),
    spot: (f32, f32),
    k: f32,
    fine: usize,
}

/// Which preview, at what size, and with which version of the configuration.
type ReelKey = (Shot, [u32; 3], u64);

/// Like [`shot`], for the ones that move by themselves. `rev` changes with the configuration.
#[allow(clippy::too_many_arguments)]
pub fn reel(
    kept: &mut Option<Reel>,
    s: Shot,
    (cfg, rev): (&Config, u64),
    sys: &SystemLook,
    fonts: &Fonts,
    (w, h): (f32, f32),
    scale: f32,
    t: f32,
) -> Option<(Shown, f32)> {
    let key = (s, [w.to_bits(), h.to_bits(), scale.to_bits()], rev);
    // If it starts over, it is built again.
    let old = kept.take().filter(|r| r.key == key && r.t <= t);
    let mut r = match old {
        Some(mut r) => {
            (r.d.now, r.t) = (r.t0 + f64::from(t), t);
            match s {
                Shot::Hello => r.d.hello_at(r.t0, t),
                Shot::Typing => r.d.typing(t),
                _ => r.d.a.show_job(r.d.now, t),
            }
            r.d.draw();
            r
        }
        None => {
            let (d, from, spot, k, fine) = build(s, cfg, sys, fonts, (w, h), scale, Some(t))?;
            // (`draw` leaves the clock one second further ahead.)
            let ran = if s == Shot::Hello { t.max(FIRST) } else { t };
            Reel { key, t0: d.now - 1.0 - f64::from(ran), t, d, from, spot, k, fine }
        }
    };
    let a = &mut r.d.a;
    a.damage();
    let pix = if r.fine > 1 { shrink(a.pm.as_ref()?, r.fine)? } else { a.pm.clone()? };
    let shown = Shown { pix, size: a.size, from: r.from, spot: r.spot };
    let k = r.k;
    *kept = Some(r);
    Some((shown, k))
}

/// Draws `s` so that it fits in `w` × `h` points. `play`: seconds since the pointer was placed
/// over it.
pub fn shot(
    s: Shot,
    cfg: &Config,
    sys: &SystemLook,
    fonts: &Fonts,
    (w, h): (f32, f32),
    scale: f32,
    play: Option<f32>,
) -> Option<(Shown, f32)> {
    let (d, from, spot, k, fine) = build(s, cfg, sys, fonts, (w, h), scale, play)?;
    let size = d.a.size;
    let pix = if fine > 1 { shrink(&d.a.pm?, fine)? } else { d.a.pm? };
    Some((Shown { pix, size, from, spot }, k))
}

/// Builds the terminal of a preview and draws it. Also returns where to look at it from, where
/// the important part ended up, how much it is shrunk, and how many times larger it was drawn.
fn build(
    s: Shot,
    cfg: &Config,
    sys: &SystemLook,
    fonts: &Fonts,
    (w, h): (f32, f32),
    scale: f32,
    play: Option<f32>,
) -> Option<(Demo, (f32, f32), (f32, f32), f32, usize)> {
    let mut cfg = cfg.clone();
    let t = play.unwrap_or(0.0);
    if !matches!(s, Shot::Letters | Shot::Lines) {
        cfg.text.size = 12.0;
    }
    let window = matches!(s, Shot::Window | Shot::Shadow | Shot::Corner | Shot::Bell | Shot::Root);
    if !window {
        // With a wide margin the text no longer fit, and it was cut or went on below.
        cfg.look.padding = Config::default().look.padding;
    }
    // How much it is shrunk: up close, 15 letters fit.
    let k = match s {
        Shot::Window | Shot::Shadow => w / 300.0,
        Shot::Corner | Shot::Bell => w / 130.0,
        Shot::Root => w / 210.0,
        Shot::PasteAsk | Shot::CloseAsk => w / 420.0,
        Shot::Toolbar => w / 190.0,
        Shot::Marks | Shot::Split => w / 260.0,
        Shot::Ghost | Shot::GhostFaint | Shot::GhostFile => w / 125.0,
        // The whole command in one row, with room for the cursor.
        Shot::Ink => w / 155.0,
        Shot::Fix => w / 140.0,
        Shot::Mask => w / 72.0,
        Shot::MaskColor => w / 96.0,
        Shot::Lock => w / 84.0,
        // Close enough to tell one shape from another.
        Shot::Cursor | Shot::Thickness => w / 58.0,
        // When large they show at their usual size.
        // The largest one takes 68 columns and 21 rows.
        Shot::Hello => (w / 640.0).min(h / 480.0).min(1.0),
        // When small what matters is the shape of the tips: less text and closer.
        Shot::Prompt if w < 120.0 => w / 245.0,
        Shot::Prompt if w < 300.0 => w / 325.0,
        Shot::Work | Shot::Done if w < 300.0 => w / 440.0,
        Shot::Prompt => 1.2,
        Shot::Work | Shot::Done | Shot::Typing => 1.0,
        _ => w / 165.0,
    };
    let (vw, vh) = (w / k, h / k);
    let top = chrome::TABS_H;
    let size = match s {
        Shot::Window | Shot::Shadow => (vw - 36.0, vh - 30.0),
        Shot::Corner | Shot::Bell | Shot::Root => (vw * 2.0, vh * 2.0),
        // A bit extra: shrinking it loses the remainder of the division.
        Shot::Hello | Shot::Prompt | Shot::Work | Shot::Done | Shot::Typing => (vw + 3.0 / k, vh + top + 3.0 / k),
        // And here, so that rounding never leaves it a pixel short: the background showed through
        // along the edge.
        _ => (vw + 0.01 / (scale * k), vh + top + 1.0 / (scale * k)),
    };
    // With letters two or three pixels tall the cells do not keep their proportions: those are made
    // larger and then shrunk.
    let fine = if matches!(s, Shot::Hello | Shot::Prompt | Shot::Work | Shot::Done) && k < 0.7 { 3 } else { 1 };
    let mut d = Demo::new(&cfg, sys, fonts, size, scale * k * fine as f32, !window);
    let a = &mut d.a;
    let mut from = if window { (0.0, 0.0) } else { (0.0, top) };
    let mut spot = (vw * 0.5, vh * 0.5);
    let hello = tr("hello");
    match s {
        Shot::Window | Shot::Shadow => {
            let (a, b) = (tr("project"), tr("README"));
            d.say(&format!("\x1b[32m➜\x1b[0m \x1b[34m{a}\x1b[0m ls\r\n\x1b[34msrc\x1b[0m  \x1b[34mdocs\x1b[0m  {b}\r\n\x1b[32m➜\x1b[0m "));
        }
        Shot::Corner => {
            d.say(&format!("\x1b[32m➜\x1b[0m {hello}"));
            from = corner(&d.a);
        }
        Shot::Colors => {
            let (a, b, c, e) = (tr("photos"), tr("good"), tr("hmm"), tr("bad"));
            d.say(&format!(
                "\x1b[32m➜ \x1b[0mls \x1b[2m-a\x1b[0m\r\n\x1b[34msrc \x1b[35m{a} \x1b[36mtmp\x1b[0m\r\n\x1b[32m{b} \x1b[33m{c} \x1b[31m{e}\x1b[0m"
            ));
        }
        Shot::Faint => {
            let c = if theme::is_dark(&d.a.cfg, sys) { [235, 236, 237] } else { [255, 254, 253] };
            let (x, y, z) = (tr("a text"), tr("you can"), tr("barely see"));
            d.say(&format!(
                "\x1b[38;5;{}m{x}\r\n\x1b[38;5;{}m{y}\r\n\x1b[38;5;{}m{z}\x1b[0m\x1b[?25l",
                c[0], c[1], c[2]
            ));
        }
        Shot::Letters => d.say(&format!("\x1b[?25lAa Bb 123\r\n{hello}")),
        Shot::Lines => d.say(&format!("\x1b[?25l{}\r\n{}\r\n{}", tr("one line"), tr("one more"), tr("another"))),
        Shot::Ligatures => d.say("\x1b[?25la -> b => c\r\nx != y <= z"),
        Shot::Bold => {
            // Like an update: the new version comes in bold, and the old one does not.
            let (r, b) = (tr("red"), tr("blue"));
            d.say(&format!(
                "\x1b[?25l\x1b[32mtux\x1b[0m \x1b[1m7.3.11\x1b[0m\r\n  ← 7.3.9\r\n\x1b[1;31m{r} \x1b[1;34m{b}\x1b[0m"
            ));
        }
        Shot::Cursor | Shot::Thickness => d.say("Aa"),
        Shot::Blink | Shot::AccentCursor => {
            d.say(&format!("\x1b[32m➜\x1b[0m {hello}"));
            if s == Shot::Blink {
                d.draw();
                if let Some(p) = d.a.current_mut() {
                    p.typed_at = d.now;
                }
                d.a.render(d.now + f64::from(t));
            }
        }
        Shot::Scrollbar => {
            for i in 0..40 {
                d.say(&format!("{} {i}\r\n", tr("line")));
            }
            d.draw();
            let (now, ch) = (d.now + 0.5, d.a.metrics().h);
            if let Some(p) = d.a.current_mut() {
                // It moves for a while and stops: that is when it can go away.
                let turn = (t % 3.6 / 1.4).min(1.0) * std::f32::consts::TAU;
                p.scroll(ch as f32 * (14.0 + 9.0 * turn.sin()), ch, false, now);
            }
            d.now = now + f64::from((t % 3.6 - 1.4).max(0.0));
        }
        Shot::Selected => {
            let (a, b) = (tr("copy"), tr("this"));
            d.say(&format!("\x1b[32m➜\x1b[0m {a} {b}"));
            let (from, n) = (3 + a.chars().count(), b.chars().count());
            let n = (n as f32 * play.map_or(1.0, selecting)).round() as usize;
            if let Some(p) = d.a.current_mut().filter(|_| n > 0) {
                let l = p.term.grid.top();
                p.selection = Some(Selection::range(&p.term, (l, from), (l, from + n)));
            }
            spot = d.cell(11.0, 1.2);
            spot.1 -= top;
        }
        Shot::Gliding => {
            for i in 1..30 {
                d.say(&format!("{} {i}\r\n", tr("line")));
            }
            d.draw();
            let (now, ch, smooth) = (d.now, d.a.metrics().h as f32, d.a.cfg.r#use.smooth_scroll);
            if let Some(p) = d.a.current_mut() {
                // With the option, it passes through half a row; without it, it jumps one at a time.
                let pos =
                    ch * (6.0 + 5.0 * (f64::from(t) * 1.3).sin() as f32) + if play.is_none() { ch * 0.45 } else { 0.0 };
                let pos = if smooth { pos } else { (pos / ch).round() * ch };
                p.scroll(pos, ch as usize, false, now);
            }
        }
        Shot::PasteAsk => {
            d.a.cfg.r#use.paste_warning = true;
            d.say(prompt());
            if let Some(age) = asked(play) {
                d.a.paste(&format!("cd {}\nmake\nmake install\n", tr("project")));
                d.asked_ago(age);
            }
        }
        Shot::CloseAsk => {
            d.say(&format!("{}make\r\n\x1b]133;C\x07", prompt()));
            if let Some(age) = asked(play) {
                d.a.close_window();
                d.asked_ago(age);
            }
        }
        Shot::Bell => {
            a.open_tab("/".into(), Vec::new());
            d.draw();
            d.say(&format!("\x1b[32m➜\x1b[0m {hello}"));
            from = corner(&d.a);
            match d.a.cfg.r#use.bell {
                Bell::None => {}
                Bell::Mark => d.a.panes.values_mut().for_each(|p| p.alert = turns(t, 1.0) > 0.5),
                Bell::Flash => {
                    let t = d.now - play.map_or(0.06, |t| f64::from(t % 1.2));
                    d.a.panes.values_mut().for_each(|p| p.flash = t);
                }
            }
        }
        Shot::Marks => {
            // One goes well and the next one does not.
            let t = play.map_or(9.0, |t| t % 4.2);
            let mut next = String::new();
            for (at, cmd, out, exit) in [(0.6, "make", tr("done"), 0), (1.8, "make test", tr("failed"), 1)] {
                if t < at {
                    next = cmd.chars().take(((t - at + 0.6) / 0.05).max(0.0) as usize).collect();
                    break;
                }
                d.say(&ran(cmd, out, exit));
            }
            d.say(&format!("{}{next}", prompt()));
        }
        Shot::Toolbar => {
            d.say(&ran("ls", "src  docs", 0));
            d.say(prompt());
            d.draw();
            // The pointer leaves the command and comes back.
            let (x, y) = d.cell(5.0, 3.6 * (1.0 - turns(t, 1.2)));
            let now = d.now;
            d.a.motion(x, y, now);
            spot = (x, y - top);
        }
        Shot::Root => {
            // Administrator, another machine, and neither.
            let turn = (t / 1.1) as u32 % 3;
            let (root, remote) = (turn == 0, (turn == 1).then(|| "web-1".to_string()));
            if let Some(id) = d.a.tab().map(|t| t.focus) {
                d.a.set_proc(id, Proc { name: "bash".into(), root, remote, cwd: "/etc".into(), ..Proc::default() });
            }
            d.say(if root { "\x1b[31m#\x1b[0m ls" } else { "\x1b[32m$\x1b[0m ls" });
            from = corner(&d.a);
        }
        Shot::Split => {
            d.say(&format!("\x1b[32m➜\x1b[0m {hello}\r\n\x1b[34msrc  docs\x1b[0m"));
            d.a.split(true);
            d.draw();
            d.say(&format!("\x1b[32m➜\x1b[0m {}\r\n\x1b[34m{}\x1b[0m", tr("bye"), tr("photos")));
            // From one to the other.
            if (t / 1.2) as u32 % 2 == 1 {
                let first = d.a.tab().map(|t| t.root.leaves()[0]);
                first.into_iter().for_each(|id| d.a.focus_pane(id));
            }
        }
        Shot::Hello => d.hello(&cfg, play),
        Shot::Prompt => d.prompt(&cfg, w),
        Shot::Work | Shot::Done => {
            let list = ["mesa-dri-drivers", "kernel-core", "qt6-qtbase", "plasma-desktop", "firefox"];
            d.say(&format!("{}sudo dnf upgrade\r\n\x1b]133;C\x07", prompt()));
            if cfg.work.at == WorkAt::Text {
                for (i, n) in list[1..3].iter().enumerate() {
                    let cols = d.a.current().map_or(80, |p| p.term.cols());
                    d.say(&format!("{}\r\n", live::show_row(i + 1, n, 1.0, cols)));
                }
                d.say("\r\n");
            } else {
                for (i, n) in list.iter().enumerate() {
                    d.say(&format!("[{:2}/12] {n:<16} 100%\r\n", i + 1));
                }
            }
            // The one the option asks for, even if it is off.
            d.a.cfg.work = crate::config::Work { card: true, ..cfg.work };
            let now = d.now;
            if s == Shot::Done && cfg.work.finish == Finish::Confetti {
                d.a.cfg.work.finish = Finish::None;
            }
            d.a.show_job(now, if s == Shot::Done { WORK as f32 } else { play.unwrap_or(2.9) });
        }
        Shot::Typing => {
            // Here the update is only the excuse: without its card.
            d.a.cfg.work.card = false;
            // Two samples side by side, not a pane in use and another at rest.
            d.a.cfg.tabs.dim = false;
            d.a.split(true);
            d.draw();
            d.a.dividers.clear();
            let ask = tr("Password");
            d.say(&format!("{}sudo dnf upgrade\r\n\x1b]133;C\x07{ask}: \x1b[?25l", prompt()));
            let first = d.a.tab().map(|t| t.root.leaves()[0]);
            first.into_iter().for_each(|id| d.a.focus_pane(id));
            d.say(prompt());
            d.typing(play.unwrap_or(TYPING as f32));
        }
        Shot::Ghost => d.ghost(&typed("git p", play)),
        // Almost all suggestion, which is what changes.
        Shot::GhostFaint => d.ghost("g"),
        Shot::Ink => {
            d.say("\x1b]133;W;n=cd echo\x07");
            d.ghost(&typed("ls -a | wc", play));
        }
        Shot::Fix => {
            // It is typed wrong, it fails, and the good one appears.
            let t = play.map_or(9.0, |t| t % 4.4);
            let wrong = "gti push";
            d.ghost("");
            if t < 1.7 {
                d.ghost(&wrong[..((t / 0.14) as usize).min(wrong.len())]);
            } else {
                d.say(&format!("\r\x1b[K{}", ran(wrong, "", 127)));
                d.ghost("");
            }
        }
        Shot::GhostFile => {
            let name: String = tr("notes").chars().take(2).collect();
            d.ghost(&typed(&format!("cat {name}"), play));
        }
        Shot::Mask | Shot::MaskColor | Shot::Lock => {
            d.a.cfg.typing.lock &= s == Shot::Lock;
            if let Some(id) = d.a.tab().map(|t| t.focus) {
                let all = if s == Shot::MaskColor { 6 } else { 4 } - usize::from(s == Shot::Lock);
                // With the pointer over it, it is typed again, over and over.
                let t = f64::from(t) % (0.3 * all as f64 + 1.4);
                let n = if play.is_some() { ((t / 0.3) as usize + 1).min(all) } else { all };
                let age = if play.is_some() { t - 0.3 * (n - 1) as f64 } else { 9.0 };
                d.secret(id, n, age, 0.3);
            }
        }
    }
    let secret = matches!(s, Shot::Mask | Shot::MaskColor | Shot::Lock | Shot::Typing);
    // Drawing again puts the clock forward, and in these the moment matters.
    let once = secret
        || matches!(s, Shot::Scrollbar | Shot::Hello | Shot::Work | Shot::Done | Shot::PasteAsk | Shot::CloseAsk);
    if s != Shot::Blink {
        d.draw();
        if !matches!(d.a.cfg.r#use.bell, Bell::Flash) && !once {
            d.draw();
        }
    }
    Some((d, from, spot, k, fine))
}

/// Shrinks it `n` times: each dot is the average of the ones it replaces.
fn shrink(pm: &Pixmap, n: usize) -> Option<Pixmap> {
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    let mut out = Pixmap::new((w / n) as u32, (h / n) as u32)?;
    let (from, cols) = (pm.data(), w / n);
    for (i, px) in out.data_mut().chunks_exact_mut(4).enumerate() {
        let (x, y) = (i % cols * n, i / cols * n);
        let mut sum = [0u32; 4];
        for row in y..y + n {
            for p in from[(row * w + x) * 4..][..n * 4].chunks_exact(4) {
                sum.iter_mut().zip(p).for_each(|(s, v)| *s += u32::from(*v));
            }
        }
        px.iter_mut().zip(sum).for_each(|(p, s)| *p = (s / (n * n) as u32) as u8);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Greeting;

    /// The terminal covers its whole place at any size and scale: it does not leave an edge with the
    /// background showing through.
    #[test]
    fn reaches_every_edge() {
        let (sys, fonts, cfg) = (SystemLook { dark: true, accent: None }, Fonts::load(), Config::factory());
        for (i, scale) in [1.0, 1.25, 1.5, 1.75, 2.0].into_iter().enumerate() {
            for w in (100..150).step_by(7).map(|w| (w + i) as f32) {
                let h = (w * 0.59).round();
                for s in [Shot::Cursor, Shot::Split, Shot::Bold] {
                    let (d, k) = shot(s, &cfg, &sys, &fonts, (w, h), scale, None).unwrap();
                    let up = (d.from.1 * scale * k).round();
                    let has = (d.pix.width() as f32, d.pix.height() as f32 - up);
                    let needs = ((w * scale).round(), (h * scale).round());
                    assert!(has.0 >= needs.0 && has.1 >= needs.1, "{s:?} {w}×{h} at {scale}: {has:?} of {needs:?}");
                }
            }
        }
    }

    /// The one reused from one frame to the next looks the same as one built again for each.
    #[test]
    fn running_equals_from_scratch() {
        let (sys, fonts) = (SystemLook { dark: true, accent: None }, Fonts::load());
        let mut cfg = Config::factory();
        let cases = [Greeting::Cards, Greeting::Classic, Greeting::Dials, Greeting::Banner, Greeting::Ribbon]
            .into_iter()
            .map(|g| (Shot::Hello, g))
            .chain([(Shot::Work, Greeting::Cards), (Shot::Work, Greeting::None), (Shot::Typing, Greeting::None)]);
        for (s, g) in cases {
            cfg.welcome.style = g;
            cfg.work.at = if g == Greeting::None { WorkAt::Right } else { WorkAt::Text };
            let mut kept = None;
            for t in [0.0, 0.05, 0.3, 0.9, 1.5, 4.0, 5.2, 6.5] {
                let size = (672.0, 356.0);
                let (a, _) = reel(&mut kept, s, (&cfg, 1), &sys, &fonts, size, 1.0, t).unwrap();
                let (b, _) = shot(s, &cfg, &sys, &fonts, size, 1.0, Some(t)).unwrap();
                assert_eq!((a.pix.width(), a.pix.height(), a.from), (b.pix.width(), b.pix.height(), b.from));
                let n = a.pix.data().chunks_exact(4).zip(b.pix.data().chunks_exact(4));
                let bad = n.filter(|(x, y)| x.iter().zip(*y).any(|(p, q)| p.abs_diff(*q) > 16)).count();
                assert!(bad < 60, "{s:?} {g:?} at {t} s: {bad} different pixels");
            }
            // With another configuration, or if it starts over, it is built again.
            let t0 = kept.as_ref().unwrap().t;
            reel(&mut kept, s, (&cfg, 2), &sys, &fonts, (672.0, 356.0), 1.0, 0.1).unwrap();
            assert!(kept.unwrap().t < t0);
        }
    }
}
