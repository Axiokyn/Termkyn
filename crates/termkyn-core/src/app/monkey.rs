//! A monkey: thousands of random actions, with rules that always hold. That nothing blows up,
//! that painting piece by piece equals painting everything, and that every changed pixel is
//! reported.
//!
//! `TERMKYN_MONKEY=from..to` tries other seeds; `TERMKYN_STEPS` makes each one longer.

use super::tests::look;
use super::*;
use crate::actions::Action;
use crate::config::{BgStyle, Finish, Greeting, SideBar, ThemeMode, WindowButtons, WorkAt};
use crate::face::{Face, WindowState};
use crate::sheets::{Sheets, fake::Paper};
use std::panic::{AssertUnwindSafe, catch_unwind};
use termkyn_vt::keys::{Button, Input as KeyIn, Key, Kind, Mods};

pub(crate) struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Dice {
        Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    pub fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) as usize % n.max(1)
    }

    pub fn unit(&mut self) -> f32 {
        self.below(10_001) as f32 / 10_000.0
    }

    pub fn of<T: Copy>(&mut self, l: &[T]) -> T {
        l[self.below(l.len())]
    }

    pub fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
}

/// What the desktop has on screen: only what it was told about gets refreshed.
#[derive(Default)]
pub(crate) struct Screen {
    size: (u32, u32),
    data: Vec<u8>,
}

impl Screen {
    pub fn show(&mut self, f: &mut dyn Face) {
        let damage = f.damage();
        let Some(pm) = f.pixmap() else { return };
        let (w, h) = (pm.width(), pm.height());
        if self.size != (w, h) {
            (self.size, self.data) = ((w, h), pm.data().to_vec());
            return;
        }
        for a in damage {
            for y in a.y0.max(0)..a.y1.min(h as i32) {
                let at = |x: i32| (y as usize * w as usize + x as usize) * 4;
                let (i, j) = (at(a.x0.max(0)), at(a.x1.min(w as i32).max(a.x0.max(0))));
                self.data[i..j].copy_from_slice(&pm.data()[i..j]);
            }
        }
        if let Some(d) = differ(&self.data, pm.data(), w as usize) {
            keep(pm, &self.data);
            panic!("did not say that {d} changed");
        }
    }
}

/// Saves both images so they can be looked at.
pub(crate) fn keep(want: &Pixmap, got: &[u8]) {
    let Ok(dir) = std::env::var("TERMKYN_SHOTS") else { return };
    let seed = std::thread::current().name().unwrap_or_default().to_string();
    crate::gfx::save_png(want, &format!("{dir}/monkey-{seed}-whole.png"));
    let mut pm = want.clone();
    pm.data_mut().copy_from_slice(got);
    crate::gfx::save_png(&pm, &format!("{dir}/monkey-{seed}-pieces.png"));
}

/// How many pixels change and within which box.
pub(crate) fn differ(a: &[u8], b: &[u8], w: usize) -> Option<String> {
    if a == b {
        return None;
    }
    let (mut n, mut r) = (0, (usize::MAX, usize::MAX, 0, 0));
    for (i, (p, q)) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0).enumerate() {
        if p != q {
            let (x, y) = (i % w, i / w);
            (n, r) = (n + 1, (r.0.min(x), r.1.min(y), r.2.max(x), r.3.max(y)));
        }
    }
    Some(format!("{n} pixels in {r:?}"))
}

/// The hands: mouse and keys, for any window.
#[derive(Default)]
pub(crate) struct Hands {
    pub at: (f32, f32),
    held: Option<Button>,
    pub screen: Screen,
    pub log: Vec<String>,
}

const KEYS: [&str; 34] = [
    "escape",
    "enter",
    "tab",
    "shift+tab",
    "backspace",
    "delete",
    "up",
    "down",
    "left",
    "right",
    "home",
    "end",
    "pageup",
    "pagedown",
    "space",
    "a",
    "z",
    "ctrl+a",
    "ctrl+c",
    "ctrl+shift+f",
    "ctrl+shift+p",
    "ctrl+shift+l",
    "ctrl+shift+a",
    "shift+pageup",
    "shift+pagedown",
    "ctrl+shift+up",
    "ctrl+shift+c",
    "f3",
    "f11",
    "alt+left",
    "ctrl+backspace",
    "ctrl+enter",
    "shift+enter",
    "ctrl+tab",
];

impl Hands {
    pub fn note(&mut self, s: String) {
        self.log.push(s);
    }

    fn key(&mut self, f: &mut dyn Face, combo: &str, now: f64) {
        self.note(format!("key {combo}"));
        let c = crate::actions::Combo::parse(combo).unwrap();
        let text: String = match c.key {
            Key::Char(k) if !c.mods.ctrl && !c.mods.alt => k.to_string(),
            _ => String::new(),
        };
        for kind in [Kind::Press, Kind::Release] {
            f.key(&KeyIn { key: c.key, mods: c.mods, kind, text: &text, shifted: None, base: None }, now);
        }
        let key = Key::Modifier(57441);
        f.key(&KeyIn { key, mods: Mods::default(), kind: Kind::Release, text: "", shifted: None, base: None }, now);
    }

    /// Something with the mouse or the keyboard. `spots`: places where there is something.
    pub fn act(&mut self, f: &mut dyn Face, d: &mut Dice, (w, h): (f32, f32), spots: &[(f32, f32)], now: f64) {
        let place = |d: &mut Dice| match d.below(6) {
            0..=2 if !spots.is_empty() => d.of(spots),
            3 => (d.unit() * w, d.unit() * 70.0),
            _ => (d.unit() * (w + 60.0) - 30.0, d.unit() * (h + 60.0) - 30.0),
        };
        match d.below(12) {
            0..=3 => {
                self.at = place(d);
                self.note(format!("va a {:?}", self.at));
                f.motion(self.at.0, self.at.1, now);
            }
            4..=6 if self.held.is_none() => {
                let b = d.of(&[Button::Left, Button::Left, Button::Left, Button::Left, Button::Right, Button::Middle]);
                self.note(format!("press {b:?} at {:?}", self.at));
                f.press(b, self.at.0, self.at.1, now);
                if d.one_in(3) {
                    self.held = Some(b);
                } else {
                    f.release(b, self.at.0, self.at.1, now);
                }
            }
            4..=6 => {
                let b = self.held.take().unwrap_or(Button::Left);
                self.note(format!("release {b:?} at {:?}", self.at));
                f.release(b, self.at.0, self.at.1, now);
            }
            7 | 8 => {
                let (dy, exact) = (d.of(&[-3.0, -1.0, 1.0, 3.0, 12.5, -7.25]), d.one_in(2));
                self.note(format!("wheel {dy} {exact}"));
                f.wheel(0.0, dy, exact, now);
            }
            9 | 10 => {
                let k = d.of(&KEYS);
                self.key(f, k, now);
            }
            _ => {
                self.note("the mouse leaves".into());
                self.held = None;
                f.leave(now);
            }
        }
    }
}

/// What a program may write.
fn text(d: &mut Dice) -> String {
    const BITS: [&str; 58] = [
        "some words ",
        "naïve → ",
        "日本語",
        "👩‍👩‍👧 ",
        "e\u{301}",
        "=>!=<=",
        "\r\n",
        "\r\n\r\n",
        "\r",
        "\t",
        "\x08",
        "\x07",
        "\x1b[31m",
        "\x1b[1;44m",
        "\x1b[0m",
        "\x1b[7m",
        "\x1b[3;4:3m",
        "\x1b[38;2;200;90;10m",
        "\x1b[H",
        "\x1b[2J",
        "\x1b[3J",
        "\x1b[K",
        "\x1b[1K",
        "\x1b[2K",
        "\x1b[5;5H",
        "\x1b[99;99H",
        "\x1b[3A",
        "\x1b[2B",
        "\x1b[10C",
        "\x1b[4D",
        "\x1b[?1049h",
        "\x1b[?1049l",
        "\x1b[?25l",
        "\x1b[?25h",
        "\x1b[?1000h",
        "\x1b[?1000l",
        "\x1b[?1002h\x1b[?1006h",
        "\x1b[?1002l\x1b[?1006l",
        "\x1b[?2026h",
        "\x1b[?2026l",
        "\x1b[2;8r",
        "\x1b[r",
        "\x1b[3L",
        "\x1b[2M",
        "\x1b[4P",
        "\x1b[5@",
        "\x1b7",
        "\x1b8",
        "\x1bM",
        "\x1b[3 q",
        "\x1b]0;title é\x07",
        "\x1b]8;;https://a.org/x\x07link\x1b]8;;\x07",
        "https://example.com/path?a=1 ",
        "\x1b]11;#102030\x07",
        "\x1b]111\x07",
        "\x1b]9;4;1;45\x07",
        "\x1b]9;4;0\x07",
        "\x1bc",
    ];
    match d.below(10) {
        0 => format!("\x1b]133;D;{}\x07\x1b]133;A\x07$ \x1b]133;B\x07", d.of(&[0, 0, 1, 130])),
        1 => {
            let c = d.of(&["ls -la", "sudo dnf upgrade", "wget https://a.b/c", "curl -O a.b/c", "npm install"]);
            format!("{c}\r\n\x1b]133;C\x07")
        }
        2 | 3 => {
            let (k, w) = (d.below(101), d.of(&[10, 20, 40]));
            let n = k * w / 100;
            let end = d.of(&["", "\r\n", "\r\n\x1b[A"]);
            format!("\r[{}{}] {k:3}% {}MB/s{end}", "#".repeat(n), "-".repeat(w - n), d.below(90))
        }
        4 => format!("\rReceiving objects: {:3}% (4/9)", d.below(101)),
        5 => (0..d.below(40)).map(|i| format!("row {i} of many\r\n")).collect(),
        6 => format!("{}\r\n", "long ".repeat(d.below(60))),
        7 => {
            let c = d.of(&[
                "git p",
                "git push o",
                "ls -",
                "npm",
                " git",
                "ls a",
                "Password: ",
                "Password: ****",
                "**",
                "\x08 \x08",
            ]);
            let at = d.of(&["\x1b]133;A\x07$ \x1b]133;B\x07", "\x1b]133;C\x07", "\r\x1b[K", ""]);
            format!("{at}{c}")
        }
        _ => (0..1 + d.below(8)).map(|_| d.of(&BITS)).collect(),
    }
}

fn settings(d: &mut Dice) -> Config {
    let mut c = Config::factory();
    c.welcome.style = d.of(&[Greeting::None, Greeting::Cards, Greeting::Classic, Greeting::Dials]);
    c.general.theme_mode = d.of(&[ThemeMode::Dark, ThemeMode::Light]);
    c.general.animations = !d.one_in(3);
    c.general.window_buttons = d.of(WindowButtons::ALL);
    c.look.background = d.of(BgStyle::ALL);
    c.look.bg_opacity = d.of(&[1.0, 0.8]);
    c.look.padding = d.of(&[4.0, 12.0, 40.0]);
    c.text.size = d.of(&[8.0, 12.0, 20.0]);
    c.text.line_height = d.of(&[1.0, 1.2, 1.6]);
    c.r#use.scrollbar = d.of(SideBar::ALL);
    c.r#use.smooth_scroll = d.one_in(2);
    c.r#use.history = d.of(&[0, 50, 10_000]);
    c.commands.sticky = d.one_in(2);
    c.work.effect = d.of(crate::config::Effect::ALL);
    c.work.at = d.of(&[WorkAt::Text, WorkAt::Text, WorkAt::Right, WorkAt::Low]);
    c.work.finish = d.of(Finish::ALL);
    c.typing.mask = d.of(crate::config::Mask::ALL);
    c.typing.mask_color = d.of(crate::config::MaskColor::ALL);
    c.typing.lock = d.one_in(2);
    c
}

struct Play {
    a: App,
    now: f64,
    d: Dice,
    h: Hands,
    desk: Option<Desk>,
}

/// A desktop that lends the images to draw on, as Wayland does.
#[derive(Default)]
struct Desk {
    sheets: Sheets<Paper>,
    /// How many images it holds on to, counting the one it shows.
    hold: usize,
    held: Vec<std::rc::Rc<std::cell::Cell<bool>>>,
    /// What could not be shown yet.
    owed: Vec<Area>,
    /// How many frames were drawn on what it lent.
    straight: usize,
}

impl Desk {
    /// What the program does for each frame.
    fn draw(&mut self, a: &mut App, now: f64) {
        while self.held.len() > self.hold {
            self.held.remove(0).set(false);
        }
        let size = a.pixels();
        let make = || Paper::new(size);
        if a.pixmap().is_none() {
            let Some((mut pm, blank)) = self.sheets.lend(size, false, make) else { return };
            a.render_to(&mut pm, blank, now);
            let damage = a.damage();
            self.owed.clear();
            if damage.is_empty() {
                return;
            }
            self.sheets.show(&damage);
            self.straight += 1;
        } else {
            a.render(now);
            self.owed.extend(a.damage());
            let pm = a.pixmap().unwrap();
            if self.owed.is_empty() || self.sheets.give(pm, &self.owed, make).is_none() {
                return;
            }
            self.owed.clear();
            a.drop_image();
            assert!(a.pm.is_none() || a.modal.is_some(), "it kept an image it does not need");
        }
        self.sheets.seen().busy.set(true);
        self.held.push(self.sheets.seen().busy.clone());
    }
}

impl Play {
    fn new(seed: u64) -> Play {
        let mut d = Dice::new(seed);
        let cfg = settings(&mut d);
        let dark = cfg.general.theme_mode != ThemeMode::Light;
        let mut a = App::new(cfg, look(dark), Fonts::load(), None);
        a.open_tab("/tmp".into(), Vec::new());
        a.resize(620.0, 380.0, d.of(&[1.0, 1.0, 1.25, 2.0]));
        a.set_window(WindowState { active: true, ..WindowState::default() });
        let programs = ["git", "ls", "npm"].map(String::from).to_vec();
        let history =
            ["git push origin main", "ls -la ~/日本語/naïve", "npm run dev -- --host"].map(String::from).to_vec();
        a.set_shelf(Arc::new(Shelf { history, programs }));
        // Some draw on an image of their own, and the others on those of a desktop that lets go of them
        // sooner or later.
        let desk = [None, Some(0), Some(1), Some(2)][seed as usize % 4].map(|hold| Desk { hold, ..Desk::default() });
        Play { a, now: 10.0, d, h: Hands::default(), desk }
    }

    fn draw(&mut self) {
        match &mut self.desk {
            Some(d) => d.draw(&mut self.a, self.now),
            None => {
                self.a.render(self.now);
                self.h.screen.show(&mut self.a);
            }
        }
        for c in self.a.take() {
            match c {
                // The program exits, a bit later.
                Cmd::Kill(id) => self.a.ended(id, 0),
                Cmd::Ask { .. } => self.a.paste("pasted\non two rows"),
                Cmd::Config(c) => self.a.set_config(*c, look(true)),
                Cmd::List(path) => self.a.set_folder(Folder { path, names: vec![("blue".into(), false)] }),
                _ => {}
            }
        }
        if self.a.tab().is_none() {
            self.a.open_tab("/tmp".into(), Vec::new());
        }
    }

    /// Repainting everything has to give the same result.
    fn check(&mut self) {
        // Halfway through a program's frame the previous one is shown: let it finish.
        let half: Vec<PaneId> = self.a.panes.values().filter(|p| p.term.sync.is_some()).map(|p| p.id).collect();
        half.into_iter().for_each(|id| self.a.output(id, b"\x1b[?2026l"));
        // What was left for the next frame.
        let end = self.now + 0.06;
        while let Some(t) = self.a.next(self.now).filter(|t| *t <= end && self.now < end) {
            self.now = t.max(self.now + 0.004);
            self.draw();
        }
        // The spinning ring runs on its own: bring it up to date.
        self.a.dirty.bar |= self.a.tabs.iter().any(|t| self.a.tab_progress(t) == Some(Progress::Busy));
        // And a job's card, likewise.
        self.a.dirty.over |= self.a.visible().into_iter().any(|id| self.a.card_place(id).is_some());
        self.draw();
        let got = match &self.desk {
            Some(d) => d.sheets.seen().data.clone(),
            None => self.a.pixmap().unwrap().data().to_vec(),
        };
        self.a.dirty.everything();
        self.a.render(self.now);
        let want = self.a.pixmap().unwrap();
        if let Some(d) = differ(&got, want.data(), want.width() as usize) {
            keep(want, &got);
            panic!("in pieces it is not the same: {d}");
        }
        match &mut self.desk {
            Some(d) => d.draw(&mut self.a, self.now),
            None => self.h.screen.show(&mut self.a),
        }
    }

    fn step(&mut self) {
        let size = self.a.size;
        let pane = self.a.panes.keys().copied().collect::<Vec<_>>();
        match self.d.below(20) {
            0..=8 => {
                let mut spots: Vec<(f32, f32)> = self.a.buttons.iter().map(|b| (b.0.cx(), b.0.cy())).collect();
                for p in self.a.panes.values() {
                    let r = p.rect;
                    spots.extend([(r.right() - 3.0, r.y + r.h * self.d.unit()), (r.x, r.cy()), (r.cx(), r.bottom())]);
                }
                let (now, d) = (self.now, &mut self.d);
                self.h.act(&mut self.a, d, size, &spots, now);
            }
            9..=14 => {
                let id = self.d.of(&pane);
                let t = text(&mut self.d);
                self.h.note(format!("{id:?} types {t:?}"));
                self.a.output(id, t.as_bytes());
            }
            15 | 16 => {
                let a = self.d.of(Action::ALL);
                self.h.note(format!("action {a:?}"));
                self.a.act(a);
            }
            17 => {
                let id = self.d.of(&pane);
                match self.d.below(10) {
                    8 | 9 => {
                        let on = !self.d.one_in(3);
                        self.h.note(format!("password {on}"));
                        self.a.set_secret(id, on);
                    }
                    0 | 1 => {
                        let (w, h) = (300.0 + self.d.unit() * 500.0, 170.0 + self.d.unit() * 400.0);
                        let s = self.d.of(&[1.0, 1.25, 1.5, 2.0]);
                        self.h.note(format!("size {w} × {h} at {s}"));
                        self.a.resize(w, h, s);
                    }
                    2 => {
                        let c = settings(&mut self.d);
                        self.h.note("other configuration".into());
                        let dark = c.general.theme_mode != ThemeMode::Light;
                        self.a.set_config(c, look(dark));
                    }
                    3 => {
                        let w = WindowState {
                            active: !self.d.one_in(3),
                            maximized: self.d.one_in(3),
                            fullscreen: self.d.one_in(5),
                            ..WindowState::default()
                        };
                        self.h.note(format!("window {} {} {}", w.active, w.maximized, w.fullscreen));
                        self.a.set_window(w);
                    }
                    4 => {
                        let p = Proc {
                            name: self.d.of(&["bash", "vim", "ssh"]).into(),
                            root: self.d.one_in(3),
                            remote: self.d.one_in(3).then(|| "me@faraway".into()),
                            busy: self.d.one_in(2),
                            cwd: "/tmp".into(),
                        };
                        self.h.note(format!("program {p:?}"));
                        self.a.set_proc(id, p);
                    }
                    5 => {
                        self.h.note(format!("ends {id:?}"));
                        let code = self.d.of(&[0, 1]);
                        self.a.ended(id, code);
                    }
                    6 => {
                        self.h.note("composing".into());
                        self.a.compose(self.d.of(&["", "にほ", "ñ"]));
                    }
                    _ => {
                        self.h.note("paste".into());
                        self.a.paste(self.d.of(&["x", "rm -rf\nthing\n", ""]));
                    }
                }
            }
            _ => {
                let t = self.d.of(&[0.004, 0.016, 0.1, 0.4, 1.3, 3.0]);
                self.h.note(format!("{t} s go by"));
                let end = self.now + t;
                for _ in 0..12 {
                    let next = self.a.next(self.now).unwrap_or(f64::MAX).max(self.now + 0.008);
                    if next >= end {
                        break;
                    }
                    self.now = next;
                    self.draw();
                }
                self.now = end;
            }
        }
        self.now += 0.002;
        self.draw();
    }
}

/// The seeds to try, each one in its own thread.
pub(crate) fn seeds(usual: std::ops::Range<u64>, one: impl Fn(u64, usize) -> Result<(), String> + Sync) {
    let asked = std::env::var("TERMKYN_MONKEY").ok();
    let asked =
        asked.as_deref().and_then(|s| s.split_once("..")).and_then(|(a, b)| Some(a.parse().ok()?..b.parse().ok()?));
    let steps = std::env::var("TERMKYN_STEPS").ok().and_then(|s| s.parse().ok()).unwrap_or(100);
    let seeds = asked.unwrap_or(usual);
    let next = std::sync::Mutex::new(seeds);
    let bad = std::sync::Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(4, |n| (n.get() * 2 / 3).max(1));
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let Some(seed) = next.lock().unwrap().next() else { break };
                    // In its own thread, named after the seed: that is how the images are named.
                    let own = std::thread::Builder::new().name(seed.to_string());
                    let run = std::thread::scope(|s| own.spawn_scoped(s, || one(seed, steps)).unwrap().join().unwrap());
                    if let Err(e) = run {
                        bad.lock().unwrap().push(format!("seed {seed}: {e}"));
                    }
                }
            });
        }
    });
    let bad = bad.into_inner().unwrap();
    assert!(bad.is_empty(), "{} bad\n{}", bad.len(), bad.join("\n\n"));
}

/// What happened, with the last things that were done.
pub(crate) fn told(e: &(dyn std::any::Any + Send), step: usize, log: &[String]) -> String {
    let why = e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string()));
    let last = log[log.len().saturating_sub(14)..].join("\n    ");
    format!("step {step}: {}\n    {last}", why.unwrap_or_default())
}

#[test]
fn a_monkey_in_the_terminal() {
    seeds(0..8, |seed, steps| {
        let mut p = Play::new(seed);
        p.draw();
        for i in 0..steps {
            let ok = catch_unwind(AssertUnwindSafe(|| {
                p.step();
                if i % 3 == 0 {
                    p.check();
                }
            }));
            if let Err(e) = ok {
                return Err(told(&*e, i, &p.h.log));
            }
        }
        match &p.desk {
            Some(d) if d.straight == 0 => Err("it never drew straight".into()),
            _ => Ok(()),
        }
    });
}
