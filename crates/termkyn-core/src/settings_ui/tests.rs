//! The settings window without a screen: it is walked through whole and the drawings are
//! checked.

use super::win::SettingsWin;
use super::*;
use crate::config::Greeting;
use crate::face::{Face, WindowState, alone};
use crate::text::Fonts;
use std::rc::Rc;
use termkyn_vt::keys::{Button, Input as KeyIn, Key as K, Kind, Mods};
use tiny_skia::Pixmap;

struct Rig {
    w: SettingsWin,
    now: f64,
}

fn info() -> Info {
    Info {
        fonts: vec!["Adwaita Mono".into()],
        installed: false,
        main: false,
        flatpak: false,
        blur: true,
        dropdown: true,
    }
}

impl Rig {
    fn new(cfg: Config, w: f32, h: f32, thumbs: bool) -> Rig {
        let dark = cfg.general.theme_mode != ThemeMode::Light;
        let sys = SystemLook { dark, accent: None };
        let mut s = SettingsWin::new(cfg, sys, info(), Fonts::load());
        s.ui.thumbs.on = thumbs;
        s.ui.thumbs.still = true;
        s.set_window(WindowState { active: true, ..WindowState::default() });
        s.resize(w, h, 1.0);
        let mut r = Rig { w: s, now: 5.0 };
        r.settle();
        r
    }

    fn settle(&mut self) {
        for _ in 0..600 {
            self.now += 1.0 / 60.0;
            self.w.render(self.now);
            if self.w.next(self.now).is_none() {
                return;
            }
        }
        panic!("does not stop drawing in {:?}", self.w.ui.page);
    }

    fn click(&mut self, x: f32, y: f32) {
        self.w.motion(x, y, self.now);
        self.w.press(Button::Left, x, y, self.now);
        self.w.release(Button::Left, x, y, self.now);
        self.settle();
    }

    fn key(&mut self, key: K, mods: Mods, text: &str) {
        let i = KeyIn { key, mods, kind: Kind::Press, text, shifted: None, base: None };
        self.w.key(&i, self.now);
        self.settle();
    }

    /// The whole page, even if it does not fit in the window.
    fn whole(&mut self, page: Page) {
        self.w.ui.show_page(page);
        self.w.resize(self.w.ui.chrome.margin() * 2.0 + 940.0, 900.0, 1.0);
        self.settle();
        let h = self.w.ui.content_height() + 2.0 * self.w.ui.chrome.margin() + chrome::TOP_H + PANEL_GAP;
        self.w.resize(self.w.ui.chrome.margin() * 2.0 + 940.0, h.max(500.0), 1.0);
        self.settle();
    }

    fn save(&self, name: &str) {
        if let (Ok(dir), Some(pm)) = (std::env::var("TERMKYN_SHOTS"), self.w.pixmap()) {
            crate::gfx::save_png(pm, &format!("{dir}/{name}.png"));
        }
    }
}

fn all_on() -> Config {
    let mut c = Config::factory();
    c.general.accent_from_system = false;
    c.look.window = WindowColors::Own;
    c.look.bg_dark = Rgba::rgb8(0x4a, 0x1b, 0x21);
    c.look.scheme = Scheme::Custom;
    (c.own_colors.green, c.own_colors.bold) = (Rgba::rgb8(0x11, 0xd1, 0x16), Rgba::rgb8(0x3d, 0xae, 0xe9));
    c.commands.notify = true;
    (c.text.cursor, c.text.cursor_width) = (crate::config::CursorStyle::Bar, 3.0);
    // With this in view all the rows are there, and no slider starts at the end of its track.
    (c.look.bg_opacity, c.welcome.style, c.prompt.git) = (0.94, crate::config::Greeting::Cards, true);
    c.prompt.colors = PromptColors::Own;
    c
}

/// All the pages, whole: no text is cut off and no row overlaps another.
#[test]
fn whole_pages() {
    for (mode, name) in [(ThemeMode::Dark, "dark"), (ThemeMode::Light, "light")] {
        let mut c = all_on();
        c.general.theme_mode = mode;
        let mut r = Rig::new(c, 980.0, 900.0, true);
        for &p in Page::ALL {
            r.whole(p);
            r.save(&format!("settings-{name}-{p:?}"));
            assert!(r.w.ui.content_height() > 200.0, "{p:?} is empty");
        }
    }
}

fn differ(a: &Pixmap, b: &Pixmap) -> f32 {
    let n = a.data().chunks_exact(4).zip(b.data().chunks_exact(4));
    let d = n.filter(|(x, y)| x.iter().zip(*y).any(|(p, q)| p.abs_diff(*q) > 12)).count();
    d as f32 / (a.width() * a.height()) as f32
}

/// The cards of one option can be told apart, and each option on a page has its own drawing.
#[test]
fn drawings_differ() {
    let mut r = Rig::new(all_on(), 980.0, 900.0, true);
    // One that is really there: without it, its card shows Termkyn's own.
    let fonts = crate::fontdb::monospaced().into_iter().filter(|n| n != crate::termfont::OWN).take(1).collect();
    r.w.set_info(Info { fonts, ..info() });
    let mut bad = Vec::new();
    for &p in Page::ALL {
        r.w.ui.thumbs.log.clear();
        r.whole(p);
        let mut last: Vec<(String, usize, Rc<Pixmap>)> = Vec::new();
        for (l, o, pix) in r.w.ui.thumbs.log.drain(..) {
            match last.iter_mut().find(|(a, b, q)| (a, *b) == (&l, o) && q.width() == pix.width()) {
                Some(t) => t.2 = pix,
                None => last.push((l, o, pix)),
            }
        }
        for (i, (la, oa, a)) in last.iter().enumerate() {
            for (lb, ob, b) in &last[i + 1..] {
                if a.width() != b.width() || a.height() != b.height() {
                    continue;
                }
                // The chosen style in the chosen colors is the same picture in both.
                if la != lb && la.starts_with("Prompt ") && lb.starts_with("Prompt ") {
                    continue;
                }
                let d = differ(a, b);
                // Between cards a detail is enough (the cursor); between options, more.
                let min = if la == lb { 0.004 } else { 0.02 };
                if d < min {
                    bad.push(format!("{p:?}: “{la}” {oa} and “{lb}” {ob} ({:.2} %)", d * 100.0));
                }
            }
        }
    }
    assert!(bad.is_empty(), "nearly the same:\n{}", bad.join("\n"));
}

/// Everything can be reached with the mouse and with the keyboard, and what changes goes out as
/// a request.
#[test]
fn mouse_and_keyboard() {
    let mut r = Rig::new(Config::factory(), 980.0, 800.0, false);
    for (i, &p) in Page::ALL.iter().enumerate() {
        let m = r.w.ui.chrome.margin();
        r.click(m + 60.0, m + chrome::TOP_H + 20.0 + i as f32 * 40.0);
        assert_eq!(r.w.ui.page, p);
    }
    for &p in Page::ALL {
        r.w.ui.show_page(p);
        r.settle();
        for _ in 0..r.w.ui.rows() + 1 {
            r.key(K::Tab, Mods::default(), "");
            if r.w.ui.focused_rect().is_some() {
                let f = r.w.ui.focused_rect().unwrap();
                assert!(f.y >= 0.0 && f.bottom() <= 848.0, "{p:?}: the focus was left out of sight: {f:?}");
            }
        }
        assert!(r.w.ui.rows() > 0, "{p:?}");
        r.w.ui.focus = Focus::None;
    }
    r.w.take();
    // An option with the arrow.
    r.w.ui.show_page(Page::Look);
    r.settle();
    r.key(K::Tab, Mods::default(), "");
    r.key(K::Tab, Mods::default(), "");
    r.key(K::Right, Mods::default(), "");
    assert_eq!(r.w.cfg.general.language, Language::Es);
    assert!(r.w.take().iter().any(|c| matches!(c, Cmd::Config(c) if c.general.language == Language::Es)));
    // Escape closes.
    r.key(K::Escape, Mods::default(), "");
    assert!(r.w.take().contains(&Cmd::Close));
}

/// Changing a shortcut, taking it from another, removing it and changing your mind.
#[test]
fn shortcuts() {
    let mut r = Rig::new(Config::factory(), 980.0, 800.0, false);
    r.w.ui.show_page(Page::Keys);
    r.settle();
    let ctrl = Mods { ctrl: true, shift: true, ..Mods::default() };
    let wait = |r: &mut Rig, a| {
        r.w.ui.keys_ui.waiting = Some(a);
        r.settle();
    };
    // A letter on its own is not allowed.
    wait(&mut r, Action::NewTab);
    r.key(K::Char('x'), Mods::default(), "x");
    assert!(r.w.ui.keys_ui.waiting.is_some() && r.w.ui.keys_ui.note.is_some());
    // The new action takes over the one that belonged to another.
    r.key(K::Char('n'), ctrl, "");
    let m = Keymap::new(&r.w.cfg);
    assert_eq!(m.of(Action::NewTab), Combo::parse("ctrl+shift+n"));
    assert_eq!(m.of(Action::NewWindow), None);
    assert!(r.w.ui.keys_ui.waiting.is_none() && r.w.ui.keys_ui.note.is_some());
    r.save("settings-shortcut-changed");
    // The factory one again: it is not written down.
    wait(&mut r, Action::NewTab);
    r.key(K::Char('t'), ctrl, "");
    assert!(!r.w.cfg.keys.contains_key("tab.new"));
    // Remove it, and change your mind.
    wait(&mut r, Action::Find);
    r.key(K::Backspace, Mods::default(), "");
    assert_eq!(Keymap::new(&r.w.cfg).of(Action::Find), None);
    wait(&mut r, Action::Paste);
    r.key(K::Escape, Mods::default(), "");
    assert!(Keymap::new(&r.w.cfg).of(Action::Paste).is_some() && r.w.ui.keys_ui.waiting.is_none());
}

/// In every language, wide and at the minimum: nothing cut off, overlapping or untranslated.
#[test]
fn everything_fits_in_every_language() {
    crate::i18n::tests::each_language(|c| {
        for w in [980.0, win::MIN.0] {
            let mut r = Rig::new(all_on(), w + 48.0, 3200.0, false);
            for info in [info(), Info { installed: true, main: true, ..info() }, Info { flatpak: true, ..info() }] {
                r.w.set_info(info);
                for &p in Page::ALL {
                    r.w.ui.show_page(p);
                    c.frame(&format!("{p:?}, {w}"), || r.settle());
                }
            }
            // What is said when changing a shortcut, and the button that asks.
            r.w.ui.show_page(Page::Keys);
            r.w.ui.keys_ui.waiting = Some(Action::NewTab);
            let shift = Mods { ctrl: true, shift: true, ..Mods::default() };
            c.frame("waiting", || r.settle());
            c.frame("to type", || r.key(K::Char('x'), Mods::default(), "x"));
            c.frame("it belonged to another", || r.key(K::Char('f'), shift, ""));
            r.w.ui.show_page(Page::About);
            r.w.ui.sure = true;
            c.frame("sure", || r.settle());
        }
    });
}

/// From a Flatpak it does not offer to copy itself to the menu, where it already is. A copy from
/// before can be removed.
#[test]
fn a_flatpak_is_already_in_the_menu() {
    let mut r = Rig::new(all_on(), 980.0, 700.0, false);
    let mut tall = |installed, flatpak| {
        r.w.set_info(Info { installed, flatpak, ..info() });
        r.whole(Page::About);
        r.w.ui.content_height()
    };
    let with = tall(false, false);
    assert!(tall(false, true) < with - 20.0);
    assert_eq!(tall(true, true), with);
}

/// The bar on the right is grabbed with the mouse: the page follows it in the same frame,
/// reaches the end even if the pointer drifts to the side, and touches no option along the way.
#[test]
fn the_bar_can_be_dragged() {
    let mut r = Rig::new(Config::factory(), 980.0, 560.0, false);
    let mut dragged = 0;
    for &p in Page::ALL {
        r.w.ui.show_page(p);
        r.w.ui.again = true;
        r.settle();
        let win = r.w.ui.chrome.window(980.0, 560.0);
        let (x, top, bottom) = (win.right() - 15.0, win.y + chrome::TOP_H + 8.0, win.bottom() - PANEL_GAP - 8.0);
        let max = r.w.ui.content_height() - (bottom - top) - 16.0;
        if max < 40.0 {
            continue;
        }
        dragged += 1;
        let step = |r: &mut Rig, x: f32, y: f32| {
            r.w.motion(x, y, r.now);
            r.now += 1.0 / 60.0;
            r.w.render(r.now);
            r.w.ui.shown
        };
        r.w.motion(x, top + 10.0, r.now);
        r.w.press(Button::Left, x, top + 10.0, r.now);
        assert_eq!(step(&mut r, x, top + 10.0), 0.0, "{p:?}: grabbing it does not move it");
        assert!(step(&mut r, x, top + 60.0) > 5.0, "{p:?}: did not move");
        let end = step(&mut r, x - 300.0, bottom + 200.0);
        assert!((end - max).abs() < 1.0, "{p:?}: did not reach the end ({end} of {max})");
        r.w.release(Button::Left, x - 300.0, bottom + 200.0, r.now);
        r.settle();
        assert!((r.w.ui.shown - max).abs() < 1.0, "{p:?}: moved on release");
        // Once released it no longer moves it, and a click far from the thumb brings it over.
        assert!((step(&mut r, x, top + 2.0) - max).abs() < 1.0, "{p:?}");
        r.click(x, top + 2.0);
        assert_eq!(r.w.ui.shown, 0.0, "{p:?}: did not go back up");
        // The last stretch and the release can land in the same frame.
        r.w.motion(x, top + 10.0, r.now);
        r.w.press(Button::Left, x, top + 10.0, r.now);
        step(&mut r, x, top + 12.0);
        r.w.motion(x, bottom + 200.0, r.now);
        r.w.release(Button::Left, x, bottom + 200.0, r.now);
        r.w.motion(x, top, r.now);
        r.settle();
        assert!((r.w.ui.shown - max).abs() < 1.0, "{p:?}: fell short on release");
        assert!(r.w.take().is_empty() && r.w.cfg == Config::factory(), "{p:?}: touched something");
    }
    assert!(dragged >= 5, "few pages with a bar: {dragged}");
}

/// The option sliders too: they follow the pointer, even if it leaves the row, and what
/// remains is what gets saved.
#[test]
fn sliders_can_be_dragged() {
    let mut r = Rig::new(all_on(), 980.0, 2400.0, false);
    let mut n = 0;
    for &p in Page::ALL {
        r.w.ui.show_page(p);
        r.w.ui.again = true;
        r.settle();
        ui::record_controls();
        r.w.ui.again = true;
        r.w.render(r.now);
        let all = ui::take_controls();
        for c in all.into_iter().filter(|c| c.kind == "slider") {
            n += 1;
            let before = r.w.cfg.clone();
            let y = c.rect.cy();
            r.w.take();
            r.w.motion(c.rect.x + 2.0, y, r.now);
            r.w.press(Button::Left, c.rect.x + 2.0, y, r.now);
            let mut seen = Vec::new();
            for i in 1..=6 {
                r.w.motion(c.rect.x + c.rect.w * i as f32 / 6.0, y + 60.0, r.now);
                r.now += 1.0 / 60.0;
                r.w.render(r.now);
                seen.push(toml::to_string(&r.w.cfg).unwrap());
            }
            r.w.release(Button::Left, c.rect.right(), y + 60.0, r.now);
            r.settle();
            seen.dedup();
            assert!(seen.len() >= 4, "{}: followed the pointer {} times", c.name, seen.len());
            assert_ne!(r.w.cfg, before, "{}", c.name);
            let last = r.w.take().into_iter().rev().find_map(|c| match c {
                Cmd::Config(c) => Some(*c),
                _ => None,
            });
            assert_eq!(last.as_ref(), Some(&r.w.cfg), "{}: the last value was not sent to be saved", c.name);
        }
    }
    assert!(n >= 10, "few sliders: {n}");
}

/// On release, what counts is where it was released. A mouse sends several events per frame:
/// whatever comes after the release (moving on, leaving the window) neither moves the slider
/// nor loses the click.
#[test]
fn release_counts_where_it_happened() {
    let sys = SystemLook { dark: true, accent: None };
    let mut r = Rig::new(all_on(), 980.0, 2400.0, false);
    let mut n = 0;
    for &p in Page::ALL {
        r.w.ui.show_page(p);
        r.w.ui.again = true;
        r.settle();
        ui::record_controls();
        r.w.ui.again = true;
        r.w.render(r.now);
        let all = ui::take_controls();
        let base = r.w.cfg.clone();
        for c in all.into_iter().filter(|c| c.kind == "slider" || c.kind == "toggle") {
            n += 1;
            let slides = c.kind == "slider";
            let (y, from) = (c.rect.cy(), c.rect.x + c.rect.w * 0.3);
            let to = c.rect.x + c.rect.w * if slides { 0.8 } else { 0.5 };
            let mut got = Vec::new();
            for after in 0..3 {
                r.w.set_config(base.clone(), sys.clone());
                r.settle();
                r.w.motion(from, y, r.now);
                r.w.press(Button::Left, from, y, r.now);
                r.now += 1.0 / 60.0;
                r.w.render(r.now);
                // From here on, everything in the same frame.
                r.w.motion(to, y, r.now);
                r.w.release(Button::Left, to, y, r.now);
                match after {
                    0 => {}
                    1 => r.w.motion(c.rect.x - 300.0, y + 200.0, r.now),
                    _ => r.w.leave(r.now),
                }
                r.settle();
                got.push(r.w.cfg.clone());
            }
            assert_ne!(got[0], base, "{}: did not change", c.name);
            assert_eq!(got[1], got[0], "{}: followed the pointer after release", c.name);
            assert_eq!(got[2], got[0], "{}: was lost on leaving the window", c.name);
        }
        r.w.set_config(base, sys.clone());
    }
    assert!(n >= 25, "few controls: {n}");
}

/// Each option and each toggle on each page, with the mouse: it changes a single thing, goes
/// out to be saved, and when read back from the file it is the same.
#[test]
fn every_option_can_be_clicked_and_is_saved() {
    let base = all_on();
    let mut r = Rig::new(base.clone(), 980.0, 2600.0, false);
    let mut got: Vec<Config> = Vec::new();
    for &p in Page::ALL {
        r.w.ui.show_page(p);
        r.w.ui.again = true;
        r.settle();
        ui::record_controls();
        r.w.ui.again = true;
        r.w.render(r.now);
        let all = ui::take_controls();
        for c in all.iter().filter(|c| ["option", "toggle"].contains(&c.kind) && !c.current) {
            r.w.cfg = base.clone();
            r.w.ui.show_page(p);
            r.w.ui.again = true;
            r.settle();
            r.w.take();
            r.click(c.rect.cx(), c.rect.cy());
            let sent = r.w.take().into_iter().rev().find_map(|c| match c {
                Cmd::Config(c) => Some(*c),
                _ => None,
            });
            let sent = sent.unwrap_or_else(|| panic!("{p:?}: “{}” did nothing", c.name));
            assert_ne!(sent, base, "{p:?}: “{}”", c.name);
            let read: Config = toml::from_str(&toml::to_string(&sent).unwrap()).unwrap();
            assert_eq!(read, sent, "{p:?}: “{}” is not saved the same", c.name);
            assert!(!got.contains(&sent), "{p:?}: “{}” does the same as another", c.name);
            got.push(sent);
        }
    }
    // Of the pages with the most to choose from, none is missing.
    let d = &base;
    let count = |f: &dyn Fn(&Config) -> bool| got.iter().filter(|c| f(c)).count();
    assert_eq!(count(&|c| c.text.cursor != d.text.cursor), crate::config::CursorStyle::ALL.len() - 1);
    assert_eq!(count(&|c| c.welcome.style != d.welcome.style), Greeting::ALL.len() - 1);
    assert_eq!(count(&|c| c.welcome.logo != d.welcome.logo), Logo::ALL.len() - 1);
    assert_eq!(count(&|c| c.prompt.style != d.prompt.style), PromptStyle::ALL.len() - 1);
    assert_eq!(count(&|c| c.prompt.colors != d.prompt.colors), PromptColors::ALL.len() - 1);
    assert_eq!(count(&|c| c.work.effect != d.work.effect), Effect::ALL.len() - 1);
    assert_eq!(count(&|c| c.look.window != d.look.window), WindowColors::ALL.len() - 1);
    assert_eq!(count(&|c| c.look.scheme != d.look.scheme), Scheme::ALL.len() - 1);
    assert_eq!(count(&|c| c.text.bold != d.text.bold), BoldColor::ALL.len() - 1);
    assert_eq!(count(&|c| c.work.at != d.work.at), WorkAt::ALL.len() - 1);
    assert_eq!(count(&|c| c.work.finish != d.work.finish), Finish::ALL.len() - 1);
    assert!(got.len() > 100, "few options: {}", got.len());
}

/// The large preview moves on entering and when something changes, and then stays still.
#[test]
fn the_big_preview_moves_and_stops() {
    let mut r = Rig::new(all_on(), 980.0, 900.0, true);
    r.w.ui.thumbs.still = false;
    r.w.ui.show_page(Page::Work);
    r.w.ui.again = true;
    let mut frames = Vec::new();
    // Few frames, but spread over the whole show.
    for _ in 0..14 {
        r.now += 0.7;
        r.w.render(r.now);
        frames.push(r.w.pixmap().unwrap().clone());
    }
    let moved: Vec<bool> = frames.windows(2).map(|f| differ(&f[0], &f[1]) > 0.0).collect();
    assert!(moved[..9].iter().all(|m| *m), "did not move: {moved:?}");
    // The small drawings get made in the meantime: once they are there, nothing is left running.
    r.settle();
    let was = r.w.pixmap().unwrap().clone();
    r.now += 1.0;
    r.w.render(r.now);
    assert_eq!(differ(&was, r.w.pixmap().unwrap()), 0.0, "did not stop");
    assert!(r.w.next(r.now).is_none(), "keeps asking for frames");
    r.w.cfg.work.effect = Effect::Rocket;
    r.w.ui.again = true;
    r.now += 0.1;
    r.w.render(r.now);
    assert!(r.w.next(r.now).is_some(), "a change sets it going again");
}

/// On entering a page its small drawings are there right away, even with the big one running, and
/// the one the pointer leaves goes back to how it was.
#[test]
fn the_small_drawings_do_not_wait_for_the_big_one() {
    let mut r = Rig::new(all_on(), 980.0, 1200.0, true);
    r.w.ui.thumbs.still = false;
    r.settle();
    for page in [Page::Welcome, Page::Work, Page::Typing] {
        r.w.ui.thumbs.log.clear();
        ui::record_controls();
        r.w.ui.again = true;
        r.w.render(r.now);
        let tab = ui::take_controls().into_iter().find(|c| c.kind == "section" && c.name.ends_with(page.label()));
        let tab = tab.unwrap().rect;
        // Without waiting for the big one to finish, which is what `click` does.
        r.w.motion(tab.cx(), tab.cy(), r.now);
        r.w.press(Button::Left, tab.cx(), tab.cy(), r.now);
        r.w.release(Button::Left, tab.cx(), tab.cy(), r.now);
        r.w.render(r.now);
        assert!(r.w.ui.page == page);
        alone(&mut r.w, &mut r.now, 0.3);
        let small = |r: &Rig| r.w.ui.thumbs.log.iter().filter(|(_, o, _)| *o != crate::sketch::STAGE).count();
        let soon = small(&r);
        ui::record_controls();
        r.w.ui.again = true;
        r.w.render(r.now);
        let card = ui::take_controls().into_iter().find(|c| c.kind == "option" && c.rect.bottom() < 1180.0);
        let card = card.unwrap_or_else(|| panic!("{page:?}: no card in view")).rect;
        // With the big one halfway through, the pointer goes over a small one and leaves.
        r.w.motion(card.cx(), card.cy(), r.now);
        alone(&mut r.w, &mut r.now, 0.3);
        r.w.leave(r.now);
        alone(&mut r.w, &mut r.now, 0.1);
        let back = small(&r);
        let seen = alone(&mut r.w, &mut r.now, 9.0);
        let all = small(&r);
        assert!(soon > 3 && back > soon && all == back, "{page:?}: {soon} soon, {back} on leaving, {all} in all");
        assert!(r.w.next(r.now).is_none(), "{page:?}: does not stop");
        // It stays the way it ended.
        let (Some(a), Some(b)) = (&seen.before, &seen.last) else { panic!("{page:?}: did not move") };
        let jump = differ(a, b);
        assert!(jump < 0.004, "{page:?}: jumps at the end: {:.2} %", jump * 100.0);
    }
}

/// The big welcome never stays halfway: with every style, scrolled, on a screen with a scale, and
/// with the pointer crossing it on its way to another section, it ends the way it is when still.
#[test]
fn the_big_welcome_always_ends() {
    for &style in Greeting::ALL.iter().filter(|s| **s != Greeting::None) {
        let mut cfg = Config::factory();
        cfg.welcome.style = style;
        let mut r = Rig::new(cfg, 980.0, 700.0, true);
        r.w.resize(980.0, 700.0, 1.5);
        r.w.ui.show_page(Page::Welcome);
        r.w.ui.thumbs.still = false;
        r.w.ui.again = true;
        r.w.render(r.now);
        assert!(alone(&mut r.w, &mut r.now, 0.4).changes > 0, "{style:?}: did not move");
        r.w.motion(600.0, 300.0, r.now);
        r.w.wheel(0.0, -170.0, true, r.now);
        alone(&mut r.w, &mut r.now, 2.0);
        assert!(r.w.ui.scroll > 100.0, "{style:?}: did not scroll: {}", r.w.ui.scroll);
        // It starts over on passing by.
        for x in [600.0, 400.0, 150.0] {
            r.w.motion(x, 130.0, r.now);
            r.w.render(r.now);
        }
        // Drawn, not changed: with some styles what moves was left out of view.
        assert!(alone(&mut r.w, &mut r.now, 4.0).drawn > 60, "{style:?}: did not start over");
        assert!(r.w.next(r.now).is_none(), "{style:?}: does not stop");
        let end = r.w.pixmap().unwrap().clone();
        r.w.ui.thumbs.clear();
        r.w.ui.thumbs.still = true;
        r.w.ui.again = true;
        r.w.render(r.now);
        let off = differ(&end, r.w.pixmap().unwrap());
        assert!(off == 0.0, "{style:?}: stays halfway, {:.2} % differs", off * 100.0);
    }
}

/// With the pointer over it, every option shows what it does. Only the ones that are nothing but a
/// look, or that do nothing, stay as they are.
#[test]
fn every_option_moves() {
    let mut r = Rig::new(all_on(), 980.0, 900.0, true);
    let (mut still, mut n) = (Vec::new(), 0);
    for &p in Page::ALL {
        r.whole(p);
        ui::record_controls();
        r.w.ui.again = true;
        r.w.render(r.now);
        let all = ui::take_controls();
        // Over the text of the row: on top of a slider, the drawing shows what is chosen.
        let left = all.iter().filter(|c| c.kind == "toggle").map(|c| c.rect.x + 90.0).fold(f32::MAX, f32::min);
        for c in all {
            let x = match c.kind {
                "toggle" | "slider" | "own color" => left,
                "option" => c.rect.cx(),
                _ => continue,
            };
            r.w.ui.thumbs.played.clear();
            r.w.motion(x, c.rect.cy(), r.now);
            let moves = (0..14).any(|_| {
                r.w.render(r.now);
                r.now += 0.23;
                let mut made = r.w.ui.thumbs.played.iter().filter(|(_, o, _)| *o != crate::sketch::STAGE);
                made.next().is_some_and(|first| made.any(|m| m.2.data() != first.2.data()))
            });
            r.w.leave(r.now);
            n += 1;
            if !moves {
                still.push(c.name);
            }
        }
    }
    let looks = [
        "Language",
        "Light or dark",
        "Window buttons",
        "Window colors",
        "Text colors",
        "Text",
        "Bold",
        "Green",
        "Blue",
        "Cyan",
        "Purple",
        "Yellow",
        "Red",
        "Bold text",
        "Background style",
        "Dark background",
        "Light background",
        "Font",
        "Cursor shape",
        "Prompt style",
        "Prompt colors",
        "User color",
        "Folder color",
        "Branch color",
        "Python color",
        "Time color",
    ];
    let expected = |s: &String| s.ends_with(" › Nothing") || looks.contains(&s.split(" › ").next().unwrap_or(s));
    let bad: Vec<_> = still.iter().filter(|s| !expected(s)).collect();
    assert!(bad.is_empty() && n > 150, "{n} options; these do not move: {bad:#?}");
}

/// With the pointer resting on an option its drawing moves by itself, and after a while it stops.
#[test]
fn drawings_move_with_the_pointer_still() {
    let mut r = Rig::new(all_on(), 980.0, 900.0, true);
    let mut n = 0;
    for (p, only) in [(Page::Text, None), (Page::Look, Some("Window shadow"))] {
        r.whole(p);
        ui::record_controls();
        r.w.ui.again = true;
        r.w.render(r.now);
        let rows = ui::take_controls().into_iter().filter(|c| ["slider", "toggle"].contains(&c.kind));
        for c in rows.filter(|c| only.is_none_or(|o| c.name.ends_with(o))) {
            // With the slider under the pointer, the drawing shows what is chosen.
            let x = c.rect.x + if c.kind == "slider" { -90.0 } else { 90.0 };
            r.w.motion(x, c.rect.cy(), r.now);
            let seen = alone(&mut r.w, &mut r.now, 1.3);
            assert!(seen.changes > 0, "{p:?}: “{}” does not move ({} drawings)", c.name, seen.drawn);
            assert!((60..=85).contains(&seen.drawn), "{}: {} drawings in 1.3 s", c.name, seen.drawn);
            n += 1;
        }
        r.now += 9.0;
        alone(&mut r.w, &mut r.now, 0.1);
        assert!(r.w.next(r.now).is_none(), "{p:?}: does not stop");
        r.w.leave(r.now);
    }
    assert_eq!(n, 8, "rows");
}

/// On a slow computer the drawings are made a few at a time: the last ones have to show up on their
/// own, without waiting for the mouse to move.
#[test]
fn late_drawings_show_up() {
    let mut r = Rig::new(all_on(), 980.0, 700.0, true);
    r.w.ui.thumbs.patience = std::time::Duration::ZERO;
    for &p in Page::ALL {
        r.w.ui.show_page(p);
        r.w.ui.again = true;
        r.settle();
        let got = r.w.pixmap().unwrap().data().to_vec();
        r.w.ui.again = true;
        r.w.render(r.now);
        assert!(got == r.w.pixmap().unwrap().data(), "{p:?}: some were made and not shown");
    }
}

/// Clicking a shortcut shows right away that it is waiting for the keys, without moving the
/// mouse.
#[test]
fn the_shortcut_shows_waiting() {
    let mut r = Rig::new(Config::factory(), 980.0, 700.0, false);
    r.w.ui.show_page(Page::Keys);
    r.w.ui.again = true;
    r.settle();
    ui::record_controls();
    r.w.ui.again = true;
    r.w.render(r.now);
    let b = ui::take_controls().into_iter().find(|c| c.kind == "shortcut").unwrap().rect;
    r.click(b.cx(), b.cy());
    assert!(r.w.ui.keys_ui.waiting.is_some());
    let got = r.w.pixmap().unwrap().data().to_vec();
    r.w.ui.again = true;
    r.w.render(r.now);
    assert!(got == r.w.pixmap().unwrap().data(), "it was left drawn as before the click");
}

/// The settings, poked at random: nothing blows up, drawing always stops, what is still does
/// not change when redrawn, and whatever ends up chosen can be saved and read back the same.
#[test]
fn a_monkey_in_the_settings() {
    use crate::app::monkey::{Dice, Hands, differ, keep, seeds, told};
    seeds(0..6, |seed, steps| {
        let mut d = Dice::new(seed + 1000);
        let mut cfg = if d.one_in(2) { all_on() } else { Config::factory() };
        cfg.general.theme_mode = d.of(&[ThemeMode::Light, ThemeMode::Dark]);
        cfg.general.animations = !d.one_in(3);
        let mut size = (980.0, 700.0);
        let mut r = Rig::new(cfg, size.0, size.1, seed % 4 == 0);
        let mut h = Hands::default();
        let file = std::env::temp_dir().join(format!("termkyn-monkey-{}-{seed}.toml", std::process::id()));
        let none = file.with_extension("no");
        let mut saved = r.w.cfg.clone();
        for i in 0..steps {
            let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                ui::record_controls();
                r.w.ui.again = true;
                r.w.render(r.now);
                let spots: Vec<_> = ui::take_controls()
                    .into_iter()
                    .map(|c| (c.rect.x + c.rect.w * d.unit(), c.rect.y + c.rect.h * d.unit()))
                    .collect();
                h.screen.show(&mut r.w);
                match d.below(16) {
                    0 => {
                        size = (640.0 + d.unit() * 500.0, 420.0 + d.unit() * 400.0);
                        let s = d.of(&[1.0, 1.25, 2.0]);
                        h.note(format!("size {size:?} at {s}"));
                        r.w.resize(size.0, size.1, s);
                    }
                    1 => {
                        let p = d.of(Page::ALL);
                        h.note(format!("section {}", p.label()));
                        r.w.ui.show_page(p);
                        r.w.ui.again = true;
                    }
                    2..=7 if !spots.is_empty() => {
                        // Straight to a control: a click, or it gets dragged.
                        let (x, y) = d.of(&spots);
                        let far = (x + (d.unit() - 0.5) * 300.0, y + (d.unit() - 0.5) * 60.0);
                        let to = if d.one_in(2) { (x, y) } else { far };
                        h.note(format!("click at {:?}, release at {to:?}", (x, y)));
                        r.w.motion(x, y, r.now);
                        r.w.press(Button::Left, x, y, r.now);
                        if d.one_in(2) {
                            r.w.render(r.now);
                        }
                        r.w.motion(to.0, to.1, r.now);
                        r.w.release(Button::Left, to.0, to.1, r.now);
                        h.at = to;
                    }
                    _ => h.act(&mut r.w, &mut d, size, &spots, r.now),
                }
                // Sometimes everything lands in the same frame.
                if d.one_in(4) {
                    return;
                }
                if d.one_in(3) {
                    r.now += 0.01;
                    r.w.render(r.now);
                    h.screen.show(&mut r.w);
                } else {
                    r.settle();
                    h.screen.show(&mut r.w);
                    let got = r.w.pixmap().unwrap().data().to_vec();
                    r.w.ui.again = true;
                    r.w.render(r.now);
                    let want = r.w.pixmap().unwrap();
                    if let Some(e) = differ(&got, want.data(), want.width() as usize) {
                        keep(want, &got);
                        panic!("still, it is not the same: {e}");
                    }
                    h.screen.show(&mut r.w);
                }
                if r.w.cfg != saved {
                    saved = r.w.cfg.clone();
                    saved.save_to(&file).unwrap();
                    let (back, error, _) = Config::load_from(&file, &none);
                    assert!(
                        error.is_none() && back == saved,
                        "does not read back the same: {error:?}\n{back:?}\n{saved:?}"
                    );
                }
            }));
            if let Err(e) = ok {
                return Err(told(&*e, i, &h.log));
            }
        }
        std::fs::remove_file(&file).ok();
        Ok(())
    });
}

/// Behind the cards there is a single tone: no box around the content and no line.
#[test]
fn one_tone_behind_the_cards() {
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        let mut c = all_on();
        c.general.theme_mode = mode;
        let r = Rig::new(c, 980.0, 700.0, true);
        let m = r.w.ui.chrome.margin();
        let pm = r.w.pixmap().unwrap();
        let at = |x: f32, y: f32| pm.pixel(x as u32, y as u32).unwrap();
        let tone = at(m + SIDEBAR_W + 10.0, m + 300.0);
        // From the sections to the cards, and from the title to the bottom edge.
        let across = (0..CONTENT_X as i32 + 6).map(|i| at(m + SIDEBAR_W - 8.0 + i as f32, m + 300.0));
        let down = (4..700 - 2 * m as i32 - 4).map(|i| at(m + SIDEBAR_W + 10.0, m + i as f32));
        let odd: Vec<_> = across.chain(down).filter(|p| *p != tone).collect();
        assert!(odd.is_empty(), "{mode:?}: {tone:?} is not {odd:?}");
    }
}

/// A preview shows its option, not how wide the margin around the text is: with a wide one its
/// command was cut or went on below.
#[test]
fn previews_do_not_depend_on_the_margin() {
    use crate::app::demo::{Shot, shot};
    let sys = SystemLook { dark: true, accent: None };
    let fonts = Fonts::load();
    let draw = |s: Shot, padding: f32| {
        let mut c = all_on();
        c.look.padding = padding;
        shot(s, &c, &sys, &fonts, (104.0, 60.0), 1.5, None).unwrap().0.pix
    };
    for s in [Shot::Ink, Shot::Fix, Shot::Ghost, Shot::GhostFile, Shot::GhostFaint, Shot::Colors] {
        assert!(draw(s, 4.0).data() == draw(s, 40.0).data(), "{s:?}");
    }
}
