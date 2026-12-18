//! La ventana de ajustes sin pantalla: se recorre entera y se miran los dibujos.

use super::win::SettingsWin;
use super::*;
use crate::face::{Face, WindowState};
use crate::text::Fonts;
use std::rc::Rc;
use termkyn_vt::keys::{Button, Input as KeyIn, Key as K, Kind, Mods};
use tiny_skia::Pixmap;

struct Rig {
    w: SettingsWin,
    now: f64,
}

fn info() -> Info {
    Info { fonts: vec!["Adwaita Mono".into()], installed: false, main: false, blur: true, dropdown: true }
}

impl Rig {
    fn new(cfg: Config, w: f32, h: f32, thumbs: bool) -> Rig {
        let dark = cfg.general.theme_mode != ThemeMode::Light;
        let sys = SystemLook { dark, accent: None };
        let mut s = SettingsWin::new(cfg, sys, info(), Fonts::load());
        s.ui.thumbs.on = thumbs;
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
        panic!("no para de dibujar en {:?}", self.w.ui.page);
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

    /// La página entera, aunque no entre en la ventana.
    fn whole(&mut self, page: Page) {
        self.w.ui.show_page(page);
        self.w.resize(self.w.ui.chrome.margin() * 2.0 + 940.0, 900.0, 1.0);
        self.settle();
        let h = self.w.ui.content_height() + 2.0 * self.w.ui.chrome.margin() + chrome::TOP_H + PANEL_GAP;
        self.w.resize(self.w.ui.chrome.margin() * 2.0 + 940.0, h.max(500.0), 1.0);
        self.settle();
    }

    fn save(&self, name: &str) {
        if let (Ok(dir), Some(pm)) = (std::env::var("TERMKYN_CAPTURAS"), self.w.pixmap()) {
            pm.save_png(format!("{dir}/{name}.png")).unwrap();
        }
    }
}

fn all_on() -> Config {
    let mut c = Config::factory();
    c.general.accent_from_system = false;
    c.look.bg_from_scheme = false;
    c.commands.notify = true;
    c
}

/// Todas las páginas, enteras: no queda texto cortado ni una fila pisando a otra.
#[test]
fn paginas_enteras() {
    for (mode, name) in [(ThemeMode::Dark, "oscuro"), (ThemeMode::Light, "claro")] {
        let mut c = all_on();
        c.general.theme_mode = mode;
        let mut r = Rig::new(c, 980.0, 900.0, true);
        for &p in Page::ALL {
            r.whole(p);
            r.save(&format!("ajustes-{name}-{p:?}"));
            assert!(r.w.ui.content_height() > 200.0, "{p:?} está vacía");
        }
    }
}

fn differ(a: &Pixmap, b: &Pixmap) -> f32 {
    let n = a.data().chunks_exact(4).zip(b.data().chunks_exact(4));
    let d = n.filter(|(x, y)| x.iter().zip(*y).any(|(p, q)| p.abs_diff(*q) > 12)).count();
    d as f32 / (a.width() * a.height()) as f32
}

/// Las tarjetas de una misma opción se distinguen, y cada opción de una página tiene su dibujo.
#[test]
fn dibujos_distintos() {
    let mut r = Rig::new(all_on(), 980.0, 900.0, true);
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
                let d = differ(a, b);
                // Entre tarjetas alcanza con un detalle (el cursor); entre opciones, más.
                let min = if la == lb { 0.004 } else { 0.02 };
                if d < min {
                    bad.push(format!("{p:?}: «{la}» {oa} y «{lb}» {ob} ({:.2} %)", d * 100.0));
                }
            }
        }
    }
    assert!(bad.is_empty(), "casi iguales:\n{}", bad.join("\n"));
}

/// Con el mouse y con el teclado se llega a todo, y lo que cambia sale como pedido.
#[test]
fn mouse_y_teclado() {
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
                assert!(f.y >= 0.0 && f.bottom() <= 848.0, "{p:?}: el foco quedó fuera de la vista: {f:?}");
            }
        }
        assert!(r.w.ui.rows() > 0, "{p:?}");
        r.w.ui.focus = Focus::None;
    }
    r.w.take();
    // Una opción con la flecha.
    r.w.ui.show_page(Page::Look);
    r.settle();
    r.key(K::Tab, Mods::default(), "");
    r.key(K::Tab, Mods::default(), "");
    r.key(K::Right, Mods::default(), "");
    assert_eq!(r.w.cfg.general.language, Language::Es);
    assert!(r.w.take().iter().any(|c| matches!(c, Cmd::Config(c) if c.general.language == Language::Es)));
    // Escape cierra.
    r.key(K::Escape, Mods::default(), "");
    assert!(r.w.take().contains(&Cmd::Close));
}

/// Cambiar un atajo, sacárselo a otro, quitarlo y arrepentirse.
#[test]
fn atajos() {
    let mut r = Rig::new(Config::factory(), 980.0, 800.0, false);
    r.w.ui.show_page(Page::Keys);
    r.settle();
    let ctrl = Mods { ctrl: true, shift: true, ..Mods::default() };
    let wait = |r: &mut Rig, a| {
        r.w.ui.keys_ui.waiting = Some(a);
        r.settle();
    };
    // Una letra sola no se puede.
    wait(&mut r, Action::NewTab);
    r.key(K::Char('x'), Mods::default(), "x");
    assert!(r.w.ui.keys_ui.waiting.is_some() && r.w.ui.keys_ui.note.is_some());
    // El de otra acción se lo queda la nueva.
    r.key(K::Char('n'), ctrl, "");
    let m = Keymap::new(&r.w.cfg);
    assert_eq!(m.of(Action::NewTab), Combo::parse("ctrl+shift+n"));
    assert_eq!(m.of(Action::NewWindow), None);
    assert!(r.w.ui.keys_ui.waiting.is_none() && r.w.ui.keys_ui.note.is_some());
    r.save("ajustes-atajo-cambiado");
    // Otra vez el de fábrica: no queda escrito.
    wait(&mut r, Action::NewTab);
    r.key(K::Char('t'), ctrl, "");
    assert!(!r.w.cfg.keys.contains_key("tab.new"));
    // Quitarlo, y arrepentirse.
    wait(&mut r, Action::Find);
    r.key(K::Backspace, Mods::default(), "");
    assert_eq!(Keymap::new(&r.w.cfg).of(Action::Find), None);
    wait(&mut r, Action::Paste);
    r.key(K::Escape, Mods::default(), "");
    assert!(Keymap::new(&r.w.cfg).of(Action::Paste).is_some() && r.w.ui.keys_ui.waiting.is_none());
}

/// En todos los idiomas, ancha y en lo mínimo: nada cortado, pisado ni sin traducir.
#[test]
fn todo_entra_en_todos_los_idiomas() {
    crate::i18n::tests::each_language(|c| {
        for w in [980.0, win::MIN.0] {
            let mut r = Rig::new(all_on(), w + 48.0, 3200.0, false);
            for info in [info(), Info { installed: true, main: true, ..info() }] {
                r.w.set_info(info);
                for &p in Page::ALL {
                    r.w.ui.show_page(p);
                    c.frame(&format!("{p:?}, {w}"), || r.settle());
                }
            }
            // Lo que se dice al cambiar un atajo, y el botón que pregunta.
            r.w.ui.show_page(Page::Keys);
            r.w.ui.keys_ui.waiting = Some(Action::NewTab);
            let shift = Mods { ctrl: true, shift: true, ..Mods::default() };
            c.frame("esperando", || r.settle());
            c.frame("para escribir", || r.key(K::Char('x'), Mods::default(), "x"));
            c.frame("era de otra", || r.key(K::Char('f'), shift, ""));
            r.w.ui.show_page(Page::About);
            r.w.ui.sure = true;
            c.frame("seguro", || r.settle());
        }
    });
}
