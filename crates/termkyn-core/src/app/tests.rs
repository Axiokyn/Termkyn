//! The whole window without a screen: it is spoken to as the desktop would, and the image is
//! checked.

use super::*;
use crate::config::{BgStyle, Effect, Greeting, Scheme, ThemeMode, WindowButtons, WindowColors, WorkAt};
use crate::ui;
use termkyn_vt::keys::{Button, Input as KeyIn, Key, Kind, Mods};

pub struct Rig {
    pub a: App,
    pub now: f64,
    pub cmds: Vec<Cmd>,
}

pub fn look(dark: bool) -> SystemLook {
    SystemLook { dark, accent: Some(crate::color::Rgba::rgb8(0x3d, 0x8b, 0xfd)) }
}

impl Rig {
    pub fn new(cfg: Config, w: f32, h: f32, scale: f32) -> Rig {
        let dark = cfg.general.theme_mode != ThemeMode::Light;
        let mut a = App::new(cfg, look(dark), Fonts::load(), None);
        a.open_tab("/tmp".into(), Vec::new());
        a.resize(w, h, scale);
        let mut r = Rig { a, now: 10.0, cmds: Vec::new() };
        r.settle();
        r
    }

    /// Draws until nothing is left moving.
    pub fn settle(&mut self) {
        for _ in 0..400 {
            self.now += 1.0 / 60.0;
            self.a.render(self.now);
            self.a.damage();
            self.cmds.extend(self.a.take());
            if self.a.next(self.now).is_none_or(|t| t > self.now + 0.3) {
                break;
            }
        }
    }

    pub fn step(&mut self, t: f64) {
        self.now += t;
        self.a.render(self.now);
        self.cmds.extend(self.a.take());
    }

    pub fn pane(&self) -> PaneId {
        self.a.tab().unwrap().focus
    }

    pub fn feed(&mut self, s: &str) {
        let id = self.pane();
        self.a.output(id, s.as_bytes());
        self.settle();
    }

    pub fn key(&mut self, combo: &str) {
        let c = crate::actions::Combo::parse(combo).unwrap();
        let text: String = match c.key {
            Key::Char(k) if !c.mods.ctrl => k.to_string(),
            _ => String::new(),
        };
        let i = KeyIn { key: c.key, mods: c.mods, kind: Kind::Press, text: &text, shifted: None, base: None };
        self.a.key(&i, self.now);
        let up = KeyIn {
            mods: Mods::default(),
            key: Key::Modifier(57441),
            kind: Kind::Release,
            text: "",
            shifted: None,
            base: None,
        };
        self.a.key(&up, self.now);
        self.settle();
    }

    pub fn type_in(&mut self, s: &str) {
        for c in s.chars() {
            let t = c.to_string();
            let i = KeyIn {
                key: Key::Char(c),
                mods: Mods::default(),
                kind: Kind::Press,
                text: &t,
                shifted: None,
                base: None,
            };
            self.a.key(&i, self.now);
        }
        self.settle();
    }

    pub fn click_with(&mut self, b: Button, x: f32, y: f32) {
        self.now += 0.6;
        self.a.press(b, x, y, self.now);
        self.step(0.02);
        self.a.release(b, x, y, self.now);
        self.settle();
    }

    pub fn click(&mut self, x: f32, y: f32) {
        self.click_with(Button::Left, x, y);
    }

    /// A click on whatever has that name.
    pub fn touch(&mut self, name: &str) {
        ui::record_controls();
        self.a.dirty.everything();
        self.a.render(self.now);
        let all = ui::take_controls();
        let r = all
            .iter()
            .rev()
            .find(|c| c.name.ends_with(name))
            .unwrap_or_else(|| panic!("“{name}” is missing in {all:?}"))
            .rect;
        self.click(r.cx(), r.cy());
    }

    /// Where the cell (column, row) is, in points.
    pub fn cell(&self, x: usize, y: usize) -> (f32, f32) {
        let p = self.a.current().unwrap();
        let (cw, ch, s) = (self.a.metrics().w as f32, self.a.metrics().h as f32, self.a.scale);
        ((p.text.x0 as f32 + (x as f32 + 0.5) * cw) / s, (p.text.y0 as f32 + (y as f32 + 0.5) * ch) / s)
    }

    pub fn written(&mut self) -> String {
        let mut out = Vec::new();
        for c in std::mem::take(&mut self.cmds) {
            if let Cmd::Write(_, b) = c {
                out.extend(b);
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    pub fn save(&self, name: &str) {
        let Ok(dir) = std::env::var("TERMKYN_SHOTS") else { return };
        // Over something with color, to see what is translucent.
        let pm = self.a.pixmap().unwrap();
        let mut out = Pixmap::new(pm.width(), pm.height()).unwrap();
        for (i, p) in out.pixels_mut().iter_mut().enumerate() {
            let (x, y) = (i as u32 % pm.width(), i as u32 / pm.width());
            *p = tiny_skia::ColorU8::from_rgba(
                90 + (x * 80 / pm.width()) as u8,
                110,
                120 + (y * 80 / pm.height()) as u8,
                255,
            )
            .premultiply();
        }
        crate::gfx::blit_over(&mut out.as_mut(), pm, 0, 0, 1.0);
        crate::gfx::save_png(&out, &format!("{dir}/{name}.png"));
    }

    /// What is painted piece by piece equals painting everything again.
    pub fn check(&mut self, what: &str) {
        let got = self.a.pixmap().unwrap().data().to_vec();
        self.a.dirty.everything();
        self.a.render(self.now);
        let want = self.a.pixmap().unwrap();
        let w = want.width() as usize;
        let diff = got.chunks_exact(4).zip(want.data().chunks_exact(4)).position(|(a, b)| a != b);
        if let Some(i) = diff {
            let n = got.chunks_exact(4).zip(want.data().chunks_exact(4)).filter(|(a, b)| a != b).count();
            self.save("bad-new");
            if let Some(p) = self.a.pm.as_mut() {
                p.data_mut().copy_from_slice(&got);
            }
            self.save("bad-old");
            panic!("{what}: {n} different pixels, the first at {},{}", i % w, i / w);
        }
    }
}

pub fn session() -> String {
    let mark = |s: &str| format!("\x1b]133;{s}\x07");
    let prompt = |dir: &str| format!("{}\x1b[1;32m➜\x1b[0m \x1b[1;34m{dir}\x1b[0m {}", mark("A"), mark("B"));
    let mut s = String::new();
    s += &format!(
        "{}cargo build --release\r\n{}",
        prompt("~/projects/termkyn"),
        mark("C;cmdline_url=cargo%20build%20--release")
    );
    s += "\x1b[1;32m   Compiling\x1b[0m termkyn-vt v0.1.0\r\n\x1b[1;33mwarning\x1b[0m: unused variable => `x`\r\n";
    s += "\x1b[1;32m    Finished\x1b[0m `release` in 12.40s\r\n";
    s += &mark("D;0");
    s += &format!("{}ls --color\r\n{}", prompt("~/projects/termkyn"), mark("C;cmdline_url=ls%20--color"));
    s += "\x1b[1;34mcrates\x1b[0m  Cargo.toml  \x1b[1;32mbuild.sh\x1b[0m  \x1b[35mphoto.png\x1b[0m  LICENSE\r\n";
    s += &mark("D;0");
    s += &format!("{}do thing\r\n{}", prompt("~/projects/termkyn"), mark("C;cmdline_url=do%20thing"));
    s += "\x1b[31mbash: do: command not found\x1b[0m\r\n";
    s += &mark("D;127");
    s += &prompt("~/projects/termkyn");
    s
}

fn rig() -> Rig {
    let mut r = Rig::new(Config::factory(), 900.0, 560.0, 1.0);
    r.feed(&session());
    r
}

#[test]
fn it_shows() {
    let mut r = rig();
    r.save("window");
    r.check("open");
    r.key("ctrl+shift+t");
    r.feed("ana@home:~$ ");
    r.key("ctrl+shift+d");
    r.feed("\x1b]0;htop\x07hello\r\n");
    r.key("ctrl+shift+e");
    r.check("split");
    r.save("split");
    r.key("alt+left");
    r.feed(&session());
    r.key("ctrl+shift+f");
    r.type_in("cargo");
    r.save("find");
    r.check("find");
    r.key("escape");
    r.key("ctrl+shift+p");
    r.type_in("tab");
    r.save("palette");
    r.check("palette");
    r.key("escape");
    let (x, y) = r.cell(6, 3);
    r.click_with(Button::Right, x, y);
    r.save("menu");
    r.check("menu");
    r.key("escape");
    r.check("menu closed");
    r.a.paste("one\ntwo\nthree");
    r.settle();
    r.save("paste");
    r.check("paste");
    r.key("escape");
}

#[test]
fn it_shows_in_light_and_other_styles() {
    for (i, (bg, b, window, scheme)) in [
        (BgStyle::Glass, WindowButtons::Lights, WindowColors::Text, Scheme::Bright),
        (BgStyle::Acrylic, WindowButtons::Chip, WindowColors::Grape, Scheme::Night),
        (BgStyle::Gradient, WindowButtons::Stroke, WindowColors::Earth, Scheme::Breeze),
        (BgStyle::Solid, WindowButtons::Block, WindowColors::Ocean, Scheme::Breeze),
    ]
    .into_iter()
    .enumerate()
    {
        let mut c = Config::factory();
        c.general.theme_mode = if i % 2 == 0 { ThemeMode::Light } else { ThemeMode::Dark };
        (c.look.background, c.general.window_buttons) = (bg, b);
        (c.look.window, c.look.scheme) = (window, scheme);
        let mut r = Rig::new(c, 760.0, 420.0, 1.5);
        r.feed(&session());
        r.key("ctrl+shift+t");
        r.feed(&session());
        let (x, y) = r.cell(12, 3);
        r.click_with(Button::Right, x, y);
        r.save(&format!("style-{i}"));
        r.check("style");
    }
}

#[test]
fn keyboard_and_clipboard() {
    let mut r = rig();
    r.written();
    r.type_in("ls");
    r.key("enter");
    r.key("ctrl+c");
    r.key("up");
    assert_eq!(r.written(), "ls\r\x03\x1b[A");
    // A double click selects the word; Ctrl+C copies it and interrupts nothing.
    let (x, y) = r.cell(24, 0);
    for _ in 0..2 {
        r.a.press(Button::Left, x, y, r.now);
        r.a.release(Button::Left, x, y, r.now + 0.05);
        r.now += 0.1;
    }
    r.settle();
    r.key("ctrl+c");
    assert!(r.cmds.contains(&Cmd::Copy { text: "cargo".into(), primary: false }), "{:?}", r.cmds);
    assert!(!r.written().contains('\x03'));
    r.key("ctrl+c");
    assert_eq!(r.written(), "\x03");
    // Pasting several lines asks; a single one goes straight in.
    r.a.paste("one");
    r.a.paste("one\ntwo\n");
    r.settle();
    assert_eq!(r.written(), "one");
    r.key("enter");
    assert_eq!(r.written(), "one\rtwo\r");
    // Ctrl+V while typing a command pastes.
    r.key("ctrl+v");
    assert!(r.cmds.contains(&Cmd::Ask { primary: false }));
}

#[test]
fn tabs_and_panes() {
    let mut r = rig();
    let first = r.pane();
    // With a single pane and a single tab, those keys belong to the program.
    r.written();
    r.key("alt+left");
    r.key("alt+1");
    assert_eq!(r.written(), "\x1b[1;3D\x1b1");
    r.key("ctrl+shift+d");
    let second = r.pane();
    assert_ne!(first, second);
    assert_eq!(r.a.shown(), 2);
    r.key("alt+left");
    assert_eq!(r.pane(), first);
    r.written();
    r.key("ctrl+shift+b");
    r.type_in("a");
    assert_eq!(r.written(), "aa");
    r.key("ctrl+shift+b");
    r.key("ctrl+shift+z");
    assert_eq!(r.a.visible(), [first]);
    r.check("zoomed");
    r.key("ctrl+shift+w");
    assert_eq!((r.a.shown(), r.pane()), (1, second));
    r.key("ctrl+shift+t");
    r.key("ctrl+shift+t");
    assert_eq!((r.a.tabs.len(), r.a.active), (3, 2));
    r.key("ctrl+tab");
    assert_eq!(r.a.active, 0);
    r.key("alt+9");
    assert_eq!(r.a.active, 2);
    // Drag the last one to the beginning.
    let slot = r.a.tabs[2].x + 20.0;
    let (x0, y) = (slot, 44.0);
    let id = r.a.tabs[2].id;
    r.a.press(Button::Left, x0, y, r.now);
    for i in 1..=20 {
        r.a.motion(x0 - i as f32 * 21.0, y, r.now);
        r.step(0.016);
    }
    r.a.release(Button::Left, x0 - 420.0, y, r.now);
    r.settle();
    assert_eq!((r.a.tabs[0].id, r.a.active), (id, 0));
    r.check("drag");
    for _ in 0..3 {
        r.key("ctrl+shift+w");
    }
    assert_eq!(r.cmds.last(), Some(&Cmd::Close));
}

#[test]
fn closing_something_busy_asks() {
    let mut r = rig();
    r.feed("asleep\r\n\x1b]133;C;cmdline_url=sleep%20100\x07");
    r.a.close_window();
    r.settle();
    r.save("close");
    assert!(!r.cmds.contains(&Cmd::Close));
    r.key("escape");
    r.a.close_window();
    r.touch("Cancel");
    assert!(!r.cmds.contains(&Cmd::Close) && r.a.modal.is_none());
    r.a.close_window();
    r.key("enter");
    assert!(r.cmds.contains(&Cmd::Close));
}

#[test]
fn scrollback() {
    let mut r = rig();
    r.feed("many\r\n\x1b]133;C;cmdline_url=many%20lines\x07");
    for i in 0..200 {
        r.feed(&format!("line {i}\r\n"));
    }
    r.a.motion(300.0, 300.0, r.now);
    for _ in 0..6 {
        r.a.wheel(0.0, 1.0, false, r.now);
        r.step(0.016);
    }
    r.check("halfway");
    r.settle();
    assert_eq!(r.a.current().unwrap().term.view, 18);
    r.save("history");
    r.check("history");
    r.touch("arrow-down");
    assert_eq!(r.a.current().unwrap().term.view, 0);
    r.check("back to the end");
    r.key("shift+pageup");
    r.type_in("x");
    assert_eq!(r.a.current().unwrap().term.view, 0);
    r.feed("\x1b]133;D;3\x07");
    r.key("ctrl+shift+up");
    r.key("ctrl+shift+up");
    r.check("to the previous command");
    // The four outputs, and typing something afterwards.
    r.key("ctrl+shift+o");
    assert!(r.cmds.iter().any(|c| matches!(c, Cmd::Copy { text, .. } if text.contains("line 199"))));
}

#[test]
fn links_and_more() {
    let mut r = rig();
    r.feed("see https://axiokyn.com/a?b=1 and http://other.com\r\n");
    r.key("ctrl+shift+l");
    r.save("links");
    r.check("links");
    r.type_in("a");
    assert!(r.cmds.contains(&Cmd::Open("http://other.com".into())), "{:?}", r.cmds);
    r.key("ctrl++");
    r.check("bigger");
    r.save("big");
    let n = r.a.current().unwrap().term.rows();
    r.key("ctrl+0");
    assert!(r.a.current().unwrap().term.rows() > n);
    r.a.act(Action::RenameTab);
    r.settle();
    r.type_in("Server");
    r.save("name");
    r.key("enter");
    assert_eq!(r.a.tab_title(0), "Server");
    r.settle();
    r.a.set_focus(false);
    r.settle();
    r.check("unfocused");
    r.save("unfocused");
}

/// The close button lights up over its whole height and nothing below: there the bar goes on.
#[test]
fn close_button_under_the_mouse() {
    let scale = 1.5;
    let mut r = Rig::new(Config::factory(), 760.0, 420.0, scale);
    r.feed(&session());
    let b = r.a.buttons.iter().find(|(_, s)| *s == input::Spot::Window(chrome::WinButton::Close)).unwrap().0;
    r.a.motion(b.cx(), b.cy(), r.now);
    r.settle();
    r.save("close-hover");
    let pm = r.a.pixmap().unwrap();
    // Column to the left of the cross, away from the rounding. The image goes in BGRA.
    let red = |y: f32| {
        let c = pm.pixel(((b.x + 12.0) * scale) as u32, (y * scale) as u32).unwrap();
        c.blue() > 150 && c.red() < 80
    };
    assert!(red(b.y + 1.0) && red(b.cy()) && red(b.bottom() - 1.0), "{b:?}");
    assert!(!red(b.bottom() + 1.0), "{b:?}");
}

/// Nothing at the top overlaps even with the window at its minimum size, with each set of
/// buttons.
#[test]
fn narrow_bar() {
    for b in WindowButtons::ALL {
        for w in [240.0, 280.0, 330.0, 420.0] {
            let mut cfg = Config::factory();
            cfg.general.window_buttons = *b;
            let out = 2.0 * draw::HALO;
            let mut r = Rig::new(cfg, w + out, 260.0, 1.0);
            r.key("ctrl+shift+t");
            r.settle();
            if w == 240.0 {
                r.save(&format!("narrow-{b:?}"));
            }
            let win = r.a.chrome.window(w + out, 260.0);
            let mut spots: Vec<Rect> =
                r.a.buttons.iter().filter(|(_, s)| !matches!(s, input::Spot::TabClose(_))).map(|(r, _)| *r).collect();
            spots.retain(|r| r.y < 64.0 && r.w > 0.0);
            spots.sort_by(|a, b| a.x.total_cmp(&b.x));
            for v in spots.windows(2) {
                assert!(v[0].right() <= v[1].x + 0.5, "{b:?}, {w}: {v:?}");
            }
            let (first, last) = (spots[0].x, spots.last().unwrap().right());
            assert!(first >= win.x && last <= win.right() + 0.5, "{b:?}, {w}: {first} {last} {win:?}");
        }
    }
}

/// The tabs that are not in use are seen as tabs too, not just as loose text, and the one in use
/// stands out from them. Also with the window in the background.
#[test]
fn every_tab_can_be_seen() {
    for (mode, name) in [(ThemeMode::Dark, "dark"), (ThemeMode::Light, "light")] {
        for active in [true, false] {
            let mut cfg = Config::factory();
            cfg.general.theme_mode = mode;
            cfg.look.bg_opacity = 1.0;
            let mut r = Rig::new(cfg, 900.0, 300.0, 2.0);
            r.key("ctrl+shift+t");
            r.key("ctrl+shift+t");
            r.a.chrome.active = active;
            r.a.dirty.everything();
            r.settle();
            r.save(&format!("tabs-{name}-{active}"));
            let y = r.a.strip.cy();
            let at = |x: f32| {
                let c = r.a.pixmap().unwrap().pixel((x * 2.0) as u32, (y * 2.0) as u32).unwrap().demultiply();
                crate::color::Rgba::rgb8(c.red(), c.green(), c.blue())
            };
            let (idle, used) = (at(r.a.tabs[0].x + 7.0), at(r.a.tabs[2].x + 7.0));
            let bar = at(r.a.tabs[1].x);
            let (seen, more) = (idle.contrast(&bar), used.contrast(&idle));
            assert!(seen >= 1.12 && more >= 1.12, "{name}, {active}: {seen} {more}");
            assert!(used.contrast(&bar) > seen, "{name}, {active}");
        }
    }
}

/// A long notice fits even if the window is small, and stays for as long as it takes to read.
#[test]
fn long_toasts() {
    let long = "To have it in the application menu: Settings, About";
    for (w, h) in [(900.0, 500.0), (300.0, 240.0)] {
        let mut r = Rig::new(Config::factory(), w, h, 1.0);
        r.a.say(long, "info");
        r.settle();
        r.check(&format!("toast, {w}"));
        r.save(&format!("toast-{w}"));
        let b = r.a.over.last().unwrap().inset(draw::HALO);
        assert!(b.x >= 4.0 && b.right() <= w - 4.0 && b.y >= 40.0 && b.bottom() <= h, "{b:?}");
        r.step(1.8);
        r.settle();
        assert!(r.a.toast.is_some(), "after two seconds it is still there");
        r.step(3.5);
        r.settle();
        assert!(r.a.toast.is_none(), "and then it goes away");
    }
}

/// The menus, the notices and the palette, in every language: whole, not overlapping and
/// translated.
#[test]
fn in_every_language() {
    use crate::i18n::tests::each_language;
    let mark = |s: &str| format!("\x1b]133;{s}\x07");
    let ran = |cmd: &str, exit: u8| {
        format!("{}$ {}{cmd}\r\n{}ok\r\n{}", mark("A"), mark("B"), mark("C;cmdline_url=ls"), mark(&format!("D;{exit}")))
    };
    let text = [ran("ls", 0), ran("ls", 2), mark("A"), "$ ".into(), mark("B")].concat();
    each_language(|c| {
        for (w, h) in [(900.0, 700.0), (560.0, 620.0)] {
            let mut r = Rig::new(Config::factory(), w, h, 1.0);
            r.feed(&text);
            let mut see = |r: &mut Rig, what: &str| {
                r.settle();
                c.frame(&format!("{what}, {w}"), || {
                    r.a.dirty.everything();
                    r.a.render(r.now);
                });
            };
            let (x, y) = r.cell(3, 0);
            r.click_with(Button::Right, x, y);
            see(&mut r, "menu of a command");
            r.key("escape");
            r.key("ctrl+shift+d");
            let (x, y) = r.cell(3, 5);
            r.click_with(Button::Right, x, y);
            see(&mut r, "menu of a pane");
            r.key("escape");
            r.key("ctrl+shift+t");
            let t = r.a.tabs[0].x + 40.0;
            r.click_with(Button::Right, t, 44.0);
            see(&mut r, "menu of a tab");
            r.key("escape");
            r.a.window_menu((w - 60.0, 70.0));
            see(&mut r, "menu of the window");
            r.key("escape");
            r.key("ctrl+shift+p");
            see(&mut r, "palette");
            for _ in 0..4 {
                r.key("pagedown");
                see(&mut r, "palette, further down");
            }
            r.type_in("zzzz");
            see(&mut r, "palette with nothing");
            r.key("escape");
            r.key("ctrl+shift+f");
            see(&mut r, "find");
            r.type_in("zzzz");
            see(&mut r, "find with nothing");
            r.key("escape");
            r.a.act(Action::RenameTab);
            see(&mut r, "name");
            r.key("escape");
            for t in ["a\nb\nc", "ls\n"] {
                r.a.paste(t);
                see(&mut r, "paste");
                r.key("escape");
            }
            for a in [Action::CopyOutput, Action::Copy, Action::Broadcast, Action::Links, Action::ZoomPane] {
                r.a.act(a);
                see(&mut r, a.id());
                r.key("escape");
            }
            r.feed(&format!("sleep 9\r\n{}", mark("C;cmdline_url=sleep%209")));
            r.a.close_window();
            see(&mut r, "close");
            r.key("escape");
            let id = r.pane();
            r.a.ended(id, 3);
            see(&mut r, "ended badly");
        }
    });
}

/// A new window with its welcome, the way the program opens it.
fn greeted(cfg: Config, (w, h): (f32, f32), scale: f32) -> Rig {
    let dark = cfg.general.theme_mode != ThemeMode::Light;
    let mut a = App::new(cfg, look(dark), Fonts::load(), None);
    let (f, v) = crate::sysinfo::sample();
    a.hour = Some(16);
    a.set_facts(Arc::new(f));
    a.set_vitals(v);
    a.open_tab("/tmp".into(), Vec::new());
    a.resize(w, h, scale);
    Rig { a, now: 10.0, cmds: Vec::new() }
}

/// `TERMKYN_SHOTS=… cargo test welcome`: each style, by day and by night.
fn hello(style: Greeting, dark: bool) {
    let mut cfg = Config::factory();
    cfg.welcome.style = style;
    cfg.general.theme_mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    let mut r = greeted(cfg, (900.0, 560.0), 1.0);
    r.settle();
    r.feed("\x1b]133;A\x07\x1b[32m➜\x1b[0m \x1b]133;B\x07");
    r.save(&format!("welcome-{style:?}-{}", if dark { "night" } else { "day" }));
    r.check(&format!("{style:?}"));
    let spawn = r.cmds.iter().filter(|c| matches!(c, Cmd::Spawn { .. })).count();
    assert_eq!(spawn, 1, "{style:?}: the shell starts once");
    let on = !matches!(r.a.current().unwrap().hello, Hello::No);
    assert_eq!(on, style != Greeting::None, "{style:?}");
}

macro_rules! hellos {
    ($($name:ident: $style:ident, $dark:expr;)*) => { $(#[test] fn $name() { hello(Greeting::$style, $dark); })* };
}

hellos! {
    welcome_cards: Cards, true;
    welcome_cards_day: Cards, false;
    welcome_classic: Classic, true;
    welcome_classic_day: Classic, false;
    welcome_dials: Dials, true;
    welcome_dials_day: Dials, false;
    welcome_banner: Banner, true;
    welcome_banner_day: Banner, false;
    welcome_ribbon: Ribbon, true;
    welcome_ribbon_day: Ribbon, false;
    welcome_none: None, true;
}

fn spawns(r: &Rig) -> usize {
    r.cmds.iter().filter(|c| matches!(c, Cmd::Spawn { .. })).count()
}

/// The shell waits for the data, but only for a short while.
#[test]
fn welcome_waits() {
    let mut r = Rig { a: App::new(Config::factory(), look(true), Fonts::load(), None), now: 5.0, cmds: Vec::new() };
    r.a.open_tab("/tmp".into(), Vec::new());
    r.a.resize(900.0, 560.0, 1.0);
    r.step(0.01);
    assert_eq!(spawns(&r), 0);
    assert!(r.cmds.iter().any(|c| matches!(c, Cmd::Vitals)));
    let until = r.a.next(r.now).unwrap();
    assert!(until <= r.now + 0.41, "comes back by itself: {until} from {}", r.now);
    r.step(0.2);
    assert_eq!(spawns(&r), 0);
    r.step(0.25);
    assert_eq!(spawns(&r), 1, "got tired of waiting");
    // If it arrives late, nothing is written in the middle anymore.
    let (f, v) = crate::sysinfo::sample();
    r.a.set_facts(Arc::new(f));
    r.a.set_vitals(v);
    r.settle();
    assert_eq!(r.a.current().unwrap().term.cursor(), (0, 0));
}

/// Only the first tab, or all of them; never when splitting or when opening a standalone
/// program.
#[test]
fn welcome_where() {
    use crate::config::GreetIn;
    for (on, want) in [(GreetIn::Window, false), (GreetIn::Tab, true)] {
        let mut cfg = Config::factory();
        cfg.welcome.on = on;
        cfg.general.animations = false;
        let mut r = greeted(cfg, (900.0, 560.0), 1.0);
        let has = |r: &Rig| matches!(r.a.current().unwrap().hello, Hello::Shown(_));
        r.settle();
        assert!(has(&r));
        r.key("ctrl+shift+t");
        assert_eq!(has(&r), want, "{on:?}");
        r.key("ctrl+shift+d");
        assert!(!has(&r), "when splitting");
        r.a.open_tab("/tmp".into(), vec!["top".into()]);
        r.settle();
        assert!(!has(&r), "a program");
    }
}

/// The cursor blinks by itself, without touching anything, for as long as the window is the one in
/// use; and programs that hide it for a while do not leave it still.
#[test]
fn the_cursor_blinks_alone() {
    use crate::face::{Face, WindowState, alone};
    for on in [true, false] {
        let mut cfg = Config::factory();
        (cfg.text.blink, cfg.welcome.style) = (on, Greeting::None);
        let mut r = Rig::new(cfg, 500.0, 300.0, 1.0);
        r.a.set_window(WindowState { active: true, ..WindowState::default() });
        r.feed("$ ");
        r.wait(1.0);
        let blinks = |r: &mut Rig, what: &str| {
            let n = alone(&mut r.a, &mut r.now, 5.3).changes;
            assert!(if on { (8..=10).contains(&n) } else { n == 0 }, "{what}, on: {on}: {n} changes in 5.3 s");
        };
        blinks(&mut r, "at first");
        // What `less`, `vim` or `top` send on leaving.
        r.feed("\x1b[?25l\x1b[?12l\x1b[?25h");
        blinks(&mut r, "after a program");
        r.wait(60.0);
        blinks(&mut r, "a minute later");
        r.a.set_window(WindowState::default());
        r.settle();
        assert!(alone(&mut r.a, &mut r.now, 5.3).drawn == 0, "in the background it does not blink");
    }
}

/// After the entrance it costs nothing; with live gauges, one look every two seconds.
fn quiet(live: bool) -> (u32, u32) {
    let mut cfg = Config::factory();
    (cfg.welcome.style, cfg.welcome.live) = (Greeting::Cards, live);
    cfg.text.blink = false;
    let mut r = greeted(cfg, (900.0, 560.0), 1.0);
    crate::face::Face::set_window(&mut r.a, crate::face::WindowState { active: true, ..Default::default() });
    let mut v = crate::sysinfo::sample().1;
    v.cpu = None;
    r.a.set_vitals(v);
    let (mut frames, mut asked, end) = (0, 0, r.now + 9.0);
    while let Some(t) = r.a.next(r.now).filter(|t| *t < end) {
        r.now = t.max(r.now + 0.002);
        r.a.render(r.now);
        r.a.damage();
        frames += 1;
        for c in r.a.take() {
            if matches!(c, Cmd::Vitals) {
                asked += 1;
                // The first time there is nothing to compare with.
                v.cpu = (asked > 1).then_some(0.4);
                r.a.set_vitals(v);
            }
        }
    }
    (asked, frames)
}

#[test]
fn welcome_still() {
    let (asked, frames) = quiet(false);
    // One on opening and another to know how busy the processor is.
    assert!(asked == 2 && frames < 90, "{asked} looks, {frames} frames");
}

#[test]
fn welcome_live() {
    let (asked, frames) = quiet(true);
    assert!((5..=6).contains(&asked) && frames < 100, "{asked} looks, {frames} frames");
}

fn pictures(r: &Rig) -> usize {
    let t = &r.a.current().unwrap().term;
    (0..500).filter_map(|l| t.grid.head(l)).map(|r| r.images.len()).sum()
}

/// What is visible of the welcome: whether the drawing is there and how many rows ended up
/// broken.
fn greeting_state(r: &Rig) -> (bool, usize) {
    let p = r.a.current().unwrap();
    let Hello::Shown(s) = &p.hello else { return (false, 0) };
    let split = p.term.grid.heads().filter(|(_, l)| l.wrapped).count();
    (!s.hidden && pictures(r) == 1 && s.sheet.cols <= p.term.cols(), split)
}

/// When the width, the font or the monitor changes, the welcome looks as if it had opened that
/// way.
#[test]
fn welcome_follows_the_width() {
    let same = |r: &mut Rig, cfg: &Config, (w, scale): (f32, f32), what: &str| {
        r.a.resize(w, 560.0, scale);
        r.settle();
        r.feed("");
        assert_eq!(greeting_state(r), (true, 0), "{what}");
        let mut other = greeted(cfg.clone(), (w, 560.0), scale);
        other.settle();
        for x in [&mut *r, &mut other] {
            x.wait(1.5);
            x.a.dirty.everything();
            x.step(0.0);
        }
        assert!(r.a.pixmap().unwrap().data() == other.a.pixmap().unwrap().data(), "{what}: different from a new one");
    };
    for style in [Greeting::Cards, Greeting::Classic, Greeting::Dials, Greeting::Banner, Greeting::Ribbon] {
        let mut cfg = Config::factory();
        cfg.welcome.style = style;
        cfg.text.blink = false;
        let mut r = greeted(cfg.clone(), (900.0, 560.0), 1.0);
        r.settle();
        for size in [(891.0, 1.0), (760.0, 1.0), (1000.0, 1.0), (900.0, 1.25), (900.0, 1.0)] {
            same(&mut r, &cfg, size, &format!("{style:?} a {size:?}"));
        }
        // Much narrower it does not fit: the text stays, and on the way back, everything.
        r.a.resize(240.0, 560.0, 1.0);
        r.settle();
        assert!(!greeting_state(&r).0, "{style:?}");
        r.check(&format!("{style:?} narrow"));
        r.a.resize(900.0, 560.0, 1.0);
        r.settle();
        assert_eq!(greeting_state(&r), (true, 0), "{style:?} after narrow");
        r.check(&format!("{style:?} after narrow"));
    }
}

/// In a pane split in half it is still there, and with a full-screen program too.
#[test]
fn welcome_in_half_a_pane() {
    let mut r = greeted(Config::factory(), (1000.0, 560.0), 1.0);
    r.settle();
    r.feed("\x1b]133;A\x07$ \x1b]133;B\x07");
    r.feed("\x1b[?1049h\x1b[Hvim");
    r.a.resize(620.0, 560.0, 1.0);
    r.settle();
    r.feed("\x1b[?1049l");
    assert_eq!(greeting_state(&r), (true, 0));
    r.check("back from vim, narrower");
    r.save("welcome-narrow");
}

/// It goes away with everything else on clear.
#[test]
fn welcome_goes_away() {
    let mut r = greeted(Config::factory(), (900.0, 560.0), 1.0);
    r.settle();
    assert_eq!(pictures(&r), 1);
    r.feed("\x1b[H\x1b[2J\x1b[3J");
    assert_eq!(pictures(&r), 0);
    r.check("clear");
    // What is no longer as it was written is not touched.
    let mut r = greeted(Config::factory(), (900.0, 560.0), 1.0);
    r.settle();
    r.feed("\x1b7\x1b[3;40Hsome text\x1b8");
    r.a.resize(760.0, 560.0, 1.0);
    r.settle();
    let t = &r.a.current().unwrap().term;
    let text: String = (0..500)
        .filter_map(|l| t.grid.line(l))
        .map(|l| l.cells.iter().filter_map(|c| c.char()).collect::<String>())
        .collect();
    assert!(text.contains("some text"));
    r.check("overwritten");
}

// ---------------------------------------------------------------- the job card

/// With the progress in the card.
fn carded() -> Config {
    let mut cfg = Config::factory();
    cfg.work.at = WorkAt::Right;
    cfg
}

/// A window where `cmd` was just run.
fn working(cfg: Config, cmd: &str, size: (f32, f32), scale: f32) -> Rig {
    let mut cfg = cfg;
    cfg.welcome.style = Greeting::None;
    let mut r = Rig::new(cfg, size.0, size.1, scale);
    let id = r.pane();
    r.a.output(id, format!("\x1b]133;A\x07$ \x1b]133;B\x07{cmd}\r\n\x1b]133;C\x07").as_bytes());
    r.step(0.02);
    r
}

impl Rig {
    /// Lets `t` seconds go by, frame by frame, like the desktop.
    fn wait(&mut self, t: f64) -> usize {
        let (end, mut n) = (self.now + t, 0);
        while self.now < end {
            let next = self.a.next(self.now).unwrap_or(f64::MAX).max(self.now + 1.0 / 60.0);
            if next >= end {
                self.now = end;
                break;
            }
            self.now = next;
            self.a.render(self.now);
            self.a.damage();
            self.cmds.extend(self.a.take());
            n += 1;
        }
        n
    }

    fn say(&mut self, s: &str) {
        let id = self.pane();
        self.a.output(id, s.as_bytes());
    }

    fn card(&self) -> Option<Rect> {
        self.a.card_place(self.pane())
    }

    fn job(&self) -> &work::Job {
        self.a.current().unwrap().job.as_ref().unwrap()
    }
}

const DNF: &str = "[ 3/12] mesa-dri-drivers-0:26.1.2-1.fc 45% |  10.2 MiB/s |  45.1 MiB |  00m05s\r\n";

#[test]
fn job_shows_and_ends() {
    let mut r = working(carded(), "sudo dnf upgrade", (900.0, 560.0), 1.0);
    assert!(r.card().is_none(), "does not show at once: short things do not need it");
    r.say(DNF);
    r.wait(1.5);
    assert!(r.card().is_some(), "did not show");
    // Of the third of twelve, almost half is done: that is a fifth of the total.
    assert_eq!(r.job().part.map(|k| (k * 100.0) as u32), Some(20));
    assert_eq!(r.job().reading.count, Some((3, 12)));
    assert_eq!(r.a.tab_progress(&r.a.tabs[0]), Some(Progress::Percent(20)), "the ring of the tab");
    r.save("job-running");
    r.say("\x1b]133;D;0\x07");
    r.wait(0.5);
    assert!(r.card().is_some(), "the celebration has to show");
    assert_eq!(r.a.tab_progress(&r.a.tabs[0]), None);
    r.save("job-done");
    r.wait(3.5);
    assert!(r.a.current().unwrap().job.is_none(), "it had to go away");
    // And nothing is left moving.
    assert_eq!(r.wait(30.0), 0, "still, it must not draw");
}

/// What the program reports and what it writes add up: the progress of one, the speed of the
/// other.
#[test]
fn job_that_reports_and_writes() {
    let mut r = working(carded(), "sudo dnf upgrade", (900.0, 560.0), 1.0);
    r.say(DNF);
    r.say("\x1b]9;4;1;64\x07");
    r.wait(1.5);
    let j = r.job();
    assert_eq!((j.part, j.reading.count, j.reading.speed.is_some()), (Some(0.64), Some((3, 12)), true));
}

#[test]
fn job_that_fails_or_is_cut() {
    let mut r = working(carded(), "pacman -Syu", (900.0, 560.0), 1.0);
    r.wait(1.5);
    r.say("\x1b]133;D;1\x07");
    r.wait(0.6);
    assert!(r.card().is_some());
    r.save("job-bad");
    r.wait(7.0);
    assert!(r.card().is_none());
    // With Ctrl+C there is nothing to tell.
    let mut r = working(carded(), "wget https://a.b/c.iso", (900.0, 560.0), 1.0);
    r.wait(1.5);
    assert!(r.card().is_some());
    r.say("^C\r\n\x1b]133;D;130\x07");
    r.wait(0.1);
    assert!(r.card().is_none());
    // What finishes right away shows nothing.
    let mut r = working(carded(), "git pull", (900.0, 560.0), 1.0);
    r.wait(0.4);
    r.say("\x1b]133;D;0\x07");
    r.wait(2.0);
    assert!(r.a.current().unwrap().job.is_none());
}

#[test]
fn job_only_when_due() {
    for (cmd, card) in [("ls -la", false), ("vim notes", false), ("sudo apt install vlc", true), ("cargo build", true)]
    {
        let mut r = working(carded(), cmd, (900.0, 560.0), 1.0);
        r.wait(1.5);
        assert_eq!(r.card().is_some(), card, "{cmd}");
    }
    let mut cfg = carded();
    cfg.work.card = false;
    let mut r = working(cfg, "sudo dnf upgrade", (900.0, 560.0), 1.0);
    r.say(DNF);
    r.wait(1.5);
    assert!(r.card().is_none() && r.a.current().unwrap().job.is_none(), "turned off it reads nothing");
    // Without room it does not appear, nor inside a full-screen program.
    let mut r = working(carded(), "sudo dnf upgrade", (240.0, 300.0), 1.0);
    r.wait(1.5);
    assert!(r.card().is_none());
    let mut r = working(carded(), "sudo dnf upgrade", (900.0, 560.0), 1.0);
    r.wait(1.5);
    r.say("\x1b[?1049h");
    r.wait(0.2);
    assert!(r.card().is_none());
    r.say("\x1b[?1049l");
    r.wait(0.2);
    assert!(r.card().is_some());
}

#[test]
fn job_that_only_reports() {
    let mut r = working(carded(), "my-copy big", (900.0, 560.0), 1.0);
    r.wait(1.0);
    assert!(r.card().is_none());
    r.say("\x1b]9;4;1;30\x07");
    r.wait(1.2);
    assert_eq!((r.job().name.as_str(), r.job().part), ("my-copy", Some(0.3)));
    assert!(r.card().is_some());
    // What the program says wins over what is read.
    r.say("99% bla\r\n\x1b]9;4;1;40\x07");
    r.wait(0.5);
    assert_eq!(r.job().part, Some(0.4));
    r.say("\x1b]9;4;0\x07");
    r.wait(0.3);
    assert!(r.card().is_some(), "ends with its celebration");
    r.wait(4.0);
    assert!(r.a.current().unwrap().job.is_none());
}

#[test]
fn job_stays_out_of_the_way() {
    let mut r = working(carded(), "sudo dnf upgrade", (900.0, 560.0), 1.0);
    r.say(DNF);
    r.wait(2.0);
    let c = r.card().unwrap();
    let at = |r: &Rig| {
        let pm = r.a.pixmap().unwrap();
        pm.pixel((c.x + 150.0) as u32, (c.y + 21.0) as u32).unwrap()
    };
    let (full, now) = (at(&r), r.now);
    // With the pointer over it, it turns transparent, and a click goes to the text below.
    r.a.motion(c.x + 60.0, c.y + 60.0, now);
    r.wait(0.6);
    r.save("job-veiled");
    assert_ne!(at(&r), full, "did not move");
    r.click_with(Button::Left, c.x + 60.0, c.y + 60.0);
    assert!(r.card().is_some());
    r.wait(0.3);
    // The cross hides it, and it does not come back until the next job.
    let (x, y) = (c.right() - 20.0, c.y + 20.0);
    r.a.motion(x, y, r.now);
    r.wait(1.2);
    r.save("job-cross");
    r.now += 0.6;
    r.a.press(Button::Left, x, y, r.now);
    r.a.release(Button::Left, x, y, r.now);
    r.wait(0.3);
    assert!(r.card().is_none(), "the cross did not hide it");
    r.say(DNF);
    r.wait(1.0);
    assert!(r.card().is_none());
    assert!(r.a.tab_progress(&r.a.tabs[0]).is_some(), "the ring is still there");
    r.say("\x1b]133;D;0\x07");
    r.wait(0.3);
    assert!(r.a.current().unwrap().job.is_none());
}

#[test]
fn job_in_another_tab() {
    let mut r = working(carded(), "sudo dnf upgrade", (900.0, 560.0), 1.0);
    let id = r.pane();
    r.a.output(id, DNF.as_bytes());
    r.wait(1.5);
    r.a.open_tab("/tmp".into(), Vec::new());
    r.wait(0.5);
    assert!(r.a.card_place(r.pane()).is_none());
    r.a.output(id, b"[ 9/12] other-thing 80% | 1.0 MiB/s | 1.0 MiB | 00m01s\r\n");
    r.wait(1.0);
    assert_eq!(r.a.tab_progress(&r.a.tabs[0]), Some(Progress::Percent(73)));
    r.a.output(id, b"\x1b]133;D;0\x07");
    r.wait(20.0);
    // On coming back you see how it ended.
    r.a.select_tab(0);
    r.wait(0.5);
    assert!(r.a.card_place(id).is_some());
    r.wait(4.0);
    assert!(r.a.current().unwrap().job.is_none());
}

/// Each position, each ending, by day and by night, and with other things in the same corner.
#[test]
fn job_in_its_place() {
    use crate::config::Finish;
    for (i, place) in WorkAt::ALL.iter().copied().filter(|p| *p != WorkAt::Text).enumerate() {
        let mut cfg = carded();
        cfg.work.at = place;
        cfg.work.effect = [Effect::Train, Effect::Cat, Effect::Rocket][i];
        cfg.work.finish = [Finish::Check, Finish::None, Finish::Confetti][i];
        cfg.general.theme_mode = if i == 1 { ThemeMode::Light } else { ThemeMode::Dark };
        let mut r = working(cfg, "flatpak update", (700.0, 400.0), 1.25);
        let id = r.pane();
        for l in 0..60 {
            r.a.output(
                id,
                format!("row {l} with quite a lot of text so that what the card on top covers shows\r\n").as_bytes(),
            );
        }
        r.say(DNF);
        r.wait(1.8);
        let c = r.card().unwrap();
        let pane = r.a.current().unwrap().rect;
        assert!(c.x >= pane.x && c.right() <= pane.right() && c.y >= pane.y && c.bottom() <= pane.bottom());
        r.save(&format!("job-place-{i}"));
        // With the search open and scrolled up, nothing overlaps.
        r.a.act(Action::Find);
        let (ch, now) = (r.a.metrics().h, r.now);
        r.a.current_mut().unwrap().scroll(ch as f32 * 9.0, ch, false, now);
        r.wait(0.5);
        let c = r.card().unwrap();
        let clear = |s: &(Rect, input::Spot)| s.1 == input::Spot::HideJob(id) || !s.0.intersects(&c);
        let inside: Vec<_> = r.a.buttons.iter().filter(|b| !clear(b)).collect();
        assert!(inside.is_empty(), "{place:?}: overlaps {inside:?}");
        r.save(&format!("job-place-{i}-full"));
    }
}

/// Without animations: it appears, says the same and hardly draws.
#[test]
fn job_still() {
    let mut cfg = carded();
    cfg.general.animations = false;
    let mut r = working(cfg, "sudo dnf upgrade", (900.0, 560.0), 1.0);
    r.say(DNF);
    r.wait(2.0);
    assert!(r.card().is_some());
    let n = r.wait(10.0);
    assert!(n <= 24, "{n} frames in 10 seconds without animations");
}

/// The progress card, in every language and at every moment.
#[test]
fn job_in_every_language() {
    let dir = std::env::var("TERMKYN_SHOTS").ok();
    let cmds = [
        "sudo dnf upgrade",
        "sudo dnf install vlc",
        "sudo dnf remove vlc",
        "wget https://a.b/c.iso",
        "scp a b:",
        "rsync -a a b",
        "cargo build",
        "docker pull debian",
    ];
    crate::i18n::tests::each_language(|c| {
        for cmd in cmds {
            let mut r = working(carded(), cmd, (700.0, 420.0), 1.0);
            let mut see = |r: &mut Rig, what: &str| {
                r.wait(1.6);
                assert!(r.card().is_some(), "{cmd}: {what}");
                c.frame(&format!("{cmd}, {what}"), || {
                    r.a.dirty.everything();
                    r.a.render(r.now);
                });
                if dir.is_some() && cmd.contains("upgrade") {
                    r.save(&format!("card-{}-{what}", crate::i18n::tr("Done")));
                }
            };
            see(&mut r, "no data");
            r.say("\x1b]9;4;1;37\x07");
            see(&mut r, "halfway");
            r.say("[101/312] mesa-dri-drivers-0:26.1.2-1.fc 45% | 110.2 MiB/s |  45.1 MiB |  12m05s\r\n");
            see(&mut r, "with all the data");
            r.say("Is this ok [y/N]: ");
            see(&mut r, "question");
            // The clock jumps: frame by frame adds nothing.
            r.now += 75.0;
            r.step(0.02);
            r.say("\x1b]133;D;0\x07");
            see(&mut r, "finished");
            let mut r = working(carded(), cmd, (700.0, 420.0), 1.0);
            r.wait(1.0);
            r.now += 82.0;
            r.step(0.02);
            r.say("\x1b]133;D;101\x07");
            see(&mut r, "failed");
        }
    });
}

// ---------------------------------------------------------------- progress inside the text

impl Rig {
    /// What is being animated: screen row, columns and whether it is a bar.
    fn alive(&self) -> Vec<(usize, usize, usize, bool)> {
        let p = self.a.current().unwrap();
        let top = p.term.grid.top();
        let art = |s: &crate::view::Shine| matches!(s.fill, crate::view::Fill::Art { .. });
        p.live.shines.iter().map(|s| (s.line - top, s.from, s.to, art(s))).collect()
    }

    /// The pixels of some cells.
    fn cells(&self, y: usize, xs: std::ops::Range<usize>) -> Vec<u8> {
        let (t, m) = (self.a.current().unwrap().text, self.a.metrics());
        let pm = self.a.pixmap().unwrap();
        let (x0, x1) = (t.x0 as usize + xs.start * m.w, t.x0 as usize + xs.end * m.w);
        let y0 = t.y0 as usize + y * m.h;
        (y0..y0 + m.h).flat_map(|y| pm.data()[(y * pm.width() as usize + x0) * 4..][..(x1 - x0) * 4].to_vec()).collect()
    }
}

/// Each program the way it really writes: the animation goes in the cells of its bar, follows
/// the progress, and at the end the text it wrote remains.
#[test]
fn letters_in_the_bar_of_each_program() {
    // How it writes `k` out of 100, and in which columns the bar is.
    type Write = fn(usize) -> String;
    let cases: [(&str, &str, Write, (usize, usize)); 6] = [
        (
            "wget",
            "wget https://a.b/disco.iso",
            |k| {
                let n = k * 20 / 100;
                format!("\rdisco.iso  {k:3}%[{}>{}] {k}.0M  10,2MB/s    eta 12s", "=".repeat(n), " ".repeat(20 - n))
            },
            (16, 37),
        ),
        (
            "curl",
            "curl -# -O https://a.b/x",
            |k| {
                let n = k * 70 / 100;
                format!("\r{}{} {:5.1}%", "#".repeat(n), " ".repeat(70 - n), k as f32)
            },
            (0, 70),
        ),
        (
            "pip",
            "pip install numpy",
            |k| {
                let n = k * 40 / 100;
                format!("\r   \x1b[35m{}\x1b[90m{}\x1b[0m {k}.0/100.0 MB 10.2 MB/s", "━".repeat(n), "━".repeat(40 - n))
            },
            (3, 43),
        ),
        (
            "apt",
            "sudo apt upgrade",
            |k| {
                let n = k * 30 / 100;
                format!("\rProgress: [{k:3}%] [{}{}]", "#".repeat(n), ".".repeat(30 - n))
            },
            (18, 48),
        ),
        (
            "cargo",
            "cargo build",
            |k| {
                let n = k * 20 / 100;
                format!("\r    Building [{}>{}] {k}/100: foo", "=".repeat(n), " ".repeat(20 - n))
            },
            (14, 35),
        ),
        // This one is not known by name: it is enough that its bar advances.
        (
            "tqdm",
            "python train.py",
            |k| {
                let n = k * 10 / 100;
                format!("\r{k:3}%|{}▌{}| {k}/100 [00:05<00:06,  8.97it/s]", "█".repeat(n), " ".repeat(9 - n.min(9)))
            },
            (5, 15),
        ),
    ];
    for (name, cmd, write, (from, to)) in cases {
        let mut r = working(Config::factory(), cmd, (900.0, 560.0), 1.0);
        for k in [3, 8, 14, 20, 26] {
            r.say(&write(k));
            r.wait(0.25);
        }
        assert_eq!(r.alive(), [(1, from, to, true)], "{name}");
        r.save(&format!("letters-{name}"));
        // The bar moves on its own and with the progress too; what is next to it is not touched.
        let bar = r.cells(1, from..to);
        r.wait(0.2);
        assert_ne!(r.cells(1, from..to), bar, "{name}: still");
        for k in [40, 60, 80] {
            r.say(&write(k));
            r.wait(0.25);
        }
        let shown = r.cells(1, 0..to + 4);
        let id = r.pane();
        r.a.panes.get_mut(&id).unwrap().live = crate::app::live::Live::default();
        r.a.dirty.text = true;
        r.a.cfg.work.card = false;
        r.step(0.0);
        let text = r.cells(1, 0..to + 4);
        let w = r.a.metrics().w * 4;
        let row = (to + 4) * w;
        for (x, (a, b)) in shown.iter().zip(&text).enumerate() {
            let col = x % row / w;
            assert!((from..to).contains(&col) || a == b, "{name}: column {col} changed, outside the bar");
        }
        r.a.cfg.work.card = true;
        // It ends: it shows complete for a moment and then the usual text remains.
        r.say(&write(82));
        r.wait(0.3);
        r.say(&write(90));
        r.wait(0.3);
        r.say(&write(99));
        r.wait(0.3);
        r.say("\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07");
        r.wait(0.4);
        assert_eq!(r.alive().len(), 1, "{name}: the end has to show");
        r.save(&format!("letters-{name}-done"));
        r.wait(4.0);
        assert!(r.alive().is_empty(), "{name}: still animated");
        let end = r.cells(1, 0..to + 4);
        r.a.dirty.everything();
        r.a.cfg.work.card = false;
        r.step(0.0);
        assert!(end == r.cells(1, 0..to + 4), "{name}: the text did not come back");
        r.a.cfg.work.card = true;
        r.wait(0.5);
        assert_eq!(r.wait(30.0), 0, "{name}: still, it must not draw");
    }
}

/// The ones that only write a percentage: the letters fill up.
#[test]
fn letters_that_fill() {
    let mut r = working(Config::factory(), "git clone https://a.b/c.git", (900.0, 560.0), 1.0);
    r.say("Cloning into 'c'...\r\n");
    for k in [5, 20, 35, 50] {
        r.say(&format!("\rReceiving objects: {k:3}% ({k}/100), 10.20 MiB | 5.10 MiB/s"));
        r.wait(0.4);
    }
    let [(y, 0, to, false)] = r.alive()[..] else { panic!("{:?}", r.alive()) };
    assert_eq!((y, to), (2, 56));
    r.save("letters-git");
    // Up to the middle it changed color; from there on, same as ever.
    let (left, right) = (r.cells(2, 0..20), r.cells(2, 34..to));
    r.a.cfg.work.card = false;
    r.a.dirty.text = true;
    r.step(0.0);
    assert!(left != r.cells(2, 0..20) && right == r.cells(2, 34..to));
    // Copying takes the program's text.
    let p = r.a.current().unwrap();
    let l = p.term.grid.top() + 2;
    assert!(p.term.text(l, 0, l, 57).starts_with("Receiving objects:  50% (50/100)"));
}

/// curl without options writes a table of numbers, with no bar or “%”: it fills up too.
#[test]
fn letters_in_the_curl_table() {
    let mut r = working(Config::factory(), "curl -O https://a.b/c.iso", (900.0, 560.0), 1.0);
    r.say("  % Total    % Received % Xferd  Average Speed   Time    Time    Time   Current\r\n");
    r.say("                                 Dload  Upload  Total   Spent   Left   Speed\r\n");
    r.say("  0      0   0      0   0      0      0      0                              0");
    r.wait(1.5);
    for k in [10, 20, 30, 40, 50] {
        r.say(&format!("\r {k}  2.86M  {k}  1.31M   0      0  1.30M      0   00:02   00:01   00:01  1.30M"));
        r.wait(0.4);
    }
    assert_eq!(r.alive(), [(3, 1, 77, false)]);
    r.save("letters-curl-table");
}

/// apt keeps the bar fixed on the last row and the rest scrolls above: it is always the same
/// one.
#[test]
fn letters_in_the_fixed_apt_bar() {
    let mut r = working(Config::factory(), "sudo apt upgrade", (900.0, 560.0), 1.0);
    let rows = r.a.current().unwrap().term.rows();
    // What apt does: it reserves the last row and writes there without moving the cursor.
    r.say(&format!("\r\n\x1b7\x1b[1;{}r\x1b8\x1b[1A", rows - 1));
    let mut n = 0;
    for step in 1..60 {
        for _ in 0..3 {
            n += 1;
            r.say(&format!("Unpacking package-{n} (1.2.3-{n}) ...\r\n"));
        }
        let k = step * 100 / 60;
        let full = k * 40 / 100;
        let bar = format!("{}{}", "#".repeat(full), ".".repeat(40 - full));
        r.say(&format!("\x1b7\x1b[{rows};0f\x1b[42m\x1b[30mProgress: [{k:3}%]\x1b[49m\x1b[39m [{bar}] \x1b8"));
        r.wait(0.1);
        if step > 6 {
            assert_eq!(r.alive(), [(rows - 1, 18, 58, true)], "step {step}");
            let crate::view::Fill::Art { show, .. } = r.a.current().unwrap().live.shines[0].fill else { panic!() };
            assert_eq!(show, 1.0, "step {step}: started over");
        }
    }
    r.save("letters-apt-fixed");
}

/// docker and company: several bars in place, going up and down with the cursor.
#[test]
fn letters_in_docker() {
    let mut r = working(Config::factory(), "docker pull debian", (900.0, 560.0), 1.0);
    let row = |id: &str, k: usize| {
        let n = k * 30 / 100;
        let bar = format!("{}>{}", "=".repeat(n), " ".repeat(30 - n));
        format!("\x1b[2K\r{id}: Downloading [{bar}]  {k}MB/100MB\r\n")
    };
    r.say("Using default tag: latest\r\n");
    r.say(&format!("{}{}{}", row("a1b2c3d4e5f6", 0), row("b1b2c3d4e5f6", 0), row("c1b2c3d4e5f6", 0)));
    for k in 1..20 {
        let i = k % 3;
        let id = ["a1b2c3d4e5f6", "b1b2c3d4e5f6", "c1b2c3d4e5f6"][i];
        r.say(&format!("\x1b[{}A{}\x1b[{}B", 3 - i, row(id, k * 4), 2 - i).replace("\x1b[0B", ""));
        r.wait(0.1);
    }
    let rows: Vec<_> = r.alive().iter().map(|a| (a.0, a.3)).collect();
    assert_eq!(rows, [(2, true), (3, true), (4, true)]);
    r.save("letters-docker");
}

/// Several rows at once (dnf5), and the ones that write a new row per step (cmake).
#[test]
fn letters_on_several_rows() {
    let mut r = working(Config::factory(), "sudo dnf upgrade", (900.0, 560.0), 1.0);
    let row = |n: usize, k: usize| {
        format!("[{n}/2] package-{n}.x86_64            {k:3}% | 10.2 MiB/s | 45.1 MiB | 00m05s\r\n")
    };
    r.say(&format!("{}{}", row(1, 2), row(2, 1)));
    for k in [10, 20, 30, 40] {
        r.say(&format!("\x1b[2A{}{}", row(1, k * 2), row(2, k)));
        r.wait(0.3);
    }
    let rows: Vec<usize> = r.alive().iter().map(|a| a.0).collect();
    assert_eq!(rows, [1, 2]);
    r.save("letters-dnf");
    // The first one gets there: it plays its ending and the other goes on.
    r.say(&format!("\x1b[2A{}{}", row(1, 100), row(2, 60)));
    r.wait(2.0);
    assert_eq!(r.alive().iter().map(|a| a.0).collect::<Vec<_>>(), [2]);

    let mut r = working(Config::factory(), "cmake --build build", (900.0, 560.0), 1.0);
    for k in 1..60 {
        r.say(&format!("[{k:3}%] Building CXX object src/file-{k}.cc.o\r\n"));
        r.wait(0.06);
        assert!(r.alive().len() <= 1, "{k}: {:?}", r.alive());
    }
    assert_eq!(r.alive().len(), 1, "only the last row");
}

/// While it is not known how much is left, a light runs over the last thing it wrote.
#[test]
fn letters_without_a_percentage() {
    let mut r = working(Config::factory(), "npm install", (900.0, 560.0), 1.0);
    r.say("Resolving dependencies\r\n");
    r.wait(0.5);
    assert!(r.alive().is_empty(), "short things do not need it");
    r.wait(1.0);
    assert_eq!(r.alive(), [(1, 0, 22, false)]);
    r.save("letters-waiting");
    // If it asks something it does not distract.
    r.say("Is this ok [y/N]: ");
    r.wait(0.5);
    assert!(r.alive().is_empty());
}

/// What is not progress stays as it is.
#[test]
fn letters_left_alone() {
    let bar = "[##########----------]  50% 10 MB/s\r\n";
    let still = |cmd: &str, says: &[&str]| {
        let mut r = working(Config::factory(), cmd, (900.0, 560.0), 1.0);
        for s in says {
            r.say(s);
            r.wait(0.3);
            assert!(r.alive().is_empty(), "{cmd}: {s:?}");
        }
        r
    };
    // Showing an old log is not downloading anything, and neither is a clock with percentages.
    still("cat log.txt", &[bar, bar, bar]);
    still("python x.py", &["\rcpu 10%", "\rcpu 40%", "\rcpu 70%", "\rcpu 90%"]);
    still("ls", &["[a/b] 10%\r\n", "━━━━━━━━━━━━━━━━━━━━\r\n"]);
    // A full-screen program draws itself.
    let grow =
        ["\x1b[?1049h\x1b[H[##------]  20%", "\x1b[H[###-----]  35%", "\x1b[H[####----]  50%", "\x1b[H[#####---]  65%"];
    still("htop", &grow);
    // Nor when typing on the command line.
    let mut r = working(Config::factory(), "ls", (900.0, 560.0), 1.0);
    r.say("\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07");
    for k in 1..8 {
        r.say(&format!("\r$ [{}{}] {k}0%", "#".repeat(k), "-".repeat(10 - k)));
        r.wait(0.2);
        assert!(r.alive().is_empty());
    }
    // Off, nothing.
    let mut cfg = Config::factory();
    cfg.work.card = false;
    let mut r = working(cfg, "wget https://a.b/c", (900.0, 560.0), 1.0);
    for k in 1..8 {
        r.say(&format!("\rc [{}{}] {k}0%", "#".repeat(k), "-".repeat(10 - k)));
        r.wait(0.2);
        assert!(r.alive().is_empty());
    }
}

/// If it fails it turns red and goes away; if cut with Ctrl+C, the text comes back right away.
#[test]
fn letters_that_fail() {
    let go = |code: &str| {
        let mut r = working(Config::factory(), "wget https://a.b/c", (900.0, 560.0), 1.0);
        for k in 1..6 {
            r.say(&format!("\rc [{}{}] {k}0%", "#".repeat(k * 2), "-".repeat(20 - k * 2)));
            r.wait(0.25);
        }
        assert_eq!(r.alive().len(), 1);
        r.say(&format!("\r\n\x1b]133;D;{code}\x07"));
        r.wait(0.5);
        r
    };
    let mut r = go("4");
    assert_eq!(r.alive().len(), 1);
    r.save("letters-bad");
    r.wait(2.0);
    assert!(r.alive().is_empty());
    assert!(go("130").alive().is_empty());
}

/// What is selected with the mouse, what is searched, the alternate screen and resizing.
#[test]
fn letters_and_everything_else() {
    let mut r = working(Config::factory(), "wget https://a.b/c", (900.0, 560.0), 1.0);
    let write = |k: usize| format!("\rc  [{}{}] {k}0%", "#".repeat(k * 2), "-".repeat(20 - k * 2));
    for k in 1..5 {
        r.say(&write(k));
        r.wait(0.25);
    }
    let art = r.cells(1, 4..24);
    // With the row selected you see what is about to be copied.
    let p = r.a.current_mut().unwrap();
    let l = p.term.grid.top() + 1;
    p.selection = Some(Selection::new(&p.term, termkyn_vt::select::SelectMode::Line, (l, 0)));
    r.a.dirty.text = true;
    r.wait(0.1);
    let a = r.cells(1, 4..24);
    r.wait(0.3);
    assert!(a != art && a == r.cells(1, 4..24), "selected, it is not animated");
    r.a.current_mut().unwrap().selection = None;
    r.a.dirty.text = true;
    r.wait(0.1);
    // When the width changes it stays in its place.
    r.a.resize(700.0, 420.0, 1.0);
    r.step(0.02);
    r.say(&write(6));
    r.wait(0.3);
    assert_eq!(r.alive(), [(1, 4, 24, true)]);
    // Scrolled up, where it is not visible, it costs nothing.
    for i in 0..60 {
        r.say(&format!("\r\nrow {i}"));
    }
    r.say("\r\n");
    r.wait(0.5);
    r.say(&write(7));
    r.wait(0.3);
    let (ch, now) = (r.a.metrics().h, r.now);
    r.a.current_mut().unwrap().scroll(ch as f32 * 40.0, ch, false, now);
    r.wait(2.5);
    assert!(r.wait(5.0) <= 2, "what is out of sight is not drawn");
    r.check("letters");
}

/// The “you are on another machine” line comes and goes with the report, without waiting for
/// anything else.
#[test]
fn the_line_of_another_host() {
    let mut r = Rig::new(Config::factory(), 620.0, 380.0, 1.0);
    r.feed("$ ");
    let id = r.pane();
    let ssh = Proc { name: "ssh".into(), remote: Some("me@faraway".into()), ..Proc::default() };
    for p in [ssh, Proc::default(), Proc { root: true, ..Proc::default() }, Proc::default()] {
        r.a.set_proc(id, p);
        r.settle();
        r.check("the line");
    }
}

/// What the mouse leaves selected in a menu or in the palette is a single row, whichever way it
/// goes.
#[test]
fn a_single_row_selected() {
    for keys in ["", "ctrl+shift+p"] {
        let mut r = Rig::new(Config::factory(), 620.0, 480.0, 1.0);
        r.feed("$ ");
        if keys.is_empty() {
            let (x, y) = r.cell(2, 0);
            r.a.press(Button::Right, x, y, r.now);
            r.a.release(Button::Right, x, y, r.now);
        } else {
            r.key(keys);
        }
        r.settle();
        for y in [130.0, 210.0, 330.0, 170.0, 100.0, 260.0] {
            r.a.motion(200.0, y, r.now);
            r.step(0.02);
            r.check(&format!("{keys} at {y}"));
        }
    }
}

/// The name of a tab that is not being viewed changes right away.
#[test]
fn the_name_of_another_tab() {
    let mut r = Rig::new(Config::factory(), 620.0, 380.0, 1.0);
    r.feed("$ ");
    let first = r.pane();
    r.key("ctrl+shift+t");
    r.feed("$ ");
    r.settle();
    r.a.output(first, b"\x1b]133;A\x07$ \x1b]133;B\x07vim\r\n\x1b]133;C\x07\x1b]0;other name\x07");
    r.settle();
    assert_eq!(r.a.tab_title(0), "vim");
    // In full screen what counts is the title the program set itself, which had already arrived.
    r.a.output(first, b"\x1b[?1049h");
    r.settle();
    assert_eq!(r.a.tab_title(0), "other name");
    r.check("the name");
}

/// Pressing the scrollbar shows without having to move it.
#[test]
fn the_bar_pressed() {
    let mut r = Rig::new(Config::factory(), 620.0, 380.0, 1.0);
    for i in 0..90 {
        r.say(&format!("row {i}\r\n"));
    }
    r.wait(0.5);
    let t = r.a.thumb(r.pane()).unwrap();
    r.a.motion(t.cx(), t.cy(), r.now);
    r.settle();
    r.a.press(Button::Left, t.cx(), t.cy(), r.now);
    r.step(0.02);
    r.check("pressed");
    r.a.release(Button::Left, t.cx(), t.cy(), r.now);
    r.step(0.02);
    r.check("released");
}

/// Scrolling up the history after changing the window width, with long lines that were
/// reflowed: what you see is what is there, not what was.
#[test]
fn scrolling_up_after_a_width_change() {
    let mut cfg = Config::factory();
    // Each row ends up right where another one was.
    cfg.r#use.smooth_scroll = false;
    let mut r = Rig::new(cfg, 620.0, 380.0, 1.0);
    for i in 0..60 {
        r.say(&format!("{i} {}\r\n", format!("word{i} ").repeat(20)));
    }
    r.a.resize(500.0, 380.0, 1.0);
    r.settle();
    r.check("narrow");
    r.a.motion(200.0, 200.0, r.now);
    for _ in 0..12 {
        let was = r.a.current().unwrap().term.view;
        r.a.wheel(0.0, 3.0, false, r.now);
        r.settle();
        assert!(r.a.current().unwrap().term.view > was);
        r.check("going up");
    }
}

/// A menu or a notice that appears gets to show whole even if a frame is late.
#[test]
fn the_last_frame_comes_late() {
    for what in ["the menu", "the palette", "the name"] {
        let mut r = Rig::new(Config::factory(), 620.0, 480.0, 1.0);
        r.feed("$ ");
        let (x, y) = r.cell(2, 0);
        match what {
            "the menu" => r.a.press(Button::Right, x, y, r.now),
            "the palette" => _ = r.a.act(Action::Palette),
            _ => _ = r.a.act(Action::RenameTab),
        }
        assert!(r.a.modal.is_some(), "{what}");
        r.step(0.03);
        r.now += 0.4;
        assert!(r.a.next(r.now).is_some_and(|t| t <= r.now), "{what}: does not ask for the missing frame");
        r.a.render(r.now);
        r.check(what);
        r.settle();
    }
}

/// If the desktop takes the mouse away halfway through a drag, nothing is left grabbed.
#[test]
fn a_drag_is_cut_short() {
    let mut r = Rig::new(Config::factory(), 620.0, 380.0, 1.0);
    r.feed("red tan blue yellow\r\n");
    let id = r.pane();
    let ((x, y), (to, _)) = (r.cell(0, 0), r.cell(7, 0));
    r.a.press(Button::Left, x, y, r.now);
    r.a.motion(to, y, r.now);
    r.step(0.02);
    r.cmds.clear();
    r.a.leave(r.now);
    r.settle();
    let copied = r.cmds.iter().any(|c| matches!(c, Cmd::Copy { text, primary: true } if text.contains("tan")));
    assert!(copied, "the selection is copied the same: {:?}", r.cmds);
    let was = r.a.panes[&id].selection;
    r.a.motion(x + 300.0, y + 60.0, r.now);
    r.settle();
    assert!(was == r.a.panes[&id].selection, "kept selecting with nothing pressed");
    // The program tracking the mouse is told that it was released.
    r.feed("\x1b[?1002h\x1b[?1006h");
    r.a.press(Button::Left, x, y, r.now);
    r.settle();
    r.cmds.clear();
    r.a.leave(r.now);
    r.settle();
    let up = r.cmds.iter().any(|c| matches!(c, Cmd::Write(_, b) if b.starts_with(b"\x1b[<0;") && b.ends_with(b"m")));
    assert!(up, "{:?}", r.cmds);
    // A pressed button is neither left sunk nor carried out.
    let (tabs, plus) = (r.a.tabs.len(), r.a.buttons.iter().find(|b| b.1 == input::Spot::NewTab).unwrap().0);
    r.a.press(Button::Left, plus.cx(), plus.cy(), r.now);
    r.step(0.02);
    r.a.leave(r.now);
    r.settle();
    r.check("the button");
    assert!(r.a.pressed.is_none() && r.a.tabs.len() == tabs);
}

/// When scrolled up, output that keeps coming shrinks the bar even if the text does not change.
#[test]
fn the_bar_while_more_arrives() {
    let mut cfg = Config::factory();
    cfg.r#use.scrollbar = crate::config::SideBar::Always;
    let mut r = Rig::new(cfg, 620.0, 380.0, 1.0);
    for i in 0..60 {
        r.say(&format!("row {i}\r\n"));
    }
    r.key("shift+home");
    r.wait(3.0);
    r.say("other\r\n");
    r.step(0.02);
    r.check("the bar");
}

/// In an extremely narrow pane the search box still fits in the window, with room to type.
#[test]
fn find_in_a_narrow_pane() {
    for (w, side) in [(620.0, 0.92), (620.0, 0.08), (300.0, 0.5)] {
        let mut r = Rig::new(Config::factory(), w, 380.0, 1.0);
        r.feed("red tan blue red\r\n");
        r.key("ctrl+shift+d");
        if let Some(k) = r.a.tabs[0].root.ratio_at(&[]) {
            *k = side;
        }
        r.a.dirty.layout = true;
        r.a.dirty.everything();
        if side < 0.5 {
            r.a.motion(20.0, 200.0, r.now);
            r.a.press(Button::Left, 20.0, 200.0, r.now);
            r.a.release(Button::Left, 20.0, 200.0, r.now);
        }
        r.settle();
        r.key("ctrl+shift+f");
        r.settle();
        let body = r.a.body();
        let find = [input::Spot::Panel, input::Spot::FindPrev, input::Spot::FindClose];
        for (b, s) in r.a.buttons.iter().filter(|b| find.contains(&b.1)) {
            assert!(b.x >= body.x && b.right() <= body.right(), "{s:?} sticks out: {b:?} of {body:?}");
        }
        let at = |s: input::Spot| r.a.buttons.iter().find(|b| b.1 == s).unwrap().0;
        assert!(at(input::Spot::FindPrev).x - at(input::Spot::Panel).x > 120.0);
        r.check("find");
    }
}

/// While the program is halfway through a frame the previous one is shown, even if something
/// passes over it.
#[test]
fn in_the_middle_of_a_frame() {
    let mut r = Rig::new(Config::factory(), 620.0, 380.0, 1.0);
    r.feed("\x1b[2J\x1b[Hred tan blue\r\nyellow green\r\n");
    let before = r.cells(0, 0..20);
    r.say("\x1b[?2026h\x1b[2J\x1b[Hsome text");
    r.step(0.01);
    assert!(before == r.cells(0, 0..20), "it showed half drawn");
    // A menu is opened, and closed: there have to be letters underneath.
    let blank = r.cells(12, 0..20);
    let (x, y) = r.cell(2, 0);
    r.a.press(Button::Right, x, y, r.now);
    r.a.release(Button::Right, x, y, r.now);
    r.step(0.02);
    r.key("escape");
    let id = r.pane();
    if r.a.panes[&id].term.sync.is_some() {
        assert!(r.cells(0, 0..20) != blank, "a gap was left");
    }
    r.say("\x1b[?2026l");
    r.step(0.02);
    r.check("at the end");
}

/// Going straight to the very first row also brings up the button to go back to the end.
#[test]
fn at_the_very_top() {
    let mut r = Rig::new(Config::factory(), 620.0, 380.0, 1.0);
    for i in 0..60 {
        r.say(&format!("row {i}\r\n"));
    }
    r.wait(0.5);
    let id = r.pane();
    let t = r.a.thumb(id).unwrap();
    r.a.press(Button::Left, t.cx(), t.cy(), r.now);
    r.step(0.02);
    r.a.motion(t.cx(), 0.0, r.now);
    r.step(0.02);
    assert_eq!(r.a.panes[&id].term.view_top(), 0);
    assert!(r.a.buttons.iter().any(|b| b.1 == input::Spot::ToBottom(id)));
    r.check("at the very top");
}

/// The scrollbar that fades out on its own is erased completely, even if a frame arrives late.
#[test]
fn the_bar_leaves_no_shadow() {
    for late in [0.0, 0.7] {
        let mut r = Rig::new(Config::factory(), 700.0, 420.0, 1.0);
        for i in 0..80 {
            r.say(&format!("row {i}\r\n"));
        }
        r.wait(1.0);
        r.a.motion(300.0, 200.0, r.now);
        r.a.wheel(0.0, 3.0, false, r.now);
        r.wait(1.45);
        r.now += late;
        r.wait(2.0);
        assert!(r.a.current().unwrap().term.view > 0);
        r.check("the bar turned off");
        r.wait(0.1);
        assert_eq!(r.wait(5.0), 0, "turned off it must not draw");
    }
}

/// Without animations it shows how far along it is and stays still. And at various scales, by
/// day and by night.
#[test]
fn letters_still_and_scaled() {
    let write = |k: usize| format!("\rc  [{}{}] {k}0%  10 MB/s", "#".repeat(k * 2), "-".repeat(20 - k * 2));
    let mut cfg = Config::factory();
    cfg.general.animations = false;
    let mut r = working(cfg, "wget https://a.b/c", (900.0, 560.0), 1.0);
    for k in 1..5 {
        r.say(&write(k));
        r.wait(0.25);
    }
    assert_eq!(r.alive(), [(1, 4, 24, true)]);
    assert!(r.wait(5.0) <= 3);
    for (i, scale) in [1.0, 1.25, 1.5, 2.0].into_iter().enumerate() {
        for e in Effect::ALL.iter().copied() {
            let mut cfg = Config::factory();
            cfg.work.effect = e;
            cfg.general.theme_mode = if i % 2 == 1 { ThemeMode::Light } else { ThemeMode::Dark };
            // The letters of the bar do not show underneath: with others, the drawing is the same.
            let [bar, other] = [('#', '-'), ('=', ' ')].map(|(on, off)| {
                let mut r = working(cfg.clone(), "wget https://a.b/c", (560.0, 200.0), scale);
                for k in 1..7 {
                    r.say(&write(k).replace('#', &on.to_string()).replace('-', &off.to_string()));
                    r.wait(0.2);
                }
                assert_eq!(r.alive(), [(1, 4, 24, true)], "{e:?}");
                r.save(&format!("letters-{e:?}-{scale}"));
                r.cells(1, 3..25)
            });
            assert!(bar == other, "{e:?}: the letters below show");
        }
    }
}

/// The welcome, in every language and at three widths: nothing cut off or overlapping.
#[test]
fn welcome_in_every_language() {
    crate::i18n::tests::each_language(|c| {
        for style in Greeting::ALL.iter().filter(|s| **s != Greeting::None) {
            for w in [900.0, 640.0, 560.0] {
                for hour in [8, 16, 22] {
                    let mut cfg = Config::factory();
                    cfg.welcome.style = *style;
                    let mut r = greeted(cfg, (w, 560.0), 1.0);
                    r.a.hour = Some(hour);
                    r.settle();
                    r.wait(2.0);
                    c.frame(&format!("{style:?}, {w}, {hour} h"), || {
                        r.a.dirty.everything();
                        r.a.render(r.now);
                    });
                }
            }
        }
    });
}

// ------------------------------------------------------------ while typing

use crate::config::{Mask, MaskColor};
use crate::mask;

const AT_PROMPT: &str = "\x1b]133;A\x07$ \x1b]133;B\x07";

/// A window with suggestions, and a shell waiting for a command.
fn typing(cfg: impl FnOnce(&mut Config)) -> Rig {
    let mut c = Config::factory();
    c.general.animations = false;
    c.welcome.style = Greeting::None;
    cfg(&mut c);
    let mut r = Rig::new(c, 700.0, 400.0, 1.0);
    r.feed(&format!("\x1b]7;file:///home/web\x07{AT_PROMPT}"));
    let programs = ["cargo", "git", "ls", "vim"].map(String::from).to_vec();
    r.a.set_shelf(Arc::new(Shelf { history: vec!["git push origin main".into()], programs: programs.into() }));
    r.settle();
    r.cmds.clear();
    r
}

fn ghost(r: &mut Rig) -> String {
    r.settle();
    r.a.ghost.as_ref().map(|g| g.shown.clone()).unwrap_or_default()
}

#[test]
fn suggestion_shows_and_is_accepted() {
    let mut r = typing(|_| {});
    assert_eq!(ghost(&mut r), "");
    r.feed("git pu");
    assert_eq!(ghost(&mut r), "sh origin main");
    // The history is requested only once.
    assert_eq!(r.cmds.iter().filter(|c| **c == Cmd::Shelf).count(), 1);
    r.check("with a suggestion");
    // It shows on the screen, and is not part of the text.
    let with = r.a.pixmap().unwrap().data().to_vec();
    r.key("escape");
    assert_eq!((r.written().as_str(), ghost(&mut r).as_str()), ("\x1b", ""));
    assert!(with != r.a.pixmap().unwrap().data());
    assert_eq!(r.a.current().unwrap().term.text(0, 0, 0, 40).trim_end(), "$ git pu");
    // Without a suggestion, the arrow is the usual one. It comes back when typing goes on.
    r.key("right");
    assert_eq!(r.written(), "\x1b[C");
    r.feed("s");
    assert_eq!(ghost(&mut r), "h origin main");
    // One word at a time, and whole.
    r.key("ctrl+right");
    assert_eq!(r.written(), "h");
    r.feed("h");
    assert_eq!(ghost(&mut r), " origin main");
    // What the shell already wrote and has not been drawn yet counts too.
    let id = r.pane();
    r.a.output(id, b" ");
    r.key("right");
    assert_eq!(r.written(), "\x1b[C");
    assert_eq!(ghost(&mut r), "origin main");
    r.key("end");
    assert_eq!(r.written(), "origin main");
}

#[test]
fn tab_accepts_the_suggestion() {
    let mut r = typing(|_| {});
    r.feed("git pu");
    assert_eq!(ghost(&mut r), "sh origin main");
    r.key("tab");
    assert_eq!(r.written(), "sh origin main");
    // With nothing left to suggest it is the usual one, and so is the one that follows even if
    // something shows up: the shell may be about to show its list.
    r.feed("sh origin main");
    assert_eq!(ghost(&mut r), "");
    r.key("tab");
    assert_eq!(r.written(), "\t");
    r.feed("\r\x1b[2C\x1b[Kgit pu");
    assert_eq!(ghost(&mut r), "sh origin main");
    r.key("tab");
    assert_eq!(r.written(), "\t");
    // Typing goes on: it accepts again. After Escape it is the shell's.
    r.key("s");
    r.feed("s");
    assert_eq!((r.written().as_str(), ghost(&mut r).as_str()), ("s", "h origin main"));
    r.key("escape");
    assert_eq!((r.written().as_str(), ghost(&mut r).as_str()), ("\x1b", ""));
    r.key("tab");
    assert_eq!(r.written(), "\t");
    r.key("h");
    r.feed("h");
    assert_eq!((r.written().as_str(), ghost(&mut r).as_str()), ("h", " origin main"));
    // With Shift it is another key.
    r.key("shift+tab");
    assert_eq!(r.written(), "\x1b[Z");
    r.key("left");
    r.written();
    r.key("tab");
    assert_eq!(r.written(), " origin main");
    // And it can be left to the shell.
    let mut r = typing(|c| c.typing.tab = false);
    r.feed("git pu");
    assert_eq!(ghost(&mut r), "sh origin main");
    r.key("tab");
    assert_eq!(r.written(), "\t");
    r.key("right");
    assert_eq!(r.written(), "sh origin main");
}

/// Dragging the border: what is being typed never disappears, not even for a frame, and neither
/// does what is suggested, which does not fade in again either.
#[test]
fn resizing_does_not_make_the_prompt_blink() {
    let mut r = typing(|c| c.general.animations = true);
    r.feed("git pu");
    assert_eq!(ghost(&mut r), "sh origin main");
    let whole = r.a.cfg.typing.strength;
    for w in [712.0, 760.0, 900.0, 640.0, 1100.0] {
        let cols = r.a.current().unwrap().term.cols();
        r.a.resize(w, 400.0, 1.0);
        // One frame before the shell finds out, and one after it writes again.
        for said in ["", "\r\x1b[K\r\x1b]133;A;redraw=last\x07$ \x1b]133;B\x07git pu"] {
            let id = r.pane();
            r.a.output(id, said.as_bytes());
            r.step(1.0 / 60.0);
            let t = &r.a.current().unwrap().term;
            assert_ne!(t.cols(), cols);
            assert_eq!(t.text(0, 0, 0, 40).trim_end(), "$ git pu", "{w}, {said:?}");
            let g = r.a.ghost.as_ref().map(|g| (g.shown.as_str(), g.show));
            assert_eq!(g, Some(("sh origin main", whole)), "{w}, {said:?}");
        }
    }
}

#[test]
fn suggestion_only_where_due() {
    let mut r = typing(|_| {});
    let id = r.pane();
    r.feed("git s");
    assert_eq!(ghost(&mut r), "tatus");
    // On another machine, with a shell that already suggests, without focus, with something on top.
    let (ssh, fish) = (Some("srv".to_string()), "fish".to_string());
    for proc in [Proc { remote: ssh, ..Proc::default() }, Proc { name: fish, ..Proc::default() }] {
        r.a.set_proc(id, proc);
        assert_eq!(ghost(&mut r), "");
    }
    r.a.set_proc(id, Proc::default());
    r.a.set_focus(false);
    assert_eq!(ghost(&mut r), "");
    r.a.set_focus(true);
    r.key("ctrl+shift+f");
    assert_eq!(ghost(&mut r), "");
    r.key("escape");
    assert_eq!(ghost(&mut r), "tatus");
    // While running a command, no. And afterwards what was run is suggested.
    r.feed("how HEAD~2\r\n\x1b]133;C\x07");
    assert_eq!(ghost(&mut r), "");
    r.feed(&format!("\x1b]133;D;0\x07{AT_PROMPT}git s"));
    assert_eq!(ghost(&mut r), "how HEAD~2");
    // With a leading space it is not recorded anywhere.
    let done = format!("\r\n\x1b]133;C\x07\x1b]133;D;0\x07{AT_PROMPT}");
    r.feed(&format!("\r\x1b[2C\x1b[K git hidden{done}git s"));
    assert_eq!(ghost(&mut r), "how HEAD~2");
    assert!(!r.a.used.iter().any(|u| u.contains("secret")));
    // What does not fit is cut off.
    r.feed(&format!("\r\x1b[2C\x1b[Kecho {}{done}echo a", "ab ".repeat(100)));
    let g = ghost(&mut r);
    let cols = r.a.current().unwrap().term.cols();
    assert!(g.ends_with('…') && g.chars().count() == cols - 8, "{g}");
    r.check("cut");
}

#[test]
fn suggestion_from_the_folder() {
    let mut r = typing(|_| {});
    let asked = |r: &mut Rig| std::mem::take(&mut r.cmds).into_iter().filter(|c| matches!(c, Cmd::List(_))).count();
    r.feed("vim no");
    assert_eq!((ghost(&mut r).as_str(), asked(&mut r)), ("", 1));
    // It is already being read: it is not requested again.
    r.feed("t");
    assert_eq!((ghost(&mut r).as_str(), asked(&mut r)), ("", 0));
    r.a.set_folder(Folder { path: "/home/web".into(), names: vec![("notes.txt".into(), false)] });
    assert_eq!(ghost(&mut r), "es.txt");
}

#[test]
fn suggestion_off_asks_nothing() {
    let mut r = typing(|c| c.typing.suggest = false);
    r.feed("git pu");
    assert_eq!((ghost(&mut r).as_str(), r.cmds.len()), ("", 0));
}

/// A program asking for a password.
fn asking(kind: Mask, color: MaskColor) -> Rig {
    let mut r = typing(|c| (c.typing.mask, c.typing.mask_color) = (kind, color));
    r.feed("sudo ls\r\n\x1b]133;C\x07");
    let id = r.pane();
    r.a.set_secret(id, true);
    r.feed("Password for anna: ");
    r.cmds.clear();
    r
}

/// The columns taken by the cover, and which frame it is.
fn cover(r: &Rig) -> Option<(usize, usize, u64)> {
    r.a.current()?.secret.shine.as_ref().map(|s| (s.from, s.to, s.key))
}

#[test]
fn password_covered() {
    let mut r = asking(Mask::Tiny, MaskColor::Accent);
    // A padlock, to begin with; then, one shape per letter.
    let lock = cover(&r).unwrap();
    assert_eq!(lock.0, 19);
    r.type_in("zoë");
    r.a.commit("s", r.now);
    r.settle();
    assert_eq!(r.written(), "zoës");
    let four = cover(&r).unwrap();
    assert_eq!(four.1 - 19, mask::width(Mask::Tiny, true, 4).ceil() as usize);
    r.check("covered");
    // The cursor goes after the last one.
    let at = |r: &Rig| r.a.current().unwrap().cursor_at();
    let cw = r.a.metrics().w as f32;
    assert_eq!(at(&r).unwrap().0, (19.0 + mask::width(Mask::Tiny, true, 4)) * cw);
    // Erasing removes one; when still, it is not drawn again.
    r.key("backspace");
    let three = cover(&r).unwrap();
    assert!(three.1 < four.1);
    r.step(0.1);
    r.step(0.1);
    assert_eq!(cover(&r).unwrap(), three);
    // Pasting counts what was pasted, and Ctrl+U erases everything.
    r.a.paste("token");
    r.settle();
    assert!(cover(&r).unwrap().1 > four.1);
    r.key("ctrl+u");
    assert_eq!(cover(&r).unwrap().1, lock.1);
    // At the end nothing is left, and the terminal's text never changed.
    r.type_in("x");
    r.key("enter");
    r.feed("\r\n");
    let id = r.pane();
    r.a.set_secret(id, false);
    r.settle();
    assert_eq!((cover(&r), at(&r)), (None, None));
    assert_eq!(r.a.current().unwrap().term.text(1, 0, 1, 60).trim_end(), "Password for anna:");
    r.check("after");
    // Typing anything else counts nothing.
    r.type_in("x");
    assert_eq!(cover(&r), None);
}

/// With every shape and color, a very long one does not go past the row.
#[test]
fn long_password_fits() {
    for (i, &kind) in Mask::ALL.iter().enumerate() {
        let mut r = asking(kind, MaskColor::ALL[i % MaskColor::ALL.len()]);
        r.type_in(&"x".repeat(150));
        let m = cover(&r);
        assert_eq!(m.is_none(), kind == Mask::None, "{kind:?}");
        let cols = r.a.current().unwrap().term.cols();
        assert!(m.is_none_or(|m| m.1 < cols), "{kind:?}: {m:?} of {cols}");
        let end = r.a.current().unwrap().cursor_at().map_or(0.0, |c| c.0) / r.a.metrics().w as f32;
        assert!(end <= cols as f32 - 1.0, "{kind:?}: {end}");
        r.check(kind.label());
    }
    // The last ones are visible: with the rainbow, each extra letter shifts the colors.
    let mut r = asking(Mask::Dots, MaskColor::Rainbow);
    let look = |r: &Rig| match &r.a.current().unwrap().secret.shine.as_ref().unwrap().fill {
        crate::view::Fill::Art { pm, .. } => pm.data().to_vec(),
        _ => unreachable!(),
    };
    r.type_in(&"x".repeat(150));
    let before = look(&r);
    r.type_in("x");
    assert!(look(&r) != before, "the last one was left out");
}

/// With animations, each shape appears gradually and then everything stays still.
#[test]
fn password_animated() {
    let mut r = asking(Mask::Stars, MaskColor::Rainbow);
    r.a.cfg.general.animations = true;
    r.type_in("a");
    r.step(1.0);
    r.a.key(
        &KeyIn { key: Key::Char('b'), mods: Mods::default(), kind: Kind::Press, text: "b", shifted: None, base: None },
        r.now,
    );
    let mut frames = Vec::new();
    for _ in 0..40 {
        r.step(1.0 / 60.0);
        r.a.damage();
        frames.push(cover(&r).unwrap().2);
        if r.a.next(r.now).is_none_or(|t| t > r.now + 0.1) {
            break;
        }
    }
    assert!((8..30).contains(&frames.len()), "{}", frames.len());
    r.check("still");
}

/// A program that already draws its own asterisks: they are swapped for the chosen shape.
#[test]
fn password_with_its_own_asterisks() {
    let mut r = typing(|c| c.typing.mask = Mask::Hearts);
    r.feed("echo a: ***");
    assert_eq!(cover(&r), None, "typing a command");
    r.feed("\r\n\x1b]133;C\x07[sudo: authenticate] PIN: ");
    r.type_in("x");
    assert_eq!(cover(&r), None, "not known yet");
    let wide = |n: usize| 26 + mask::width(Mask::Hearts, true, n).ceil() as usize;
    r.feed("***");
    assert_eq!(cover(&r).map(|m| (m.0, m.1)), Some((26, wide(3))));
    r.feed("\x08 \x08");
    assert_eq!(cover(&r).map(|m| (m.0, m.1)), Some((26, wide(2))));
    r.check("with their own");
    r.feed("\r\ndone: 5 ***");
    assert_eq!(cover(&r), None, "that is not a password");
    r.feed("\r\n>>> **");
    assert_eq!(cover(&r), None, "neither is that");
}

#[test]
fn letters_of_each_pane() {
    let mut r = rig();
    let size = |r: &Rig, id: PaneId| (r.a.panes[&id].term.cols(), r.a.panes[&id].term.rows());
    let first = r.pane();
    let (normal, h) = (size(&r, first), r.a.metrics().h);
    let window = r.a.size;
    // One more point each time, and it says how much fits.
    r.a.act(Action::Bigger);
    r.step(0.02);
    assert_eq!(r.a.panes[&first].grown, 1.0);
    assert_eq!(r.a.hint.map(|h| h.0), Some(first));
    r.save("size");
    r.check("its size");
    r.step(draw::HINT + 0.05);
    r.settle();
    assert_eq!(r.a.hint, None);
    r.check("bigger");
    assert!(size(&r, first).1 < normal.1 && r.a.metrics().h > h);
    assert_eq!(r.a.size, window);
    // Another one opens as usual, and each keeps its own.
    r.a.act(Action::SplitRight);
    r.settle();
    let second = r.pane();
    assert_ne!(first, second);
    assert_eq!((r.a.panes[&second].grown, r.a.metrics().h), (0.0, h));
    r.key("ctrl+-");
    assert_eq!((r.a.panes[&first].grown, r.a.panes[&second].grown), (1.0, -1.0));
    r.check("one of each");
    r.save("sizes");
    // The wheel works on the one under the pointer.
    let c = r.a.panes[&first].rect;
    r.a.motion(c.cx(), c.cy(), r.now);
    r.a.mods = Mods { ctrl: true, ..Mods::default() };
    r.a.wheel(0.0, 1.0, false, r.now);
    r.settle();
    assert_eq!((r.a.panes[&first].grown, r.a.panes[&second].grown), (2.0, -1.0));
    // It never gets smaller than what can be read, nor does it lose the way back.
    (0..40).for_each(|_| r.a.wheel(0.0, -1.0, false, r.now));
    r.settle();
    assert_eq!(r.a.cfg.text.size + r.a.panes[&first].grown, 6.0);
    r.check("the smallest");
    r.a.mods = Mods::default();
    r.a.focus_pane(first);
    r.key("ctrl+0");
    assert_eq!(r.a.panes[&first].grown, 0.0);
    r.a.focus_pane(second);
    r.a.act(Action::Close);
    r.settle();
    r.key("enter");
    assert_eq!(size(&r, first), normal);
    // A new size in the settings: what was changed by hand stays that much apart.
    r.key("ctrl++");
    let mut cfg = r.a.cfg.clone();
    cfg.text.size += 4.0;
    let sys = r.a.sys.clone();
    r.a.set_config(cfg, sys);
    r.settle();
    assert_eq!(r.a.panes[&first].grown, 1.0);
    r.check("with another size");
}

/// The shell says what it has, and leaves its prompt.
const READY: &str = "\x1b]133;W;n=cd echo;p=/usr/bin:/opt/x\x07\x1b]133;A\x07$ \x1b]133;B\x07";

fn typist() -> Rig {
    let mut r = Rig::new(Config::factory(), 700.0, 400.0, 1.0);
    let programs = ["git", "less", "ls", "vim"].map(String::from).to_vec();
    r.a.set_shelf(Arc::new(Shelf { history: Vec::new(), programs: programs.into() }));
    r.feed(READY);
    r
}

#[test]
fn what_is_typed_has_colors() {
    let mut r = typist();
    assert!(r.cmds.contains(&Cmd::Path("/usr/bin:/opt/x".into())));
    let ink = |r: &Rig| {
        let p = r.a.current().unwrap();
        p.term.ink().iter().map(|t| (t.from, t.to, t.color)).collect::<Vec<_>>()
    };
    let c = termkyn_vt::Color::index;
    r.feed("git log -5 | gti");
    assert_eq!(ink(&r), [(2, 5, c(2)), (10, 12, c(6)), (13, 14, c(5)), (15, 18, c(1))]);
    r.check("colors");
    r.save("ink");
    // They stay once it runs, and what the program writes is left alone.
    r.feed("\r\n\x1b]133;C\x07git\r\n");
    let of = |r: &Rig, y: usize, x: usize| r.a.current().unwrap().term.grid.row(y).at(x).fg;
    assert_eq!((of(&r, 0, 2), of(&r, 0, 15), of(&r, 1, 0)), (c(2), c(1), termkyn_vt::Color::DEFAULT));
    assert_eq!(ink(&r), []);
    // It turned out to exist.
    r.feed(&format!("\x1b]133;D;0\x07{}", READY.split_once('\x07').unwrap().1));
    r.feed("mine x");
    assert_eq!(ink(&r)[0].2, c(1));
    r.feed("\r\n\x1b]133;C\x07\x1b]133;D;3\x07\x1b]133;A\x07$ \x1b]133;B\x07mine x");
    assert_eq!(ink(&r)[0].2, c(2));
    // Also if it is left halfway.
    r.feed(" | ls^C\r\n\x1b]133;D;130\x07\x1b]133;A\x07$ \x1b]133;B\x07mine x");
    assert_eq!([2, 9, 11, 13].map(|x| of(&r, 3, x)), [c(2), c(5), c(2), termkyn_vt::Color::DEFAULT]);
    // On another machine, or with it off, nothing.
    let id = r.pane();
    let proc = r.a.panes[&id].proc.clone();
    r.a.set_proc(id, Proc { remote: Some("server".into()), ..proc.clone() });
    assert_eq!(ink(&r), []);
    r.a.set_proc(id, proc);
    assert_ne!(ink(&r), []);
    let mut cfg = r.a.cfg.clone();
    cfg.typing.colors = false;
    let sys = r.a.sys.clone();
    r.a.set_config(cfg, sys);
    assert_eq!(ink(&r), []);
    r.settle();
    r.check("without colors");
}

#[test]
fn a_typo_is_fixed() {
    let mut r = typist();
    let fail = |r: &mut Rig, cmd: &str, exit: i32| {
        r.feed(&format!("{cmd}\r\n\x1b]133;C\x07"));
        r.feed(&format!("oh no\r\n\x1b]133;D;{exit}\x07\x1b]133;A\x07$ \x1b]133;B\x07"));
    };
    let ghost = |r: &Rig| r.a.ghost.as_ref().map(|g| g.shown.clone());
    fail(&mut r, "gti status", 127);
    assert_eq!(ghost(&r).as_deref(), Some("git status"));
    r.check("the good one");
    r.save("fix");
    r.written();
    r.key("tab");
    assert_eq!(r.written(), "git status");
    r.feed("git sta");
    assert_eq!(ghost(&r).as_deref(), Some("tus"));
    // Running something else, or an empty line, leaves it behind.
    r.feed("tus\r\n\x1b]133;C\x07\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07");
    assert_eq!(ghost(&r), None);
    fail(&mut r, "gti log", 127);
    assert_eq!(ghost(&r).as_deref(), Some("git log"));
    r.key("enter");
    assert_eq!(ghost(&r), None);
    // Not what was typed with a space in front, nor with it off.
    fail(&mut r, " gti log", 127);
    assert_eq!(ghost(&r), None);
    r.a.cfg.typing.fix = false;
    fail(&mut r, "gti log", 127);
    assert_eq!(ghost(&r), None);
}
