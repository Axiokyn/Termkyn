//! La ventana entera sin pantalla: se le habla como lo haría el escritorio y se mira la imagen.

use super::*;
use crate::config::{BgStyle, ThemeMode, WindowButtons};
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

    /// Dibuja hasta que no quede nada moviéndose.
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

    /// Un clic en lo que se llame así.
    pub fn touch(&mut self, name: &str) {
        ui::record_controls();
        self.a.dirty.everything();
        self.a.render(self.now);
        let all = ui::take_controls();
        let r = all
            .iter()
            .rev()
            .find(|c| c.name.ends_with(name))
            .unwrap_or_else(|| panic!("falta «{name}» en {all:?}"))
            .rect;
        self.click(r.cx(), r.cy());
    }

    /// Dónde está la celda (columna, renglón), en puntos.
    pub fn cell(&self, x: usize, y: usize) -> (f32, f32) {
        let p = self.a.current().unwrap();
        let (cw, ch, s) = (self.a.font.m.w as f32, self.a.font.m.h as f32, self.a.scale);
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
        let Ok(dir) = std::env::var("TERMKYN_CAPTURAS") else { return };
        // Sobre algo con color, para ver lo translúcido.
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
        out.save_png(format!("{dir}/{name}.png")).unwrap();
    }

    /// Lo pintado de a pedazos es igual a pintar todo de nuevo.
    pub fn check(&mut self, what: &str) {
        let got = self.a.pixmap().unwrap().data().to_vec();
        self.a.dirty.everything();
        self.a.render(self.now);
        let want = self.a.pixmap().unwrap();
        let w = want.width() as usize;
        let diff = got.chunks_exact(4).zip(want.data().chunks_exact(4)).position(|(a, b)| a != b);
        if let Some(i) = diff {
            let n = got.chunks_exact(4).zip(want.data().chunks_exact(4)).filter(|(a, b)| a != b).count();
            self.save("mal-nuevo");
            if let Some(p) = self.a.pm.as_mut() {
                p.data_mut().copy_from_slice(&got);
            }
            self.save("mal-viejo");
            panic!("{what}: {n} píxeles distintos, el primero en {},{}", i % w, i / w);
        }
    }
}

pub fn session() -> String {
    let mark = |s: &str| format!("\x1b]133;{s}\x07");
    let prompt = |dir: &str| format!("{}\x1b[1;32m➜\x1b[0m \x1b[1;34m{dir}\x1b[0m {}", mark("A"), mark("B"));
    let mut s = String::new();
    s += &format!(
        "{}cargo build --release\r\n{}",
        prompt("~/proyectos/termkyn"),
        mark("C;cmdline_url=cargo%20build%20--release")
    );
    s += "\x1b[1;32m   Compiling\x1b[0m termkyn-vt v0.1.0\r\n\x1b[1;33mwarning\x1b[0m: variable sin usar => `x`\r\n";
    s += "\x1b[1;32m    Finished\x1b[0m `release` en 12.40s\r\n";
    s += &mark("D;0");
    s += &format!("{}ls --color\r\n{}", prompt("~/proyectos/termkyn"), mark("C;cmdline_url=ls%20--color"));
    s += "\x1b[1;34mcrates\x1b[0m  Cargo.toml  \x1b[1;32mcompilar.sh\x1b[0m  \x1b[35mfoto.png\x1b[0m  LICENSE\r\n";
    s += &mark("D;0");
    s += &format!("{}hacer algo\r\n{}", prompt("~/proyectos/termkyn"), mark("C;cmdline_url=hacer%20algo"));
    s += "\x1b[31mbash: hacer: no se encontró la orden\x1b[0m\r\n";
    s += &mark("D;127");
    s += &prompt("~/proyectos/termkyn");
    s
}

fn rig() -> Rig {
    let mut r = Rig::new(Config::factory(), 900.0, 560.0, 1.0);
    r.feed(&session());
    r
}

#[test]
fn se_ve() {
    let mut r = rig();
    r.save("ventana");
    r.check("abrir");
    r.key("ctrl+shift+t");
    r.feed("ana@casa:~$ ");
    r.key("ctrl+shift+d");
    r.feed("\x1b]0;htop\x07hola\r\n");
    r.key("ctrl+shift+e");
    r.check("dividir");
    r.save("dividida");
    r.key("alt+left");
    r.feed(&session());
    r.key("ctrl+shift+f");
    r.type_in("cargo");
    r.save("buscar");
    r.check("buscar");
    r.key("escape");
    r.key("ctrl+shift+p");
    r.type_in("pest");
    r.save("paleta");
    r.check("paleta");
    r.key("escape");
    let (x, y) = r.cell(6, 3);
    r.click_with(Button::Right, x, y);
    r.save("menu");
    r.check("menú");
    r.key("escape");
    r.check("menú cerrado");
    r.a.paste("uno\ndos\ntres");
    r.settle();
    r.save("pegar");
    r.check("pegar");
    r.key("escape");
}

#[test]
fn se_ve_en_claro_y_con_otros_estilos() {
    for (i, (bg, b)) in [
        (BgStyle::Glass, WindowButtons::Lights),
        (BgStyle::Acrylic, WindowButtons::Chip),
        (BgStyle::Gradient, WindowButtons::Stroke),
        (BgStyle::Solid, WindowButtons::Block),
    ]
    .into_iter()
    .enumerate()
    {
        let mut c = Config::factory();
        c.general.theme_mode = if i % 2 == 0 { ThemeMode::Light } else { ThemeMode::Dark };
        (c.look.background, c.general.window_buttons) = (bg, b);
        let mut r = Rig::new(c, 760.0, 420.0, 1.5);
        r.feed(&session());
        r.key("ctrl+shift+t");
        r.feed(&session());
        r.save(&format!("estilo-{i}"));
        r.check("estilo");
    }
}

#[test]
fn teclado_y_portapapeles() {
    let mut r = rig();
    r.written();
    r.type_in("ls");
    r.key("enter");
    r.key("ctrl+c");
    r.key("up");
    assert_eq!(r.written(), "ls\r\x03\x1b[A");
    // Doble clic elige la palabra; con Ctrl+C se copia y no se corta nada.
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
    // Pegar varias líneas pregunta; una sola va derecho.
    r.a.paste("uno");
    r.a.paste("uno\ndos\n");
    r.settle();
    assert_eq!(r.written(), "uno");
    r.key("enter");
    assert_eq!(r.written(), "uno\rdos\r");
    // Ctrl+V mientras se escribe un comando, pega.
    r.key("ctrl+v");
    assert!(r.cmds.contains(&Cmd::Ask { primary: false }));
}

#[test]
fn pestanas_y_paneles() {
    let mut r = rig();
    let first = r.pane();
    // Con un solo panel y una sola pestaña, esas teclas son del programa.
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
    r.check("ampliado");
    r.key("ctrl+shift+w");
    assert_eq!((r.a.shown(), r.pane()), (1, second));
    r.key("ctrl+shift+t");
    r.key("ctrl+shift+t");
    assert_eq!((r.a.tabs.len(), r.a.active), (3, 2));
    r.key("ctrl+tab");
    assert_eq!(r.a.active, 0);
    r.key("alt+9");
    assert_eq!(r.a.active, 2);
    // Arrastrar la última al principio.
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
    r.check("arrastrar");
    for _ in 0..3 {
        r.key("ctrl+shift+w");
    }
    assert_eq!(r.cmds.last(), Some(&Cmd::Close));
}

#[test]
fn cerrar_algo_que_trabaja_pregunta() {
    let mut r = rig();
    r.feed("dormir\r\n\x1b]133;C;cmdline_url=sleep%20100\x07");
    r.a.close_window();
    r.settle();
    r.save("cerrar");
    assert!(!r.cmds.contains(&Cmd::Close));
    r.key("escape");
    r.a.close_window();
    r.touch("Cancelar");
    assert!(!r.cmds.contains(&Cmd::Close) && r.a.modal.is_none());
    r.a.close_window();
    r.key("enter");
    assert!(r.cmds.contains(&Cmd::Close));
}

#[test]
fn historial_y_encabezado() {
    let mut r = rig();
    r.feed("muchas\r\n\x1b]133;C;cmdline_url=muchas%20lineas\x07");
    for i in 0..200 {
        r.feed(&format!("renglón {i}\r\n"));
    }
    r.a.motion(300.0, 300.0, r.now);
    for _ in 0..6 {
        r.a.wheel(0.0, 1.0, false, r.now);
        r.step(0.016);
    }
    r.check("a medio camino");
    r.settle();
    assert_eq!(r.a.current().unwrap().term.view, 18);
    r.save("historial");
    r.check("historial");
    r.touch("arrow-down");
    assert_eq!(r.a.current().unwrap().term.view, 0);
    r.check("volver al final");
    r.key("shift+pageup");
    r.type_in("x");
    assert_eq!(r.a.current().unwrap().term.view, 0);
    r.feed("\x1b]133;D;3\x07");
    r.key("ctrl+shift+up");
    r.key("ctrl+shift+up");
    r.check("al comando anterior");
    // Las cuatro salidas y escribir algo después.
    r.key("ctrl+shift+o");
    assert!(r.cmds.iter().any(|c| matches!(c, Cmd::Copy { text, .. } if text.contains("renglón 199"))));
}

#[test]
fn enlaces_y_mas() {
    let mut r = rig();
    r.feed("ver https://axiokyn.com/a?b=1 y http://otro.com\r\n");
    r.key("ctrl+shift+l");
    r.save("enlaces");
    r.check("enlaces");
    r.type_in("a");
    assert!(r.cmds.contains(&Cmd::Open("http://otro.com".into())), "{:?}", r.cmds);
    r.key("ctrl++");
    r.check("más grande");
    r.save("grande");
    let w = r.a.current().unwrap().term.cols();
    r.key("ctrl+0");
    assert!(r.a.current().unwrap().term.cols() > w);
    r.a.act(Action::RenameTab);
    r.settle();
    r.type_in("Servidor");
    r.save("nombre");
    r.key("enter");
    assert_eq!(r.a.tab_title(0), "Servidor");
    r.settle();
    r.a.set_focus(false);
    r.settle();
    r.check("sin foco");
    r.save("sin-foco");
}

/// Lo de arriba no se pisa ni con la ventana en su tamaño mínimo, con cada juego de botones.
#[test]
fn barra_angosta() {
    for b in WindowButtons::ALL {
        for w in [240.0, 280.0, 330.0, 420.0] {
            let mut cfg = Config::factory();
            cfg.general.window_buttons = *b;
            let out = 2.0 * draw::HALO;
            let mut r = Rig::new(cfg, w + out, 260.0, 1.0);
            r.key("ctrl+shift+t");
            r.settle();
            if w == 240.0 {
                r.save(&format!("angosta-{b:?}"));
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

/// Un cartel largo entra aunque la ventana sea chica, y se queda lo que lleva leerlo.
#[test]
fn carteles_largos() {
    let long = "Para tenerla en el menú de aplicaciones: Ajustes, Acerca de";
    for (w, h) in [(900.0, 500.0), (300.0, 240.0)] {
        let mut r = Rig::new(Config::factory(), w, h, 1.0);
        r.a.say(long, "info");
        r.settle();
        r.check(&format!("cartel, {w}"));
        r.save(&format!("cartel-{w}"));
        let b = r.a.over.last().unwrap().inset(draw::HALO);
        assert!(b.x >= 4.0 && b.right() <= w - 4.0 && b.y >= 40.0 && b.bottom() <= h, "{b:?}");
        r.step(1.8);
        r.settle();
        assert!(r.a.toast.is_some(), "a los dos segundos sigue");
        r.step(3.5);
        r.settle();
        assert!(r.a.toast.is_none(), "y después se va");
    }
}

/// Los menús, los carteles y la paleta, en todos los idiomas: enteros, sin pisarse y traducidos.
#[test]
fn en_todos_los_idiomas() {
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
            see(&mut r, "menú de un comando");
            r.key("escape");
            r.key("ctrl+shift+d");
            let (x, y) = r.cell(3, 5);
            r.click_with(Button::Right, x, y);
            see(&mut r, "menú de un panel");
            r.key("escape");
            r.key("ctrl+shift+t");
            let t = r.a.tabs[0].x + 40.0;
            r.click_with(Button::Right, t, 44.0);
            see(&mut r, "menú de una pestaña");
            r.key("escape");
            r.a.window_menu((w - 60.0, 70.0));
            see(&mut r, "menú de la ventana");
            r.key("escape");
            r.key("ctrl+shift+p");
            see(&mut r, "paleta");
            for _ in 0..4 {
                r.key("pagedown");
                see(&mut r, "paleta, más abajo");
            }
            r.type_in("zzzz");
            see(&mut r, "paleta sin nada");
            r.key("escape");
            r.key("ctrl+shift+f");
            see(&mut r, "buscar");
            r.type_in("zzzz");
            see(&mut r, "buscar sin nada");
            r.key("escape");
            r.a.act(Action::RenameTab);
            see(&mut r, "nombre");
            r.key("escape");
            for t in ["a\nb\nc", "ls\n"] {
                r.a.paste(t);
                see(&mut r, "pegar");
                r.key("escape");
            }
            for a in [Action::CopyOutput, Action::Copy, Action::Broadcast, Action::Links, Action::ZoomPane] {
                r.a.act(a);
                see(&mut r, a.id());
                r.key("escape");
            }
            r.feed(&format!("sleep 9\r\n{}", mark("C;cmdline_url=sleep%209")));
            r.a.close_window();
            see(&mut r, "cerrar");
            r.key("escape");
            let id = r.pane();
            r.a.ended(id, 3);
            see(&mut r, "terminó mal");
        }
    });
}
