//! The welcome: what is shown when a window opens, before the first command. It is the idea of
//! `fastfetch`, inside the program and drawn.
//!
//! The text is written in the terminal, like any other: it can be selected and copied, and it
//! scrolls up. Underneath it has a drawing with the cards, the logo and the gauges.

use crate::anim::{ease_in_out_cubic, ease_out_back, ease_out_cubic};
use crate::color::Rgba;
use crate::config::{self, Greeting, Logo};
use crate::geom::{Rect, clamp01};
use crate::gfx::{HAlign, Painter, Res, arc_path, box_blur, rrect_path};
use crate::i18n::{self, tr};
use crate::sysinfo::{Facts, Vitals};
use crate::termfont::symbol;
use crate::text::Weight;
use crate::theme::readable;
use crate::trf;
use std::f32::consts::TAU;
use std::fmt::Write;
use std::rc::Rc;
use std::sync::Arc;
use termkyn_vt::Term;
use termkyn_vt::cell::Cell;
use termkyn_vt::image::Image;
use termkyn_vt::term::{Theme, width};
use tiny_skia::{FillRule, Mask, Paint, Path, PathBuilder, PathSegment, Pixmap, Transform};

/// How long the entrance lasts.
pub const ENTER: f64 = 1.1;
/// The widest it gets, in cells.
const MAX_COLS: usize = 104;

/// What it is drawn with: the terminal colors and the font size.
pub struct Ink<'a> {
    pub theme: &'a Theme,
    pub accent: Rgba,
    pub cell: (usize, usize),
}

impl Ink<'_> {
    fn of(c: [u8; 3]) -> Rgba {
        Rgba::rgb8(c[0], c[1], c[2])
    }

    fn fg(&self) -> Rgba {
        Self::of(self.theme.fg)
    }

    fn bg(&self) -> Rgba {
        Self::of(self.theme.bg)
    }

    fn color(&self, i: usize) -> Rgba {
        Self::of(self.theme.palette[i & 15])
    }
}

/// A welcome built for a given size.
pub struct Sheet {
    style: Greeting,
    pub cols: usize,
    pub rows: usize,
    /// Column, row and text with its colors.
    spans: Vec<(usize, usize, String)>,
    facts: Arc<Facts>,
    logo: Option<(char, Rgba)>,
    /// The sides of each pill in the ribbon, and its color.
    pills: Vec<(usize, usize, usize)>,
    hello: String,
    /// The usage at the time it was written, to write it again just the same.
    vitals: Vitals,
}

/// Each system's logo in the icon font, and its color. The name is the `ID` given by
/// `/etc/os-release`.
const BRANDS: &[(&str, char, u32)] = &[
    ("fedora", '\u{f30a}', 0x51a2da),
    ("nobara", '\u{f380}', 0x9b6bf2),
    ("debian", '\u{f306}', 0xd70a53),
    ("ubuntu", '\u{f31b}', 0xe95420),
    ("kubuntu", '\u{f333}', 0x0079c1),
    ("arch", '\u{f303}', 0x1793d1),
    ("archcraft", '\u{f345}', 0x7fc8a9),
    ("arcolinux", '\u{f346}', 0x6790eb),
    ("artix", '\u{f31f}', 0x10a0cc),
    ("manjaro", '\u{f312}', 0x35bf5c),
    ("endeavouros", '\u{f322}', 0x9a63e8),
    ("garuda", '\u{f337}', 0xe0568a),
    ("biglinux", '\u{f347}', 0x3aa0e8),
    ("linuxmint", '\u{f30e}', 0x87cf3e),
    ("pop", '\u{f32a}', 0x48b9c7),
    ("elementary", '\u{f309}', 0x64baff),
    ("zorin", '\u{f32f}', 0x15a6f0),
    ("neon", '\u{f331}', 0x27ae9f),
    ("opensuse", '\u{f314}', 0x73ba25),
    ("suse", '\u{f314}', 0x73ba25),
    ("opensuse-tumbleweed", '\u{f37d}', 0x35b9ab),
    ("opensuse-leap", '\u{f37e}', 0x73ba25),
    ("nixos", '\u{f313}', 0x7ebae4),
    ("gentoo", '\u{f30d}', 0x9a8ec9),
    ("alpine", '\u{f300}', 0x2b8fc0),
    ("postmarketos", '\u{f374}', 0x1fa04a),
    ("void", '\u{f32e}', 0x59a06b),
    ("slackware", '\u{f318}', 0x7a83e8),
    ("solus", '\u{f32d}', 0x5294e2),
    ("kali", '\u{f327}', 0x4a86f5),
    ("parrot", '\u{f329}', 0x15c8dc),
    ("deepin", '\u{f321}', 0x2ca7f8),
    ("devuan", '\u{f307}', 0x8a90c8),
    ("mageia", '\u{f310}', 0x2397d4),
    ("mx", '\u{f33f}', 0x8fb4d9),
    ("guix", '\u{f325}', 0xf0b020),
    ("qubes", '\u{f342}', 0x63a0ff),
    ("vanilla", '\u{f366}', 0xf5c542),
    ("raspbian", '\u{f315}', 0xd8315b),
    ("almalinux", '\u{f31d}', 0x3f9fe0),
    ("rocky", '\u{f32b}', 0x10b981),
    ("centos", '\u{f304}', 0xa14f8c),
    ("rhel", '\u{f316}', 0xee3333),
    ("puppy", '\u{f341}', 0xc8a26a),
    ("tails", '\u{f343}', 0x8a5cc8),
    ("trisquel", '\u{f344}', 0x3f7fe0),
    ("parabola", '\u{f340}', 0x9b7fe8),
    ("hyperbola", '\u{f33a}', 0xa8b0bc),
    ("crystal", '\u{f348}', 0xa872f0),
    ("locos", '\u{f349}', 0xf0b83c),
    ("xerolinux", '\u{f34a}', 0x7f78f0),
    ("lxle", '\u{f33e}', 0x6ab04c),
    ("aosc", '\u{f301}', 0xe0506e),
    ("archlabs", '\u{f31e}', 0x5fa8d8),
    ("openmandriva", '\u{f311}', 0x2f8fd8),
    ("sabayon", '\u{f317}', 0x4f9fe0),
];

/// This system's, or that of the closest one it is related to (`ID_LIKE`).
pub fn brand(ids: &[String]) -> Option<(char, u32)> {
    ids.iter().find_map(|id| BRANDS.iter().find(|b| b.0 == id).map(|b| (b.1, b.2)))
}

const TUX: (char, u32) = ('\u{f31a}', 0xf0b429);

fn logo(choice: Logo, facts: &Facts) -> Option<(char, Rgba)> {
    let (c, v) = match choice {
        Logo::System => brand(&facts.ids).unwrap_or(TUX),
        Logo::Tux => TUX,
        Logo::Own => return None,
    };
    Some((c, crate::theme::hex(v)))
}

/// A size in bytes, in the unit that keeps it short: “8.6 GB”, “1.8 TB”.
fn bytes(v: u64) -> (String, &'static str) {
    let gb = v as f32 / (1u64 << 30) as f32;
    if gb >= 1000.0 {
        (i18n::number(gb / 1024.0), "TB")
    } else if gb >= 100.0 {
        (format!("{gb:.0}"), "GB")
    } else {
        (i18n::number(gb), "GB")
    }
}

/// “8.6 of 15.5 GB”.
fn share((used, total): (u64, u64)) -> String {
    let ((a, ua), (b, ub)) = (bytes(used), bytes(total));
    let a = if ua == ub { a } else { format!("{a} {ua}") };
    trf!("{} of {}", a, format!("{b} {ub}"))
}

fn part((used, total): (u64, u64)) -> f32 {
    if total == 0 { 0.0 } else { used as f32 / total as f32 }
}

/// How long it has been on: “3 d 4 h”, “2 h 10 min”, “5 min”.
fn since(s: u64) -> String {
    let (d, h, m) = (s / 86400, s / 3600 % 24, s / 60 % 60);
    if d > 0 {
        trf!("{} d {} h##days and hours", d, h)
    } else if h > 0 {
        format!("{h} h {m} min")
    } else {
        format!("{m} min")
    }
}

fn cells(s: &str) -> usize {
    s.chars().map(width).sum()
}

/// Cuts at `max` cells, with an ellipsis.
fn fit(s: &str, max: usize) -> String {
    if cells(s) <= max {
        return s.into();
    }
    let mut out = String::new();
    let mut n = 1;
    for c in s.chars() {
        n += width(c);
        if n > max {
            break;
        }
        out.push(c);
    }
    out.truncate(out.trim_end().len());
    out + "…"
}

/// A fact: icon, color, name and value.
struct Fact {
    icon: char,
    color: usize,
    label: &'static str,
    value: String,
}

fn list(f: &Facts, v: &Vitals, logo: char, all: bool) -> Vec<Fact> {
    let packages: Vec<String> =
        f.packages.iter().map(|(k, n)| format!("{} {k}", i18n::count(u32::try_from(*n).unwrap_or(u32::MAX)))).collect();
    let cpu = if f.cpu.is_empty() || f.cores == 0 {
        f.cpu.clone()
    } else {
        trf!("{} ({} threads)##of the processor", f.cpu, f.cores)
    };
    let mut out = vec![
        ('\0', logo, 4, tr("System##operating"), f.os.clone()),
        ('\0', '\u{f108}', 5, tr("Machine##the computer"), f.machine.clone()),
        ('\0', '\u{f2d2}', 6, tr("Desktop"), f.desktop.clone()),
        ('\0', '\u{f013}', 3, tr("Kernel"), f.kernel.clone()),
        ('\0', '\u{f2db}', 1, tr("Processor"), cpu),
        ('\0', '\u{f08ae}', 2, tr("Graphics##video card"), f.gpus.join(", ")),
        ('\0', '\u{f26c}', 4, tr("Displays"), f.screens.clone()),
        ('\0', '\u{f187}', 5, tr("Packages"), packages.join(" · ")),
        ('+', '\u{f120}', 6, tr("Shell"), f.shell.clone()),
        ('+', '\u{f017}', 3, tr("Uptime##the computer"), if v.uptime > 0 { since(v.uptime) } else { String::new() }),
        ('+', '\u{f035b}', 1, tr("Memory"), if v.memory.1 > 0 { share(v.memory) } else { String::new() }),
        ('+', '\u{f0a0}', 2, tr("Disk"), if v.disk.1 > 0 { share(v.disk) } else { String::new() }),
    ];
    out.retain(|(extra, .., value)| !value.is_empty() && (all || *extra == '\0'));
    out.into_iter().map(|(_, icon, color, label, value)| Fact { icon, color, label, value }).collect()
}

/// Good morning, good afternoon or good evening.
fn greeting(hour: u32, user: &str) -> String {
    let t = match hour {
        5..=12 => tr("Good morning"),
        13..=19 => tr("Good afternoon"),
        _ => tr("Good evening"),
    };
    if user.is_empty() { t.into() } else { format!("{t}, {user}") }
}

/// The card measurements, in cells: the width of the logo card, and that of each fact's name.
const LOGO_COLS: usize = 22;

impl Sheet {
    /// Builds it for a terminal of `size`. If the chosen one doesn't fit, a smaller one; `None`:
    /// none does. `hour`: the clock's.
    pub fn new(cfg: &config::Welcome, f: &Arc<Facts>, v: &Vitals, size: (usize, usize), hour: u32) -> Option<Sheet> {
        let (cols, rows) = (size.0.min(MAX_COLS), size.1);
        let fits = |s: Greeting| {
            let (c, r) = match s {
                Greeting::Cards => (68, 19),
                Greeting::Classic => (62, 21),
                Greeting::Dials => (56, 14),
                Greeting::Banner => (48, 13),
                Greeting::Ribbon => (30, 8),
                Greeting::None => return false,
            };
            cols >= c && rows >= r
        };
        let style = match cfg.style {
            Greeting::None => return None,
            s => [s, Greeting::Dials, Greeting::Ribbon].into_iter().find(|s| fits(*s))?,
        };
        let s = Sheet {
            style,
            cols,
            rows: 0,
            spans: Vec::new(),
            facts: f.clone(),
            logo: logo(cfg.logo, f),
            pills: Vec::new(),
            hello: greeting(hour, &f.user),
            vitals: *v,
        };
        Some(s.write())
    }

    fn write(mut self) -> Sheet {
        let v = self.vitals;
        match self.style {
            Greeting::Cards => self.cards(&v),
            Greeting::Classic => self.classic(&v),
            Greeting::Dials => self.dials(),
            Greeting::Banner => self.rows = 8,
            _ => self.ribbon(&v),
        }
        self
    }

    /// The same one, for a terminal that now has `cols` columns. `None`: won't fit even squeezed.
    pub fn fitted(&self, cols: usize) -> Option<Sheet> {
        let least = match self.style {
            Greeting::Cards | Greeting::Classic => 50,
            Greeting::Dials => 40,
            _ => 30,
        };
        (cols >= least).then(|| {
            let s = Sheet {
                style: self.style,
                cols: cols.min(MAX_COLS),
                rows: 0,
                spans: Vec::new(),
                facts: self.facts.clone(),
                logo: self.logo,
                pills: Vec::new(),
                hello: self.hello.clone(),
                vitals: self.vitals,
            };
            s.write()
        })
    }

    /// Its rows, as they end up in the terminal.
    pub fn cells(&self) -> Vec<Vec<Cell>> {
        let mut t = Term::new(self.cols, self.rows + 2, 0);
        t.feed(self.ansi().as_bytes());
        (0..self.rows).map(|y| t.grid.row(y).cells.clone()).collect()
    }

    fn put(&mut self, col: usize, row: usize, text: String) {
        self.spans.push((col, row, text));
    }

    fn who(&self, max: usize) -> String {
        let f = &self.facts;
        fit(
            &[f.user.as_str(), f.host.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("@"),
            max,
        )
    }

    fn mark(&self) -> char {
        self.logo.map_or('\u{f120}', |l| l.0)
    }

    /// The facts, one per row, starting at column `x`.
    fn facts_at(&mut self, x: usize, y: usize, facts: &[Fact], classic: bool) {
        let label_w = facts.iter().map(|f| cells(f.label)).max().unwrap_or(0) + 2;
        for (i, f) in facts.iter().enumerate() {
            let (c, y) = (f.color, y + i);
            // In the classic one all the names are the same color.
            let c = if classic { 4 } else { c };
            self.put(x, y, format!("\x1b[3{c}m{}", f.icon));
            self.put(x + 3, y, format!("{}{}", if classic { "\x1b[1;34m" } else { "\x1b[2m" }, f.label));
            let at = x + 3 + label_w;
            let room = self.cols.saturating_sub(at + 2);
            self.put(at, y, fit(&f.value, room));
        }
    }

    fn cards(&mut self, v: &Vitals) {
        let facts = list(&self.facts, v, self.mark(), false);
        let n = facts.len().max(6);
        self.facts_at(LOGO_COLS + 3, 1 + (n - facts.len()) / 2, &facts, false);
        let who = self.who(LOGO_COLS - 4);
        self.put((LOGO_COLS - cells(&who)) / 2, n, format!("\x1b[1m{who}"));
        self.rows = n + 5;
    }

    fn classic(&mut self, v: &Vitals) {
        let facts = list(&self.facts, v, self.mark(), true);
        let x = LOGO_COLS + 6;
        let who = self.who(self.cols - x - 2);
        self.put(x, 1, format!("\x1b[1;34m{who}"));
        self.facts_at(x, 3, &facts, true);
        self.rows = facts.len() + 6;
    }

    fn dials(&mut self) {
        let f = &self.facts;
        let parts: Vec<&str> =
            [&f.os, &f.desktop, &f.kernel].into_iter().filter(|s| !s.is_empty()).map(String::as_str).collect();
        // Whatever fits, whole.
        let mut n = parts.len();
        while n > 1 && cells(&parts[..n].join("  ·  ")) + 5 > self.cols {
            n -= 1;
        }
        let text = fit(&parts[..n].join("  ·  "), self.cols - 5);
        let text = text.replace('·', "\x1b[90m·\x1b[0m");
        let icon = self.mark();
        self.put(2, 1, format!("\x1b[34m{icon}"));
        self.put(5, 1, text);
        self.rows = 9;
    }

    fn ribbon(&mut self, v: &Vitals) {
        let f = self.facts.clone();
        let items = [
            (self.mark(), 4, f.os.split(" (").next().unwrap_or_default().to_string()),
            ('\u{f2d2}', 6, f.desktop.clone()),
            ('\u{f035b}', 5, if v.memory.1 > 0 { share(v.memory) } else { String::new() }),
            ('\u{f0a0}', 2, if v.disk.1 > 0 { share(v.disk) } else { String::new() }),
            ('\u{f017}', 3, if v.uptime > 0 { since(v.uptime) } else { String::new() }),
        ];
        let mut x = 0;
        for (icon, c, text) in items.into_iter().filter(|(.., t)| !t.is_empty()) {
            let w = cells(&text) + 7;
            if x + w > self.cols {
                continue;
            }
            self.pills.push((x, w, c));
            self.put(x + 2, 1, format!("\x1b[3{c}m{icon}"));
            self.put(x + 5, 1, text);
            x += w + 1;
        }
        self.rows = 3;
    }

    /// What is written to the terminal: it leaves the cursor below everything.
    pub fn ansi(&self) -> String {
        let mut spans: Vec<&(usize, usize, String)> = self.spans.iter().collect();
        spans.sort_by_key(|(x, y, _)| (*y, *x));
        let mut out = String::from("\x1b[?7l");
        let mut at = 0;
        for (x, y, text) in spans {
            while at < *y {
                out.push_str("\r\n");
                at += 1;
            }
            let _ = write!(out, "\x1b[{}G{text}\x1b[0m", x + 1);
        }
        // The cards reach the very bottom: one row of breathing room.
        let air = usize::from(matches!(self.style, Greeting::Cards | Greeting::Dials));
        while at < self.rows + air {
            out.push_str("\r\n");
            at += 1;
        }
        out + "\x1b[?7h"
    }

    /// Does it show something that changes?
    pub fn lively(&self) -> bool {
        matches!(self.style, Greeting::Cards | Greeting::Dials | Greeting::Banner)
    }

    /// The drawing that goes under the text, `t` seconds after it appeared.
    pub fn draw(&self, res: &mut Res, ink: &Ink, v: &Vitals, t: f64) -> Option<Rc<Image>> {
        let (cw, ch) = (ink.cell.0 as f32, ink.cell.1 as f32);
        let (w, h) = (self.cols * ink.cell.0, self.rows * ink.cell.1);
        let mut pm = Pixmap::new(w as u32, h as u32)?;
        let mut p = Painter::new(pm.as_mut(), 1.0, res);
        let b = Brush { cw, ch, ink, t: (t / ENTER).clamp(0.0, 1.0) as f32, v, sheet: self };
        match self.style {
            Greeting::Cards => b.cards(&mut p),
            Greeting::Classic => b.classic(&mut p),
            Greeting::Dials => b.dials(&mut p),
            Greeting::Banner => b.banner(&mut p),
            _ => b.ribbon(&mut p),
        }
        drop(p);
        let mut rgba = pm.take();
        // The terminal's images have the red first and don't have the opacity applied.
        // (With the divisions already done: it is half a million pixels per frame.)
        let inverse: [u32; 256] =
            std::array::from_fn(|a| if a == 0 { 0 } else { ((255 << 16) + a as u32 / 2) / a as u32 });
        for px in rgba.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
            let a = px[3];
            if a != 0 && a != 255 {
                let k = inverse[usize::from(a)];
                for c in &mut px[..3] {
                    *c = ((u32::from(*c) * k + (1 << 15)) >> 16).min(255) as u8;
                }
            }
        }
        Some(Rc::new(Image::new(w as u32, h as u32, rgba)))
    }
}

/// A gauge: name, written value, how much (0 to 1) and its color.
struct Meter {
    icon: &'static str,
    label: &'static str,
    value: String,
    k: Option<f32>,
    color: Rgba,
}

struct Brush<'a> {
    cw: f32,
    ch: f32,
    ink: &'a Ink<'a>,
    /// From 0 to 1: how much of the entrance has passed.
    t: f32,
    v: &'a Vitals,
    sheet: &'a Sheet,
}

impl Brush<'_> {
    /// The progress of something that comes in `late` after the first one.
    fn step(&self, late: f32) -> f32 {
        ease_out_cubic(clamp01((self.t - late) / 0.55))
    }

    fn meters(&self) -> Vec<Meter> {
        let v = self.v;
        let c = |i| self.ink.color(i);
        // When space is low, in red.
        let hot = |k: f32, base: Rgba, top: f32| if k >= top { c(1) } else { base };
        let mut out = vec![
            Meter {
                icon: "cube",
                label: tr("Processor"),
                value: if self.sheet.facts.cores > 0 {
                    trf!("{} threads##of the processor", self.sheet.facts.cores)
                } else {
                    String::new()
                },
                k: Some(v.cpu.unwrap_or(0.0)),
                color: hot(v.cpu.unwrap_or(0.0), c(4), 0.9),
            },
            Meter {
                icon: "layers",
                label: tr("Memory"),
                value: share(v.memory),
                k: Some(part(v.memory)),
                color: hot(part(v.memory), c(5), 0.9),
            },
            Meter {
                icon: "server",
                label: tr("Disk"),
                value: share(v.disk),
                k: Some(part(v.disk)),
                color: hot(part(v.disk), c(6), 0.9),
            },
        ];
        if let Some((k, plugged)) = v.battery {
            let color = if k < 0.2 && !plugged { c(1) } else { c(2) };
            let value = if plugged { tr("plugged in##the battery") } else { tr("in use##the battery") };
            out.push(Meter { icon: "bolt", label: tr("Battery"), value: value.into(), k: Some(k), color });
        } else {
            let label = tr("Uptime##the computer");
            out.push(Meter { icon: "clock", label, value: since(v.uptime), k: None, color: c(3) });
        }
        out
    }

    fn card(&self, p: &mut Painter, r: Rect) {
        let fg = self.ink.fg();
        let rad = self.ch * 0.5;
        p.fill_rrect_vgrad(r, rad, fg.with_alpha(0.075), fg.with_alpha(0.035));
        p.stroke_rrect(r.inset(0.5), rad - 0.5, 1.0, fg.with_alpha(0.10));
    }

    /// The system's logo (or Termkyn's): the light comes in from the top left.
    fn logo(&self, p: &mut Painter, r: Rect) {
        let (c, k) = (self.logo_color(), ease_out_back(clamp01(self.t / 0.6)).max(0.0));
        let r = r.scale_about_center(0.72 + 0.28 * k);
        let [light, mid, shade] = shades(c);
        p.alpha = clamp01(self.t / 0.3);
        let glow = mid.mix(shade, 0.35).with_alpha(if self.ink.bg().is_dark() { 0.80 } else { 0.55 });
        let Some(path) = self.sheet.logo.and_then(|(g, _)| symbol(g, r)) else {
            if let Some(path) = rrect_path(own_box(r), r.h * 0.16) {
                halo(p, &path, r, glow);
            }
            own_logo(p, r, c);
            p.alpha = 1.0;
            return;
        };
        halo(p, &path, r, glow);
        let (from, to) = ((r.x + r.w * 0.18, r.y), (r.right() - r.w * 0.18, r.bottom()));
        if let Some(g) = p.lgrad(from, to, &[(0.0, light), (0.48, mid), (1.0, shade)]) {
            p.fill_path_grad(&path, &g);
        }
        p.glow_in(&path, (r.x + r.w * 0.30, r.y + r.h * 0.06), r.w * 0.72, Rgba::WHITE.with_alpha(0.17));
        p.alpha = 1.0;
    }

    fn logo_color(&self) -> Rgba {
        let c = self.sheet.logo.map_or(self.ink.accent, |l| l.1);
        readable(c, self.ink.bg(), 3.0)
    }

    /// A ring that fills up, from the color to a lighter version of it.
    fn ring(&self, p: &mut Painter, at: (f32, f32), r: f32, width: f32, (from, sweep): (f32, f32), k: f32, c: Rgba) {
        let (x, y) = at;
        let fg = self.ink.fg();
        if let Some(path) = arc_path(x, y, r, from, sweep) {
            p.stroke_path_round(&path, width, fg.with_alpha(0.11));
        }
        if k <= 0.004 {
            return;
        }
        let full = sweep * k.min(1.0);
        // In small pieces, so the color changes along the way; they barely overlap.
        let n = (full.abs() * r / 3.0).ceil().clamp(1.0, 90.0) as usize;
        let step = full / n as f32;
        let (dark, light) = (c.darken(0.12), c.lighten(0.28));
        for i in 0..n {
            let col = dark.mix(light, i as f32 / n as f32);
            let a = from + step * i as f32;
            if i == 0 || i + 1 == n {
                if let Some(path) = arc_path(x, y, r, a, step) {
                    p.stroke_path_round(&path, width, col);
                }
            } else {
                p.arc(x, y, r, a, step * 1.25, width, col);
            }
        }
    }

    fn cards(&self, p: &mut Painter) {
        let (cw, ch) = (self.cw, self.ch);
        let n = self.sheet.rows as f32 - 5.0;
        let w = self.sheet.cols as f32 * cw;
        let gap = (ch * 0.4).round();
        let tall = Rect::new(0.0, ch * 0.4, 0.0, (n + 1.2) * ch);
        let a = Rect::new(0.0, tall.y, LOGO_COLS as f32 * cw - gap * 0.5, tall.h);
        let b = Rect::new(a.right() + gap, tall.y, w - a.right() - gap, tall.h);
        let c = self.logo_color();
        p.alpha = self.step(0.0);
        self.card(p, b);
        self.card(p, a);
        let [light, _, shade] = shades(c);
        if let (Some(path), Some(g)) = (
            rrect_path(a, ch * 0.5),
            p.lgrad(
                (a.x, a.y),
                (a.right(), a.bottom()),
                &[(0.0, light.with_alpha(0.20)), (1.0, shade.with_alpha(0.10))],
            ),
        ) {
            p.fill_path_grad(&path, &g);
        }
        p.alpha = 1.0;
        let size = (a.h - ch * 2.6).min(a.w * 0.62);
        // The glow, without leaving the card.
        p.set_clip(Some(a.inset(1.0)));
        self.logo(p, Rect::centered(a.cx(), a.y + (a.h - ch * 1.3) * 0.5 + ch * 0.1, size, size));
        p.set_clip(None);
        // At the bottom, the gauges.
        let m = self.meters();
        let y = a.bottom() + gap;
        let h = (self.sheet.rows as f32 * ch - y - 1.0).min(ch * 3.1);
        let each = (w - gap * (m.len() as f32 - 1.0)) / m.len() as f32;
        for (i, m) in m.iter().enumerate() {
            let k = self.step(0.12 + i as f32 * 0.08);
            let r = Rect::new(i as f32 * (each + gap), y + (1.0 - k) * ch * 0.4, each, h);
            p.alpha = k;
            self.card(p, r);
            self.meter(p, r, m, 0.2 + i as f32 * 0.08);
            p.alpha = 1.0;
        }
    }

    /// A small gauge: the ring on the left and the text next to it.
    fn meter(&self, p: &mut Painter, r: Rect, m: &Meter, late: f32) {
        let ch = self.ch;
        let rad = (r.h * 0.5 - ch * 0.42).max(4.0);
        let (x, y) = (r.x + ch * 0.45 + rad + ch * 0.12, r.cy());
        let fg = self.ink.fg();
        let k = m.k.unwrap_or(1.0) * ease_in_out_cubic(clamp01((self.t - late) / 0.55));
        self.ring(p, (x, y), rad, ch * 0.2, (0.0, TAU), k, if m.k.is_some() { m.color } else { m.color.fade(0.55) });
        match m.k {
            Some(k) => {
                let t = i18n::percent(k * 100.0);
                p.text_in(&t, Rect::centered(x, y, rad * 2.0, ch), ch * 0.5, Weight::Bold, fg, HAlign::Center);
            }
            None => p.glyph(m.icon, Rect::centered(x, y, ch * 0.95, ch * 0.95), readable(m.color, self.ink.bg(), 3.0)),
        }
        let tx = x + rad + ch * 0.55;
        let room = r.right() - tx - ch * 0.3;
        if room < ch * 2.0 {
            return;
        }
        let label = p.ellipsize(m.label, ch * 0.62, Weight::Regular, room);
        let value = p.ellipsize(&m.value, ch * 0.66, Weight::Bold, room);
        let line = |dy: f32| Rect::new(tx, y + dy, room, ch * 0.9);
        p.text_in(&label, line(-ch * 0.92), ch * 0.62, Weight::Regular, fg.with_alpha(0.62), HAlign::Left);
        p.text_in(&value, line(0.0), ch * 0.66, Weight::Bold, fg, HAlign::Left);
    }

    fn classic(&self, p: &mut Painter) {
        let (cw, ch) = (self.cw, self.ch);
        let x = (LOGO_COLS + 6) as f32 * cw;
        let h = self.sheet.rows as f32 * ch;
        let size = (LOGO_COLS as f32 * cw * 0.80).min(h * 0.60);
        self.logo(p, Rect::centered((LOGO_COLS as f32 * 0.5 + 1.0) * cw, h * 0.47, size, size));
        // The line under the name fades away.
        let k = self.step(0.1);
        let r = Rect::new(x, ch * 2.4, (self.sheet.cols as f32 * cw - x) * 0.72 * k, (ch * 0.1).max(1.5));
        let c = self.logo_color();
        if let (Some(path), Some(g)) =
            (rrect_path(r, r.h * 0.5), p.hgrad(r.x, r.right(), &[(0.0, c), (1.0, c.with_alpha(0.0))]))
        {
            p.fill_path_grad(&path, &g);
        }
        // The terminal colors.
        let y = h - ch * 1.35;
        for i in 0..16 {
            let k = ease_out_back(clamp01((self.t - 0.15 - i as f32 * 0.025) / 0.3)).max(0.0);
            let d = ch * 0.62;
            let at = x + d * 0.5 + i as f32 * d * 1.35;
            p.fill_circle(at, y, d * 0.5 * k, self.ink.color(i));
            p.arc(at, y, d * 0.5 * k, 0.0, TAU, 1.0, self.ink.fg().with_alpha(0.16));
        }
    }

    fn dials(&self, p: &mut Painter) {
        let (cw, ch) = (self.cw, self.ch);
        let w = self.sheet.cols as f32 * cw;
        let head = Rect::new(0.0, ch * 0.6, w, ch * 1.8);
        p.alpha = self.step(0.0);
        self.card(p, head);
        p.alpha = 1.0;
        let m = self.meters();
        let gap = (ch * 0.4).round();
        let each = (w - gap * (m.len() as f32 - 1.0)) / m.len() as f32;
        let y = head.bottom() + gap;
        let h = self.sheet.rows as f32 * ch - y - 1.0;
        let fg = self.ink.fg();
        for (i, m) in m.iter().enumerate() {
            let k = self.step(0.08 + i as f32 * 0.08);
            let r = Rect::new(i as f32 * (each + gap), y + (1.0 - k) * ch * 0.5, each, h);
            p.alpha = k;
            self.card(p, r);
            let rad = (r.w * 0.5 - ch * 0.5).min((r.h - ch * 2.6) * 0.58);
            let (x, cy) = (r.cx(), r.y + ch * 0.5 + rad);
            let fill = m.k.unwrap_or(1.0) * ease_in_out_cubic(clamp01((self.t - 0.15 - i as f32 * 0.08) / 0.6));
            p.glow(x, cy, rad * 1.1, m.color.with_alpha(0.10));
            let color = if m.k.is_some() { m.color } else { m.color.fade(0.55) };
            self.ring(p, (x, cy), rad, ch * 0.3, (-TAU * 0.375, TAU * 0.75), fill, color);
            match m.k {
                Some(k) => {
                    let t = i18n::percent(k * 100.0);
                    let tr = Rect::centered(x, cy, rad * 2.0, ch * 1.4);
                    p.text_in(&t, tr, ch * 0.95, Weight::Bold, fg, HAlign::Center);
                }
                None => {
                    p.glyph(m.icon, Rect::centered(x, cy, ch * 1.5, ch * 1.5), readable(m.color, self.ink.bg(), 3.0))
                }
            }
            let line = |up: f32| Rect::new(r.x + ch * 0.2, r.bottom() - ch * up, r.w - ch * 0.4, ch);
            let label = p.ellipsize(m.label, ch * 0.62, Weight::Regular, r.w - ch * 0.4);
            let value = p.ellipsize(&m.value, ch * 0.64, Weight::Bold, r.w - ch * 0.4);
            p.text_in(&label, line(1.95), ch * 0.62, Weight::Regular, fg.with_alpha(0.62), HAlign::Center);
            p.text_in(&value, line(1.12), ch * 0.64, Weight::Bold, fg, HAlign::Center);
            p.alpha = 1.0;
        }
    }

    fn banner(&self, p: &mut Painter) {
        let ch = self.ch;
        let w = self.sheet.cols as f32 * self.cw;
        let r = Rect::new(0.0, ch * 0.4, w, self.sheet.rows as f32 * ch - ch * 0.8);
        let rad = ch * 0.7;
        // White has to be readable on any color.
        let deep = |mut c: Rgba| {
            for _ in 0..24 {
                if c.contrast(&Rgba::WHITE) >= 4.6 {
                    break;
                }
                c = c.darken(0.06);
            }
            c
        };
        let base = self.sheet.logo.map_or(self.ink.accent, |l| l.1);
        let [hue, s, l] = base.to_hsl();
        let (a, b) = (deep(base), deep(Rgba::from_hsl(hue + 48.0, s.max(0.35), l)));
        let k = self.step(0.0);
        p.alpha = k;
        let Some(shape) = rrect_path(r, rad) else { return };
        if let Some(g) = p.hgrad(r.x, r.right(), &[(0.0, a), (1.0, b)]) {
            p.fill_path_grad(&shape, &g);
        }
        // Some hills coming in from below, without spilling out of the corners.
        self.hills(p, r, rad, 1.0 - k);
        let logo = Rect::centered(r.right() - r.h * 0.62, r.cy(), r.h * 0.62, r.h * 0.62);
        let grow = ease_out_back(clamp01(self.t / 0.6)).max(0.0);
        let spot = logo.scale_about_center(0.7 + 0.3 * grow);
        match self.sheet.logo.and_then(|(g, _)| symbol(g, spot)) {
            Some(path) => {
                halo(p, &path, spot, Rgba::WHITE.with_alpha(0.34));
                let tint = Rgba::WHITE.mix(shades(base)[0], 0.38);
                let to = (spot.right() - spot.w * 0.18, spot.bottom());
                if let Some(g) = p.lgrad((spot.x + spot.w * 0.18, spot.y), to, &[(0.35, Rgba::WHITE), (1.0, tint)]) {
                    p.fill_path_grad(&path, &g);
                }
            }
            None => own_logo(p, spot, Rgba::WHITE),
        }
        let x = r.x + ch * 1.1;
        let room = logo.x - x - ch;
        let hello = p.ellipsize(&self.sheet.hello, ch * 1.45, Weight::Bold, room);
        let slide = (1.0 - self.step(0.08)) * ch;
        let line = |y: f32, h: f32| Rect::new(x - slide, r.y + y * ch, room, h * ch);
        p.text_in(&hello, line(0.75, 1.9), ch * 1.45, Weight::Bold, Rgba::WHITE, HAlign::Left);
        let f = &self.sheet.facts;
        let about: Vec<&str> = [&f.os, &f.desktop].into_iter().filter(|s| !s.is_empty()).map(String::as_str).collect();
        let about = p.ellipsize(&about.join("  ·  "), ch * 0.72, Weight::Regular, room);
        p.text_in(&about, line(2.6, 1.0), ch * 0.72, Weight::Regular, Rgba::WHITE.with_alpha(0.86), HAlign::Left);
        // The current usage, in pills.
        let mut at = x;
        let y = r.bottom() - ch * 2.15;
        for (i, m) in self.meters().iter().enumerate() {
            let t = m.k.map_or_else(|| m.value.clone(), |k| i18n::percent(k * 100.0));
            let tw = p.measure(&t, ch * 0.62, Weight::Bold);
            let bw = tw + ch * 1.95;
            if at + bw > logo.x - ch * 0.4 {
                break;
            }
            let k = self.step(0.15 + i as f32 * 0.07);
            p.alpha = k;
            let c = Rect::new(at, y + (1.0 - k) * ch * 0.5, bw, ch * 1.35);
            p.fill_rrect(c, c.h * 0.5, Rgba::BLACK.with_alpha(0.22));
            p.glyph(m.icon, Rect::centered(c.x + ch * 0.75, c.cy(), ch * 0.72, ch * 0.72), Rgba::WHITE);
            let tr = Rect::new(c.x + ch * 1.3, c.y, tw + 2.0, c.h);
            p.text_in(&t, tr, ch * 0.62, Weight::Bold, Rgba::WHITE, HAlign::Left);
            at += bw + ch * 0.4;
        }
        p.alpha = 1.0;
    }

    fn hills(&self, p: &mut Painter, r: Rect, rad: f32, down: f32) {
        let (w, h) = (r.w.ceil() as u32, r.h.ceil() as u32);
        let (Some(mut pm), Some(mut mask)) = (Pixmap::new(w, h), Mask::new(w, h)) else { return };
        let Some(round) = rrect_path(Rect::new(0.0, 0.0, r.w, r.h), rad) else { return };
        {
            let mut q = Painter::new(pm.as_mut(), 1.0, p.res);
            for (i, (y, amp, len)) in [(0.52, 0.16, 1.3), (0.70, 0.13, 0.9), (0.86, 0.09, 1.7)].into_iter().enumerate()
            {
                let mut b = PathBuilder::new();
                b.move_to(0.0, r.h);
                for k in 0..=40 {
                    let x = k as f32 / 40.0;
                    let up = (x * TAU * len + i as f32 * 2.1).sin() * amp;
                    b.line_to(x * r.w, r.h * (y + up + down * (0.3 + 0.2 * i as f32)));
                }
                b.line_to(r.w, r.h);
                b.close();
                if let Some(path) = b.finish() {
                    q.fill_path(&path, Rgba::WHITE.with_alpha(0.07));
                }
            }
        }
        mask.fill_path(&round, FillRule::Winding, true, Transform::identity());
        pm.apply_mask(&mask);
        p.image(&pm, r, 1.0);
    }

    fn ribbon(&self, p: &mut Painter) {
        let (cw, ch) = (self.cw, self.ch);
        for (i, (x, w, c)) in self.sheet.pills.iter().enumerate() {
            let k = self.step(i as f32 * 0.09);
            let full = Rect::new(*x as f32 * cw, ch * 0.72, *w as f32 * cw, ch * 1.56);
            let r = Rect::new(full.x, full.y, full.w * (0.6 + 0.4 * k), full.h);
            let c = self.ink.color(*c);
            p.alpha = k;
            p.fill_rrect(r, r.h * 0.5, c.with_alpha(0.16));
            p.stroke_rrect(r.inset(0.5), r.h * 0.5, 1.0, c.with_alpha(0.35));
            p.alpha = 1.0;
        }
    }
}

/// The light, the color and the shadow of a mark. With white and black it looks washed out:
/// here the hue shifts too, cool ones toward blue in the shadow and warm ones toward red.
fn shades(c: Rgba) -> [Rgba; 3] {
    let [h, s, l] = c.to_hsl();
    let turn = if (60.0..240.0).contains(&h) { 1.0 } else { -1.0 };
    let light = Rgba::from_hsl(h - 13.0 * turn, (s * 1.08).min(1.0), l + (1.0 - l) * 0.24);
    let shade = Rgba::from_hsl(h + 14.0 * turn, s * 0.90, l * 0.74);
    [light, c, shade]
}

/// The glow of a figure: its own silhouette blurred, a bit lower. The inside has none: through
/// the holes in the drawing it would look dirty.
fn halo(p: &mut Painter, path: &Path, r: Rect, c: Rgba) {
    // It must not reach the edge of the drawing, where it would be cut off.
    let far = (r.h * 0.30).min(r.x - 1.0).floor();
    if far < 3.0 || c.a <= 0.0 {
        return;
    }
    // It is a blob: making it small and stretching it is enough.
    const STEP: f32 = 4.0;
    let down = r.h * 0.05;
    let (x, y) = ((r.x - far).floor(), (r.y - far).floor());
    let (w, h) = (((r.w + far * 2.0) / STEP).ceil() + 1.0, ((r.h + far * 2.0 + down) / STEP).ceil() + 1.0);
    let (Some(mut small), Some(mut full)) =
        (Pixmap::new(w as u32, h as u32), Pixmap::new((w * STEP) as u32, (h * STEP) as u32))
    else {
        return;
    };
    // Each contour separately: that way the holes end up filled.
    let mut whole = Vec::new();
    let mut b = PathBuilder::new();
    for s in path.segments() {
        match s {
            PathSegment::MoveTo(a) => {
                whole.extend(std::mem::take(&mut b).finish());
                b.move_to(a.x, a.y);
            }
            PathSegment::LineTo(a) => b.line_to(a.x, a.y),
            PathSegment::QuadTo(m, a) => b.quad_to(m.x, m.y, a.x, a.y),
            PathSegment::CubicTo(m, n, a) => b.cubic_to(m.x, m.y, n.x, n.y, a.x, a.y),
            PathSegment::Close => b.close(),
        }
    }
    whole.extend(b.finish());
    let ink = Paint { anti_alias: true, ..Paint::default() };
    let shrink = Transform::from_translate(-x, down - y).post_scale(1.0 / STEP, 1.0 / STEP);
    for c in &whole {
        small.fill_path(c, &ink, FillRule::Winding, shrink, None);
    }
    let mut soft: Vec<u8> = small.pixels().iter().map(|p| p.alpha()).collect();
    box_blur(&mut soft, w as usize, h as usize, (far / STEP / 1.5).round().max(2.0) as usize);
    for (px, a) in small.pixels_mut().iter_mut().zip(soft) {
        let [x, y, z, a] = c.fade(f32::from(a) / 255.0).premul8();
        *px = tiny_skia::PremultipliedColorU8::from_rgba(x.min(a), y.min(a), z.min(a), a).unwrap_or(*px);
    }
    let smooth = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
    full.draw_pixmap(0, 0, small.as_ref(), &smooth, Transform::from_scale(STEP, STEP), None);
    // Only what is fully covered: the figure's antialiased edge rests on the glow.
    let Some(mut inside) = Mask::new(full.width(), full.height()) else { return };
    for c in &whole {
        inside.fill_path(c, FillRule::Winding, true, Transform::from_translate(-x, -y));
    }
    for (px, m) in full.pixels_mut().iter_mut().zip(inside.data()) {
        if *m == 255 {
            *px = tiny_skia::PremultipliedColorU8::TRANSPARENT;
        }
    }
    p.image(&full, Rect::new(x, y, w * STEP, h * STEP), 1.0);
}

fn own_box(r: Rect) -> Rect {
    Rect::centered(r.cx(), r.cy(), r.w, r.h * 0.84)
}

/// Termkyn's: a window with the prompt sign.
fn own_logo(p: &mut Painter, r: Rect, c: Rgba) {
    let b = own_box(r);
    let t = r.h * 0.075;
    p.fill_rrect(b, r.h * 0.16, c.fade(0.18));
    p.stroke_rrect(b.inset(t * 0.5), r.h * 0.14, t, c);
    let at = |x: f32, y: f32| (b.x + b.w * x, b.y + b.h * y);
    let ((ax, ay), (bx, by), (cx, cy)) = (at(0.24, 0.32), at(0.42, 0.52), at(0.24, 0.72));
    p.line_round(ax, ay, bx, by, t * 1.2, c);
    p.line_round(bx, by, cx, cy, t * 1.2, c);
    let ((ax, ay), (bx, by)) = (at(0.52, 0.72), at(0.76, 0.72));
    p.line_round(ax, ay, bx, by, t * 1.2, c);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The logo comes from what the system it is opened on says, not from where it was built.
    #[test]
    fn each_system_with_its_logo() {
        let d = std::env::temp_dir().join(format!("termkyn-logos-{}", std::process::id()));
        std::fs::create_dir_all(d.join("etc")).unwrap();
        let of = |os: &str| {
            std::fs::write(d.join("etc/os-release"), os).unwrap();
            let facts = Facts { ids: crate::sysinfo::ids(&d), ..Facts::default() };
            logo(Logo::System, &facts).unwrap().0
        };
        assert_eq!(of("ID=fedora\n"), '\u{f30a}');
        assert_eq!(of("ID=ubuntu\nID_LIKE=debian\n"), '\u{f31b}');
        assert_eq!(of("ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n"), '\u{f37d}');
        // Those without one of their own, their family's; and if nothing is known, Tux.
        assert_eq!(of("ID=cachyos\nID_LIKE=arch\n"), '\u{f303}');
        assert_eq!(of("ID=tuxedo\nID_LIKE=\"ubuntu debian\"\n"), '\u{f31b}');
        assert_eq!(of("ID=rarisimo\n"), TUX.0);
        assert_eq!(of(""), TUX.0);
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// `TERMKYN_SHOTS=… cargo test logos`: all the logos, dark and light. Each one is in the font,
    /// is not repeated, and its glow neither dirties the holes nor reaches the edge of the drawing.
    #[test]
    fn all_logos() {
        let mut names: Vec<&str> = BRANDS.iter().map(|b| b.0).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), BRANDS.len());
        let (side, cols) = (120.0, 13);
        let rows = BRANDS.len().div_ceil(cols);
        let mut res = crate::gfx::test_res();
        for dark in [true, false] {
            let mut theme = Theme::default();
            theme.bg = if dark { [30, 30, 38] } else { [245, 245, 250] };
            let ink = Ink { theme: &theme, accent: Rgba::rgb8(61, 139, 253), cell: (10, 21) };
            let mut sheet = Pixmap::new((side as usize * cols) as u32, (side as usize * rows) as u32).unwrap();
            let c = Ink::of(theme.bg).to_skia();
            sheet.fill(c);
            for (i, (name, g, color)) in BRANDS.iter().enumerate() {
                let one = Sheet {
                    style: Greeting::Classic,
                    cols: 0,
                    rows: 0,
                    spans: Vec::new(),
                    facts: Arc::default(),
                    logo: Some((*g, crate::theme::hex(*color))),
                    pills: Vec::new(),
                    hello: String::new(),
                    vitals: Vitals::default(),
                };
                let mut pm = Pixmap::new(side as u32, side as u32).unwrap();
                let r = Rect::centered(side * 0.5, side * 0.47, side * 0.6, side * 0.6);
                let path = symbol(*g, r).unwrap_or_else(|| panic!("{name} is not in the font"));
                let v = Vitals::default();
                let mut p = Painter::new(pm.as_mut(), 1.0, &mut res);
                Brush { cw: 10.0, ch: 21.0, ink: &ink, t: 1.0, v: &v, sheet: &one }.logo(&mut p, r);
                drop(p);
                let last = side as u32 - 1;
                let rim = (0..=last).flat_map(|k| [(k, 0), (k, last), (0, k), (last, k)]);
                for (x, y) in rim {
                    assert!(pm.pixel(x, y).unwrap().alpha() < 8, "{name}: cut at {x},{y}");
                }
                assert!(path.bounds().width() > 20.0 && pm.pixels().iter().any(|p| p.alpha() == 255), "{name}");
                let (x, y) = ((i % cols) as i32 * side as i32, (i / cols) as i32 * side as i32);
                crate::gfx::blit_over(&mut sheet.as_mut(), &pm, x, y, 1.0);
            }
            if let Ok(d) = std::env::var("TERMKYN_SHOTS") {
                crate::gfx::save_png(&sheet, &format!("{d}/logos-{}.png", if dark { "night" } else { "day" }));
            }
        }
    }

    /// Through the hole in Fedora's “f” the clean background is visible.
    #[test]
    fn the_glow_stays_out_of_the_gaps() {
        let mut res = crate::gfx::test_res();
        let mut pm = Pixmap::new(300, 300).unwrap();
        let r = Rect::centered(150.0, 150.0, 180.0, 180.0);
        let path = symbol('\u{f30a}', r).unwrap();
        halo(&mut Painter::new(pm.as_mut(), 1.0, &mut res), &path, r, Rgba::WHITE);
        let a = |x: f32, y: f32| pm.pixel(x as u32, y as u32).unwrap().alpha();
        assert!(a(r.cx(), r.cy()) == 0 && a(r.cx(), r.cy() + 40.0) == 0, "there is nothing inside");
        assert!(a(r.cx(), r.bottom() + 8.0) > 60 && a(r.cx(), r.bottom() + 8.0) > a(r.cx(), r.bottom() + 30.0));
        assert_eq!(a(2.0, 2.0), 0);
    }
}
