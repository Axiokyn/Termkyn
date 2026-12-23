//! The letters of the terminal: picks the font for each character, fits it to the cell and
//! keeps the finished drawing.

use crate::boxes;
use crate::config;
use crate::emoji::{self, ShapePen};
use crate::fontdb::{self, Found, Style};
use crate::geom::Rect;
use crate::raster::Shape;
use harfrust::{Buffer, ShapeOptions, ShaperFont};
use skrifa::instance::{Location, LocationRef, Size};
use skrifa::outline::{DrawSettings, Engine, HintingInstance, HintingOptions, SmoothMode, Target};
use skrifa::{FontRef, GlyphId, MetadataProvider};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

/// The ones that come with the app: JetBrains Mono and the Nerd Fonts icons.
pub static ROMAN: &[u8] = include_bytes!("../fonts/JetBrainsMono.ttf");
static ITALIC: &[u8] = include_bytes!("../fonts/JetBrainsMono-Italic.ttf");
static SYMBOLS: &[u8] = include_bytes!("../fonts/SymbolsNerdFontMono.ttf");

/// The name of the one the app comes with.
pub const OWN: &str = "JetBrains Mono";

/// Tells, from another thread, that there is something new to draw.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub enum Ink {
    /// Coverage: takes the color of the text.
    Mask(Vec<u8>),
    /// With its own colors (RGBA with the opacity applied).
    Color(Vec<u8>),
}

/// A drawing, placed from the top left corner of the cell.
pub struct Glyph {
    pub left: i32,
    pub top: i32,
    pub w: usize,
    pub h: usize,
    pub ink: Ink,
}

pub type Drawn = Rc<[Glyph]>;

/// Measurements of the cell, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub w: usize,
    pub h: usize,
    pub baseline: i32,
    /// Thickness of the lines.
    pub line: f32,
    pub under: i32,
    pub strike: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The chosen one (or the app's).
    Text,
    Icons,
    Emoji,
    Other,
}

struct Face {
    font: FontRef<'static>,
    loc: Location,
    hint: Option<HintingInstance>,
    shaper: Option<harfrust::Font>,
    upem: f32,
    px: f32,
    kind: Kind,
    /// What the font does not include and has to be imitated.
    bolder: f32,
    slanted: bool,
}

impl Face {
    fn new(data: &'static [u8], index: u32, px: f32, style: Style, kind: Kind) -> Option<Face> {
        let font = FontRef::from_index(data, index).ok()?;
        let wght = if style.bold { 700.0 } else { 400.0 };
        let axes = font.axes();
        let loc = axes.location([("wght", wght), ("ital", f32::from(u8::from(style.italic)))]);
        let has = |t: &[u8; 4]| axes.iter().any(|a| a.tag() == skrifa::Tag::new(t));
        let at = font.attributes();
        let (bold, italic) =
            (at.weight.value() >= 600.0 || has(b"wght"), at.style != skrifa::attribute::Style::Normal || has(b"ital"));
        let upem = f32::from(font.metrics(Size::unscaled(), LocationRef::default()).units_per_em).max(1.0);
        let hint = HintingInstance::new(
            &font.outline_glyphs(),
            Size::new(px),
            &loc,
            HintingOptions {
                engine: Engine::Auto(None),
                target: Target::Smooth {
                    mode: SmoothMode::Light,
                    symmetric_rendering: true,
                    preserve_linear_metrics: true,
                },
            },
        )
        .ok()
        .filter(|_| kind == Kind::Text && px < 60.0);
        let shaper =
            harfrust::Font::new(data, index).map(|f| f.instance_builder().variations([("wght", wght)]).build());
        let bolder = if style.bold && !bold { (px / 16.0).max(0.6) } else { 0.0 };
        Some(Face { font, loc, hint, shaper, upem, px, kind, bolder, slanted: style.italic && !italic })
    }

    fn id(&self, c: char) -> Option<GlyphId> {
        self.font.charmap().map(c).filter(|g| g.to_u32() != 0)
    }

    fn advance(&self, g: GlyphId) -> f32 {
        let m = self.font.glyph_metrics(Size::unscaled(), &self.loc);
        m.advance_width(g).unwrap_or(0.0) * self.px / self.upem
    }

    /// The outline at `k` of its size.
    fn shape(&self, g: GlyphId, k: f32) -> Option<Shape> {
        let o = self.font.outline_glyphs().get(g)?;
        let mut pen = ShapePen::default();
        match self.hint.as_ref().filter(|_| k == 1.0) {
            Some(h) if o.draw(DrawSettings::hinted(h, false), &mut pen).is_ok() => {}
            _ => {
                pen = ShapePen::default();
                o.draw(DrawSettings::unhinted(Size::new(self.px * k), &self.loc), &mut pen).ok()?;
            }
        }
        (!pen.0.is_empty()).then_some(pen.0)
    }
}

/// The outline of an icon from the symbol font, as large as fits in `r`, centered.
pub fn symbol(c: char, r: Rect) -> Option<tiny_skia::Path> {
    struct Pen(tiny_skia::PathBuilder);
    impl skrifa::outline::OutlinePen for Pen {
        fn move_to(&mut self, x: f32, y: f32) {
            self.0.move_to(x, -y);
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.0.line_to(x, -y);
        }
        fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
            self.0.quad_to(a, -b, x, -y);
        }
        fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
            self.0.cubic_to(a, -b, c, -d, x, -y);
        }
        fn close(&mut self) {
            self.0.close();
        }
    }
    let font = FontRef::from_index(SYMBOLS, 0).ok()?;
    let g = font.charmap().map(c).filter(|g| g.to_u32() != 0)?;
    let mut pen = Pen(tiny_skia::PathBuilder::new());
    let at = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
    font.outline_glyphs().get(g)?.draw(at, &mut pen).ok()?;
    let p = pen.0.finish()?;
    let b = p.compute_tight_bounds()?;
    let k = (r.w / b.width().max(1.0)).min(r.h / b.height().max(1.0));
    let (dx, dy) = (r.cx() - (b.left() + b.right()) * 0.5 * k, r.cy() - (b.top() + b.bottom()) * 0.5 * k);
    p.transform(tiny_skia::Transform::from_row(k, 0.0, 0.0, k, dx, dy))
}

/// An outline turned into coverage, shifted (`dx`, `dy`) from the corner of the cell.
fn ink(s: &Shape, dx: f32, dy: f32, bolder: f32, slanted: bool) -> Option<Glyph> {
    let s = if slanted { s.map(|x, y| (x - y * 0.2 + dx, y + dy)) } else { s.map(|x, y| (x + dx, y + dy)) };
    let b = s.bounds()?;
    let (x0, y0) = (b.0.floor(), b.1.floor());
    let (w, h) = ((b.2 + bolder - x0).ceil().max(1.0) as usize, (b.3 - y0).ceil().max(1.0) as usize);
    if w > 4096 || h > 4096 {
        return None;
    }
    let mut cov = s.map(|x, y| (x - x0, y - y0)).coverage(w, h);
    if bolder > 0.0 {
        let more = s.map(|x, y| (x - x0 + bolder, y - y0)).coverage(w, h);
        cov.iter_mut().zip(more).for_each(|(a, b)| *a = (*a).max(b));
    }
    Some(Glyph { left: x0 as i32, top: y0 as i32, w, h, ink: Ink::Mask(cov) })
}

type Answer = (char, bool, Option<Found>);

pub struct TermFont {
    pub m: Metrics,
    /// Changes when there are new letters (or it is another font): what was drawn before is no
    /// longer valid.
    pub generation: u64,
    px: f32,
    family: String,
    ligatures: bool,
    faces: Vec<Face>,
    /// The one for each variant (regular, bold, italic, both).
    styles: [Option<usize>; 4],
    icons: usize,
    ascii: Vec<Option<Drawn>>,
    chars: HashMap<(char, Style, u8), Drawn>,
    texts: HashMap<(Box<str>, Style, u8), Drawn>,
    joins: HashMap<(Box<str>, Style), Option<Drawn>>,
    asked: HashSet<(char, bool)>,
    finder: Option<(Sender<(char, bool)>, Receiver<Answer>)>,
    wake: Option<Wake>,
    others: HashMap<(Found, Style), Option<usize>>,
    found: Vec<(Found, bool)>,
}

/// The letters of a window: one set for each size in use, because every pane can have its own.
pub struct Sizes(Vec<(f32, TermFont)>);

impl Sizes {
    /// Only the chosen size, made by `make`: it takes how many points larger it has to be.
    pub fn new(make: impl Fn(f32) -> TermFont) -> Sizes {
        Sizes(vec![(0.0, make(0.0))])
    }

    /// Those that are needed now: the ones already there stay, and the rest go.
    pub fn keep(&mut self, used: &[f32], make: impl Fn(f32) -> TermFont) {
        self.0.retain(|(g, _)| *g == 0.0 || used.contains(g));
        for g in used {
            if !self.0.iter().any(|(k, _)| k == g) {
                self.0.push((*g, make(*g)));
            }
        }
    }

    fn at(&self, grown: f32) -> usize {
        self.0.iter().position(|(g, _)| *g == grown).unwrap_or(0)
    }

    pub fn of(&self, grown: f32) -> &TermFont {
        &self.0[self.at(grown)].1
    }

    pub fn of_mut(&mut self, grown: f32) -> &mut TermFont {
        let i = self.at(grown);
        &mut self.0[i].1
    }

    /// Letters that were being looked for arrived.
    pub fn poll(&mut self) -> bool {
        self.0.iter_mut().fold(false, |any, (_, f)| f.poll() | any)
    }
}

static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn next_generation() -> u64 {
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl TermFont {
    /// `scale`: pixels per logical point. Without `wake`, what is not in the fonts already open is
    /// not searched for (tests and thumbnails).
    pub fn new(cfg: &config::Text, size: f32, scale: f32, wake: Option<Wake>) -> TermFont {
        let px = (size * 96.0 / 72.0 * scale).clamp(4.0, 400.0);
        let plain = Style::default();
        let mut f = TermFont {
            m: Metrics { w: 1, h: 1, baseline: 1, line: 1.0, under: 1, strike: 1 },
            generation: next_generation(),
            px,
            family: if cfg.font.eq_ignore_ascii_case(OWN) { String::new() } else { cfg.font.clone() },
            ligatures: cfg.ligatures,
            faces: Vec::new(),
            styles: [None; 4],
            icons: usize::MAX,
            ascii: vec![None; 4 * 128],
            chars: HashMap::new(),
            texts: HashMap::new(),
            joins: HashMap::new(),
            asked: HashSet::new(),
            finder: None,
            wake,
            others: HashMap::new(),
            found: Vec::new(),
        };
        let main = f.style(plain);
        if let Some(face) = f.faces.get(main) {
            f.m = measure(face, cfg.line_height);
        }
        if let Some(face) = Face::new(SYMBOLS, 0, px, plain, Kind::Icons) {
            f.icons = f.faces.len();
            f.faces.push(face);
        }
        f
    }

    /// The face of that variant, opening it the first time.
    fn style(&mut self, s: Style) -> usize {
        if let Some(i) = self.styles[s.index()] {
            return i;
        }
        let chosen = (!self.family.is_empty())
            .then(|| fontdb::family(&self.family, s))
            .flatten()
            .and_then(|f| Face::new(fontdb::data(&f.path)?, f.index, self.px, s, Kind::Text));
        let own = || Face::new(if s.italic { ITALIC } else { ROMAN }, 0, self.px, s, Kind::Text);
        let i = match chosen.or_else(own) {
            Some(f) => {
                self.faces.push(f);
                self.faces.len() - 1
            }
            None => 0,
        };
        self.styles[s.index()] = Some(i);
        i
    }

    /// The answers from the finder. Returns whether there is something new to draw.
    pub fn poll(&mut self) -> bool {
        let Some((_, rx)) = &self.finder else { return false };
        let mut any = false;
        for (c, color, found) in rx.try_iter().collect::<Vec<_>>() {
            let Some(f) = found else { continue };
            if !self.found.contains(&(f.clone(), color)) {
                self.found.push((f, color));
            }
            any = true;
            let _ = c;
        }
        if any {
            self.chars.clear();
            self.texts.clear();
            self.generation = next_generation();
        }
        any
    }

    fn ask(&mut self, c: char, color: bool) {
        let Some(wake) = self.wake.clone() else { return };
        if !self.asked.insert((c, color)) {
            return;
        }
        let (tx, _) = self.finder.get_or_insert_with(|| {
            let (tx, requests) = channel::<(char, bool)>();
            let (answers, rx) = channel::<Answer>();
            let _ = std::thread::Builder::new().name("fonts".into()).spawn(move || {
                for (c, color) in requests {
                    if answers.send((c, color, fontdb::covering(c, color))).is_err() {
                        break;
                    }
                    wake();
                }
            });
            (tx, rx)
        });
        let _ = tx.send((c, color));
    }

    fn other(&mut self, f: &Found, color: bool, s: Style) -> Option<usize> {
        let s = if color { Style::default() } else { s };
        if let Some(i) = self.others.get(&(f.clone(), s)) {
            return *i;
        }
        let kind = if color { Kind::Emoji } else { Kind::Other };
        let face = fontdb::data(&f.path).and_then(|d| Face::new(d, f.index, self.px, s, kind));
        let i = face.map(|f| {
            self.faces.push(f);
            self.faces.len() - 1
        });
        self.others.insert((f.clone(), s), i);
        i
    }

    /// Which face `c` is in. `None`: in none yet.
    fn resolve(&mut self, c: char, s: Style, color: bool) -> Option<(usize, GlyphId)> {
        let hit = |f: &TermFont, i: usize| f.faces.get(i)?.id(c).map(|g| (i, g));
        if !color {
            let main = self.style(s);
            if let Some(r) = hit(self, main).or_else(|| hit(self, self.icons)) {
                return Some(r);
            }
        }
        for (f, col) in self.found.clone() {
            if (col == color || !color)
                && let Some(r) = self.other(&f, col, s).and_then(|i| hit(self, i))
            {
                return Some(r);
            }
        }
        self.ask(c, color);
        // With no color emoji, whichever there is.
        if color { self.resolve(c, s, false) } else { None }
    }

    /// `c` in `cells` cells. `room`: the neighboring cell is free (an icon can take it).
    pub fn char(&mut self, c: char, s: Style, cells: usize, room: bool) -> Drawn {
        let fast = (c.is_ascii() && cells == 1).then(|| s.index() * 128 + c as usize);
        if let Some(d) = fast.and_then(|i| self.ascii[i].clone()) {
            return d;
        }
        let icon = is_icon(c);
        let key = (c, s, cells as u8 | if icon && room { 0x80 } else { 0 });
        if let Some(d) = self.chars.get(&key) {
            return d.clone();
        }
        let d: Drawn = self.draw_char(c, s, cells, icon && room).into_iter().collect::<Vec<_>>().into();
        match fast {
            Some(i) => self.ascii[i] = Some(d.clone()),
            None => {
                if self.chars.len() > 20_000 {
                    self.chars.clear();
                }
                self.chars.insert(key, d.clone());
            }
        }
        d
    }

    fn draw_char(&mut self, c: char, s: Style, cells: usize, room: bool) -> Option<Glyph> {
        if c.is_whitespace() || c.is_control() {
            return None;
        }
        let (w, h) = (self.m.w * cells, self.m.h);
        if let Some(cov) = boxes::covers(c).then(|| boxes::draw(c, w, h, self.m.line)).flatten() {
            return Some(Glyph { left: 0, top: 0, w, h, ink: Ink::Mask(cov) });
        }
        match self.resolve(c, s, emoji_by_default(c, cells)) {
            Some((i, g)) => self.place(i, g, cells, room, 0.0, 0.0),
            // It is being searched for: nothing yet. If it was already searched and there is none, an empty
            // box.
            None if self.wake.is_some() && self.pending(c) => None,
            None => {
                let mut b = Shape::default();
                let (bw, top) = ((w as f32 * 0.6).round(), (h as f32 * 0.25).round());
                let (x, bottom) = (((w as f32 - bw) / 2.0).round(), self.m.baseline as f32);
                let t = self.m.line;
                b.poly(&[(x, top), (x + bw, top), (x + bw, bottom), (x, bottom)]);
                b.poly(&[(x + t, top + t), (x + t, bottom - t), (x + bw - t, bottom - t), (x + bw - t, top + t)]);
                ink(&b, 0.0, 0.0, 0.0, false)
            }
        }
    }

    fn pending(&self, c: char) -> bool {
        self.found.is_empty() && self.asked.iter().any(|(a, _)| *a == c)
    }

    /// The glyph `g` of face `i`, arranged in the cell.
    fn place(&self, i: usize, g: GlyphId, cells: usize, room: bool, ox: f32, oy: f32) -> Option<Glyph> {
        let face = self.faces.get(i)?;
        let (w, h) = ((self.m.w * cells) as f32, self.m.h as f32);
        match face.kind {
            Kind::Emoji => {
                let (pw, ph) = (w as u32, (h * 0.94) as u32);
                if let Some(p) = emoji::render(&face.font, g, pw, ph) {
                    let top = (self.m.h as i32 - ph as i32) / 2;
                    let (gw, gh) = (p.width() as usize, p.height() as usize);
                    return Some(Glyph { left: 0, top, w: gw, h: gh, ink: Ink::Color(p.take()) });
                }
                self.outline(face, g, w, ox, oy)
            }
            Kind::Icons => {
                // The box of the whole letter, centered vertically; with room beside it, larger, without
                // touching the text that follows.
                let side = if room { (w * 1.62).min(h * 0.86) } else { w.min(h * 0.86) };
                let k = side / face.px;
                let m = face.font.metrics(Size::new(side), LocationRef::default());
                let top = (h - (m.ascent - m.descent)) / 2.0 + m.ascent;
                ink(&face.shape(g, k)?, if room { 0.0 } else { (w - side) / 2.0 }, top.round(), 0.0, false)
            }
            _ => self.outline(face, g, w, ox, oy),
        }
    }

    fn outline(&self, face: &Face, g: GlyphId, w: f32, ox: f32, oy: f32) -> Option<Glyph> {
        let adv = face.advance(g);
        // The ones from other fonts may be wider than their place.
        let k = if face.kind != Kind::Text && adv > w + 0.5 { w / adv } else { 1.0 };
        let dx = if adv > 0.0 { (w - adv * k) / 2.0 } else { 0.0 };
        ink(&face.shape(g, k)?, dx + ox, self.m.baseline as f32 + oy, face.bolder, face.slanted)
    }

    /// A letter made of several parts (loose accents, compound emoji).
    pub fn cluster(&mut self, text: &str, s: Style, cells: usize) -> Drawn {
        let key = (text.into(), s, cells as u8);
        if let Some(d) = self.texts.get(&key) {
            return d.clone();
        }
        let d: Drawn = self.draw_cluster(text, s, cells).into();
        if self.texts.len() > 4000 {
            self.texts.clear();
        }
        self.texts.insert(key, d.clone());
        d
    }

    fn draw_cluster(&mut self, text: &str, s: Style, cells: usize) -> Vec<Glyph> {
        let Some(first) = text.chars().next() else { return Vec::new() };
        let color = !text.contains('\u{fe0e}')
            && (emoji_by_default(first, cells) || text.contains(['\u{fe0f}', '\u{200d}', '\u{20e3}']));
        let Some((i, _)) = self.resolve(first, s, color) else {
            return self.draw_char(first, s, cells, false).into_iter().collect();
        };
        let Some((glyphs, _)) = self.faces.get(i).and_then(|f| shape(f, text)) else { return Vec::new() };
        let face = &self.faces[i];
        if face.kind == Kind::Emoji {
            let g = glyphs.iter().find(|g| g.id.to_u32() != 0);
            return g.and_then(|g| self.place(i, g.id, cells, false, 0.0, 0.0)).into_iter().collect();
        }
        let k = face.px / face.upem;
        let base = (self.m.w * cells) as f32;
        let lead = glyphs.first().map_or(0.0, |g| (base - face.advance(g.id)) / 2.0);
        glyphs
            .iter()
            .filter(|g| g.id.to_u32() != 0)
            .filter_map(|g| {
                let (x, y) = (lead + (g.pen + g.x) * k, self.m.baseline as f32 - (g.y * k).round());
                ink(&face.shape(g.id, 1.0)?, x, y, face.bolder, face.slanted)
            })
            .collect()
    }

    /// The signs the font joins into a single one (“=>”, “!=”). `None`: it joins nothing.
    pub fn joined(&mut self, text: &str, s: Style) -> Option<Drawn> {
        // “]#” is how the root prompt ends on many systems: joined, it looks like an error.
        if !self.ligatures || text.contains("]#") {
            return None;
        }
        let key = (text.into(), s);
        if let Some(d) = self.joins.get(&key) {
            return d.clone();
        }
        let d = self.draw_joined(text, s).map(Drawn::from);
        if self.joins.len() > 4000 {
            self.joins.clear();
        }
        self.joins.insert(key, d.clone());
        d
    }

    fn draw_joined(&mut self, text: &str, s: Style) -> Option<Vec<Glyph>> {
        let i = self.style(s);
        let face = self.faces.get(i)?;
        let (glyphs, _) = shape(face, text)?;
        let plain: Vec<GlyphId> = text.chars().map(|c| face.id(c).unwrap_or_default()).collect();
        if glyphs.len() == plain.len() && glyphs.iter().zip(&plain).all(|(a, b)| a.id == *b) {
            return None;
        }
        let adv = face.advance(face.id('0')?).max(1.0);
        let k = face.px / face.upem;
        let mut out = Vec::new();
        for g in &glyphs {
            // To the place of the cell, which measures whole pixels.
            let cell = (g.pen * k / adv).round();
            let Some(shape) = face.shape(g.id, 1.0) else { continue };
            let x = cell * self.m.w as f32 + (self.m.w as f32 - adv) / 2.0 + g.x * k;
            out.extend(ink(&shape, x, self.m.baseline as f32 - (g.y * k).round(), face.bolder, face.slanted));
        }
        Some(out)
    }
}

struct Shaped {
    id: GlyphId,
    /// Where it starts and how much it is shifted, in font units.
    pen: f32,
    x: f32,
    y: f32,
}

fn shape(face: &Face, text: &str) -> Option<(Vec<Shaped>, f32)> {
    let font = face.shaper.as_ref()?;
    let upem = face.upem as i32;
    let sf = ShaperFont::new(font).with_scale(upem);
    let mut b = Buffer::new();
    b.push_str(text);
    b.guess_segment_properties();
    harfrust::shape(&sf, &mut b, ShapeOptions::new()).ok()?;
    let mut pen = 0.0;
    let list = b
        .glyph_infos()
        .iter()
        .zip(b.glyph_positions())
        .map(|(i, p)| {
            let s = Shaped { id: GlyphId::new(i.glyph_id), pen, x: p.x_offset as f32, y: p.y_offset as f32 };
            pen += p.x_advance as f32;
            s
        })
        .collect();
    Some((list, pen))
}

fn measure(face: &Face, line_height: f32) -> Metrics {
    let m = face.font.metrics(Size::new(face.px), &face.loc);
    let adv = face.id('0').map_or(face.px * 0.6, |g| face.advance(g));
    let (asc, desc) = (m.ascent.max(face.px * 0.5), (-m.descent).max(0.0));
    let natural = asc + desc + m.leading.max(0.0);
    let h = (natural * line_height).round().max(2.0);
    let baseline = ((h - asc - desc) / 2.0 + asc).round().min(h - 1.0);
    let line = m.underline.map_or(face.px / 14.0, |u| u.thickness).round().max(1.0);
    let under = m.underline.map_or(line, |u| -u.offset).max(line + 1.0);
    let strike = m.strikeout.map_or(face.px * 0.3, |s| s.offset);
    Metrics {
        w: adv.round().max(1.0) as usize,
        h: h as usize,
        baseline: baseline as i32,
        line,
        under: (baseline + under).round().min(h - line) as i32,
        strike: (baseline - strike).round() as i32,
    }
}

/// The icons of modern prompts (private use areas).
fn is_icon(c: char) -> bool {
    matches!(c as u32, 0xe000..=0xe0af | 0xe0c0..=0xf8ff | 0xf0000..=0x10ffff)
}

/// Is it shown in color without the text asking for it?
fn emoji_by_default(c: char, cells: usize) -> bool {
    cells == 2 && matches!(c as u32, 0x2300..=0x2bff | 0x1f000..=0x1faff)
}

/// Can it be part of a ligature of signs?
pub fn joins(c: char) -> bool {
    matches!(
        c,
        '!' | '#'
            | '$'
            | '%'
            | '&'
            | '*'
            | '+'
            | '-'
            | '.'
            | '/'
            | ':'
            | ';'
            | '<'
            | '='
            | '>'
            | '?'
            | '@'
            | '\\'
            | '^'
            | '_'
            | '|'
            | '~'
            | '['
            | ']'
            | '{'
            | '}'
            | '('
            | ')'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font(size: f32) -> TermFont {
        TermFont::new(&config::Text { ligatures: true, ..config::Text::default() }, size, 1.0, None)
    }

    #[test]
    fn sizes_and_letters() {
        let mut f = font(12.0);
        assert_eq!((f.m.w, f.m.h), (10, 21));
        assert!(f.m.under < f.m.h as i32 && f.m.strike > 4);
        for s in Style::ALL {
            let d = f.char('g', s, 1, false);
            let g = &d[0];
            assert!(g.w <= 12 && g.top > 0 && g.top + g.h as i32 <= f.m.h as i32, "{s:?}");
        }
        let (a, b) = (f.char('M', Style::ALL[0], 1, false), f.char('M', Style::ALL[1], 1, false));
        let sum = |d: &Drawn| match &d[0].ink {
            Ink::Mask(m) => m.iter().map(|v| u32::from(*v)).sum::<u32>(),
            Ink::Color(_) => 0,
        };
        assert!(sum(&b) > sum(&a) * 11 / 10, "bold shows");
        assert!(f.char(' ', Style::default(), 1, false).is_empty());
    }

    #[test]
    fn ligatures_and_accents() {
        let mut f = font(12.0);
        let s = Style::default();
        assert!(f.joined("=>", s).is_some() && f.joined("!=", s).is_some() && f.joined("()", s).is_none());
        assert!(f.joined("~]#", s).is_none(), "the line of root");
        let e = f.cluster("e\u{301}", s, 1);
        assert!(!e.is_empty() && e.iter().all(|g| g.left >= -1 && g.left + g.w as i32 <= 12));
    }

    #[test]
    fn bigger_icons_when_there_is_room() {
        let mut f = font(12.0);
        let (a, b) = (f.char('\u{f07c}', Style::default(), 1, false), f.char('\u{f07c}', Style::default(), 1, true));
        assert!(b[0].w > a[0].w, "{} {}", b[0].w, a[0].w);
        assert!(b[0].w <= 2 * f.m.w && b[0].h <= f.m.h && b[0].top >= 0);
    }
}
