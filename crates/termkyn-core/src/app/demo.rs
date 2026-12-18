//! La ventana de verdad, en chico: los dibujos de los ajustes salen de acá, así muestran lo que
//! hace cada opción y no otra cosa.

use super::*;
use crate::i18n::tr;

/// En qué situación se la dibuja.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shot {
    /// La ventana entera, sobre el escritorio.
    Window,
    /// De cerca, una esquina: el borde, la sombra y el espacio.
    Corner,
    /// Solo texto, con los colores.
    Colors,
    /// Colores que casi no se leen.
    Faint,
    Letters,
    Lines,
    Ligatures,
    Bold,
    /// Dónde se escribe.
    Cursor,
    Blink,
    AccentCursor,
    Scrollbar,
    /// Una palabra elegida.
    Selected,
    Gliding,
    PasteAsk,
    Bell,
    Marks,
    Toolbar,
    Sticky,
    Root,
    Split,
    CloseAsk,
}

struct Demo {
    a: App,
    now: f64,
}

/// Un comando con su resultado, como lo muestra el intérprete.
fn ran(cmd: &str, out: &str, exit: i32) -> String {
    let body: String = out.lines().map(|l| format!("{l}\r\n")).collect();
    format!("{}{cmd}\r\n\x1b]133;C\x07{body}\x1b]133;D;{exit}\x07", prompt())
}

fn prompt() -> &'static str {
    "\x1b]133;A\x07\x1b[32m➜\x1b[0m \x1b]133;B\x07"
}

impl Demo {
    /// Una ventana de `w` × `h`, a la escala `k`. `max`: sin sombra.
    fn new(cfg: &Config, sys: &SystemLook, fonts: &Fonts, (w, h): (f32, f32), k: f32, max: bool) -> Demo {
        let mut cfg = cfg.clone();
        // Lo que no se está mostrando no distrae.
        cfg.tabs.confirm = true;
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

    /// Dónde está una celda del panel con foco, en la ventana.
    fn cell(&self, x: f32, y: f32) -> (f32, f32) {
        let Some(p) = self.a.current() else { return (0.0, 0.0) };
        let (cw, ch, s) = (self.a.font.m.w as f32, self.a.font.m.h as f32, self.a.scale);
        ((p.text.x0 as f32 + (x + 0.5) * cw) / s, (p.text.y0 as f32 + (y + 0.5) * ch) / s)
    }
}

/// Desde dónde mirar la esquina de arriba.
fn corner(a: &App) -> (f32, f32) {
    let m = a.chrome.margin();
    ((m - 14.0).max(0.0), (m - 12.0).max(0.0))
}

/// El dibujo, y qué parte mirar (en puntos de la ventana): sin eso, todo.
pub struct Shown {
    pub pix: Pixmap,
    /// Lo que mide la ventana con su sombra, y dónde empieza lo que se mira.
    pub size: (f32, f32),
    pub from: (f32, f32),
    /// Para apoyar algo encima: dónde quedó lo importante.
    pub spot: (f32, f32),
}

/// Dibuja `s` para que entre en `w` × `h` puntos. `play`: segundos desde que se le puso el
/// puntero encima.
pub fn shot(
    s: Shot,
    cfg: &Config,
    sys: &SystemLook,
    fonts: &Fonts,
    (w, h): (f32, f32),
    scale: f32,
    play: Option<f32>,
) -> Option<(Shown, f32)> {
    let mut cfg = cfg.clone();
    let t = play.unwrap_or(0.0);
    if !matches!(s, Shot::Letters | Shot::Lines) {
        cfg.text.size = 12.0;
    }
    // Cuánto se achica: de cerca entran 15 letras.
    let k = match s {
        Shot::Window => w / 300.0,
        Shot::Corner | Shot::Bell => w / 130.0,
        Shot::Root => w / 210.0,
        Shot::PasteAsk | Shot::CloseAsk => w / 420.0,
        Shot::Toolbar => w / 190.0,
        Shot::Marks | Shot::Sticky | Shot::Split => w / 260.0,
        _ => w / 165.0,
    };
    let (vw, vh) = (w / k, h / k);
    let top = chrome::TABS_H;
    let window = matches!(s, Shot::Window | Shot::Corner | Shot::Bell | Shot::Root);
    let size = match s {
        Shot::Window => (vw - 36.0, vh - 30.0),
        Shot::Corner | Shot::Bell | Shot::Root => (vw * 2.0, vh * 2.0),
        _ => (vw, vh + top),
    };
    let mut d = Demo::new(&cfg, sys, fonts, size, scale * k, !window);
    let a = &mut d.a;
    let mut from = if window { (0.0, 0.0) } else { (0.0, top) };
    let mut spot = (vw * 0.5, vh * 0.5);
    let hello = tr("hola");
    match s {
        Shot::Window => {
            let (a, b) = (tr("proyecto"), tr("LEEME"));
            d.say(&format!("\x1b[32m➜\x1b[0m \x1b[34m{a}\x1b[0m ls\r\n\x1b[34msrc\x1b[0m  \x1b[34mdocs\x1b[0m  {b}\r\n\x1b[32m➜\x1b[0m "));
        }
        Shot::Corner => {
            d.say(&format!("\x1b[32m➜\x1b[0m {hello}"));
            from = corner(&d.a);
        }
        Shot::Colors => {
            let (a, b, c, e) = (tr("fotos"), tr("bien"), tr("ojo"), tr("mal"));
            d.say(&format!(
                "\x1b[32m➜ \x1b[0mls \x1b[2m-a\x1b[0m\r\n\x1b[34msrc \x1b[35m{a} \x1b[36mtmp\x1b[0m\r\n\x1b[32m{b} \x1b[33m{c} \x1b[31m{e}\x1b[0m"
            ));
        }
        Shot::Faint => {
            let c = if theme::is_dark(&d.a.cfg, sys) { [235, 236, 237] } else { [255, 254, 253] };
            let (x, y, z) = (tr("un texto"), tr("que casi"), tr("no se lee"));
            d.say(&format!(
                "\x1b[38;5;{}m{x}\r\n\x1b[38;5;{}m{y}\r\n\x1b[38;5;{}m{z}\x1b[0m\x1b[?25l",
                c[0], c[1], c[2]
            ));
        }
        Shot::Letters => d.say(&format!("\x1b[?25lAa Bb 123\r\n{hello}")),
        Shot::Lines => d.say(&format!("\x1b[?25l{}\r\n{}\r\n{}", tr("una línea"), tr("otra más"), tr("y otra"))),
        Shot::Ligatures => d.say("\x1b[?25la -> b => c\r\nx != y <= z"),
        Shot::Bold => {
            let (b, r, g) = (tr("azul"), tr("rojo"), tr("verde"));
            d.say(&format!("\x1b[?25l\x1b[34m{b}\r\n\x1b[1;34m{b}\x1b[0m\r\n\x1b[1;31m{r} \x1b[1;32m{g}\x1b[0m"));
        }
        Shot::Cursor | Shot::Blink | Shot::AccentCursor => {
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
                d.say(&format!("{} {i}\r\n", tr("línea")));
            }
            d.draw();
            let (now, ch) = (d.now + 0.5, d.a.font.m.h);
            if let Some(p) = d.a.current_mut() {
                p.scroll(ch as f32 * 14.0, ch, false, now);
            }
            d.now = now;
        }
        Shot::Selected => {
            let (a, b) = (tr("copiar"), tr("esto"));
            d.say(&format!("\x1b[32m➜\x1b[0m {a} {b}"));
            let (from, n) = (3 + a.chars().count(), b.chars().count());
            if let Some(p) = d.a.current_mut() {
                let l = p.term.grid.top();
                p.selection = Some(Selection::range(&p.term, (l, from), (l, from + n)));
            }
            spot = d.cell(11.0, 1.2);
            spot.1 -= top;
        }
        Shot::Gliding => {
            for i in 1..30 {
                d.say(&format!("{} {i}\r\n", tr("línea")));
            }
            d.draw();
            let (now, ch, smooth) = (d.now, d.a.font.m.h as f32, d.a.cfg.r#use.smooth_scroll);
            if let Some(p) = d.a.current_mut() {
                // Con la opción, pasa por la mitad de un renglón; sin ella, salta de a uno.
                let pos =
                    ch * (6.0 + 5.0 * (f64::from(t) * 1.3).sin() as f32) + if play.is_none() { ch * 0.45 } else { 0.0 };
                let pos = if smooth { pos } else { (pos / ch).round() * ch };
                p.scroll(pos, ch as usize, false, now);
            }
        }
        Shot::PasteAsk => {
            d.a.cfg.r#use.paste_warning = true;
            d.a.paste(&format!("cd {}\nmake\nmake install\n", tr("proyecto")));
        }
        Shot::CloseAsk => {
            d.say(&format!("{}make\r\n\x1b]133;C\x07", prompt()));
            d.a.close_window();
        }
        Shot::Bell => {
            a.open_tab("/".into(), Vec::new());
            d.draw();
            d.say(&format!("\x1b[32m➜\x1b[0m {hello}"));
            from = corner(&d.a);
            match d.a.cfg.r#use.bell {
                Bell::None => {}
                Bell::Mark => d.a.panes.values_mut().for_each(|p| p.alert = true),
                Bell::Flash => {
                    let t = d.now - 0.06;
                    d.a.panes.values_mut().for_each(|p| p.flash = t);
                }
            }
        }
        Shot::Marks => {
            d.say(&ran("make", tr("listo"), 0));
            d.say(&ran("make test", tr("falló"), 1));
            d.say(prompt());
        }
        Shot::Toolbar => {
            d.say(&ran("ls", "src  docs", 0));
            d.say(prompt());
            d.draw();
            let (x, y) = d.cell(5.0, 0.0);
            let now = d.now;
            d.a.motion(x, y, now);
            spot = (x, y - top);
        }
        Shot::Sticky => {
            let long: String = (1..30).map(|i| format!("{} {i}\n", tr("archivo"))).collect();
            d.say(&ran(&format!("ls {}", tr("fotos")), &long, 0));
            d.say(prompt());
            d.draw();
            let (now, ch) = (d.now, d.a.font.m.h);
            if let Some(p) = d.a.current_mut() {
                p.scroll(ch as f32 * 14.0, ch, false, now);
            }
        }
        Shot::Root => {
            let proc = Proc { name: "bash".into(), root: true, cwd: "/etc".into(), ..Proc::default() };
            if let Some(id) = d.a.tab().map(|t| t.focus) {
                d.a.set_proc(id, proc);
            }
            d.say("\x1b[31m#\x1b[0m ls");
            from = corner(&d.a);
        }
        Shot::Split => {
            d.say(&format!("\x1b[32m➜\x1b[0m {hello}\r\n\x1b[34msrc  docs\x1b[0m"));
            d.a.split(true);
            d.draw();
            d.say(&format!("\x1b[32m➜\x1b[0m {}\r\n\x1b[34m{}\x1b[0m", tr("chau"), tr("fotos")));
        }
    }
    if s != Shot::Blink {
        d.draw();
        if !matches!(d.a.cfg.r#use.bell, Bell::Flash) && s != Shot::Scrollbar {
            d.draw();
        }
    }
    let a = d.a;
    let size = a.size;
    Some((Shown { pix: a.pm?, size, from, spot }, k))
}
