//! A terminal's screen: draws the cells and repaints only the rows that changed.

use crate::color::Rgba;
use crate::config::CursorStyle;
use crate::fontdb::Style;
use crate::i18n;
use crate::termfont::{Drawn, Glyph, Ink, TermFont, joins};
use std::collections::HashMap;
use std::rc::Rc;
use termkyn_vt::grid::{Head, Row};
use termkyn_vt::image::Placement;
use termkyn_vt::ink::Tint;
use termkyn_vt::select::{Match, Selection};
use termkyn_vt::term::Core;
use termkyn_vt::{Attr, Cell, Color, Underline};

/// A rectangle in pixels: from, to (not included).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Area {
    pub const fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Area {
        Area { x0, y0, x1, y1 }
    }

    pub fn empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    pub fn meet(&self, o: &Area) -> Area {
        Area::new(self.x0.max(o.x0), self.y0.max(o.y0), self.x1.min(o.x1), self.y1.min(o.y1))
    }

    pub fn touches(&self, o: &Area) -> bool {
        !self.meet(o).empty()
    }

    pub fn join(&self, o: &Area) -> Area {
        if self.empty() {
            return *o;
        }
        if o.empty() {
            return *self;
        }
        Area::new(self.x0.min(o.x0), self.y0.min(o.y0), self.x1.max(o.x1), self.y1.max(o.y1))
    }
}

/// An image to draw on, with pixels like those of `gfx`. The colors that arrive as three bytes are
/// red, green and blue, as programs give them.
pub struct Canvas<'a> {
    pub data: &'a mut [u8],
    pub w: i32,
    pub h: i32,
}

impl Canvas<'_> {
    pub fn area(&self) -> Area {
        Area::new(0, 0, self.w, self.h)
    }

    fn span(&mut self, x0: i32, x1: i32, y: i32) -> &mut [u8] {
        let a = ((y * self.w + x0) * 4) as usize;
        self.data.get_mut(a..a + ((x1 - x0) * 4) as usize).unwrap_or_default()
    }

    /// The window background: one color per row of pixels.
    fn backdrop(&mut self, r: Area, rows: &[[u8; 4]]) {
        let r = r.meet(&self.area());
        for y in r.y0..r.y1 {
            let c = rows.get(y as usize).copied().unwrap_or_default();
            if r.x0 < r.x1 {
                self.span(r.x0, r.x1, y).as_chunks_mut::<4>().0.fill(c);
            }
        }
    }

    fn solid(&mut self, r: Area, c: [u8; 3]) {
        let r = r.meet(&self.area());
        for y in r.y0..r.y1 {
            if r.x0 < r.x1 {
                self.span(r.x0, r.x1, y).as_chunks_mut::<4>().0.fill([c[2], c[1], c[0], 255]);
            }
        }
    }

    /// A rectangle with round corners, smoothed at the edges.
    fn rounded(&mut self, r: Area, radius: f32, c: Rgba, clip: &Area) {
        let k = radius.ceil() as i32;
        for y in r.y0..r.y1 {
            let dy = radius - ((y - r.y0).min(r.y1 - 1 - y) as f32 + 0.5);
            if dy <= 0.0 {
                self.blend(Area::new(r.x0, y, r.x1, y + 1).meet(clip), c);
                continue;
            }
            self.blend(Area::new(r.x0 + k, y, r.x1 - k, y + 1).meet(clip), c);
            for x in (r.x0..r.x0 + k).chain(r.x1 - k..r.x1) {
                let dx = (radius - ((x - r.x0).min(r.x1 - 1 - x) as f32 + 0.5)).max(0.0);
                let cover = (radius - dx.hypot(dy) + 0.5).clamp(0.0, 1.0);
                self.blend(Area::new(x, y, x + 1, y + 1).meet(clip), c.with_alpha(c.a * cover));
            }
        }
    }

    pub fn blend(&mut self, r: Area, c: Rgba) {
        let r = r.meet(&self.area());
        let s = c.premul8().map(u32::from);
        if s[3] == 0 {
            return;
        }
        for y in r.y0..r.y1 {
            if r.x0 < r.x1 {
                for p in self.span(r.x0, r.x1, y).as_chunks_mut::<4>().0 {
                    for k in 0..4 {
                        p[k] = (s[k] + div255(u32::from(p[k]) * (255 - s[3]))).min(255) as u8;
                    }
                }
            }
        }
    }

    fn glyph(&mut self, g: &Glyph, x: i32, y: i32, c: [u8; 3], alpha: u32, clip: &Area) {
        let (x, y) = (x + g.left, y + g.top);
        let r = Area::new(x, y, x + g.w as i32, y + g.h as i32).meet(clip).meet(&self.area());
        if r.empty() {
            return;
        }
        let (skip, n) = ((r.x0 - x) as usize, (r.x1 - r.x0) as usize);
        let c = [c[2], c[1], c[0], 255];
        for py in r.y0..r.y1 {
            let row = (py - y) as usize * g.w + skip;
            let out = self.span(r.x0, r.x1, py).as_chunks_mut::<4>().0;
            match &g.ink {
                Ink::Mask(m) => crate::gfx::tint_row(out, &m[row..row + n], c, alpha as u8),
                Ink::Color(m) => {
                    for (p, s) in out.iter_mut().zip(m[row * 4..(row + n) * 4].as_chunks::<4>().0) {
                        let s = s.map(|v| div255(u32::from(v) * alpha));
                        for k in 0..4 {
                            p[k] = (s[k] + div255(u32::from(p[k]) * (255 - s[3]))).min(255) as u8;
                        }
                    }
                }
            }
        }
    }

    /// A drawing at its own size, with the opacity already applied.
    fn stamp(&mut self, pm: &tiny_skia::Pixmap, (x, y): (i32, i32), show: f32, clip: &Area) {
        let (w, h) = (pm.width() as i32, pm.height() as i32);
        let r = Area::new(x, y, x + w, y + h).meet(clip).meet(&self.area());
        let a = (show.clamp(0.0, 1.0) * 255.0).round() as u32;
        if r.empty() || a == 0 {
            return;
        }
        for py in r.y0..r.y1 {
            let from = (((py - y) * w + r.x0 - x) * 4) as usize;
            let row = &pm.data()[from..from + ((r.x1 - r.x0) * 4) as usize];
            for (p, s) in self.span(r.x0, r.x1, py).as_chunks_mut::<4>().0.iter_mut().zip(row.as_chunks::<4>().0) {
                let s = s.map(|v| div255(u32::from(v) * a));
                for k in 0..4 {
                    p[k] = (s[k] + div255(u32::from(p[k]) * (255 - s[3]))).min(255) as u8;
                }
            }
        }
    }

    fn picture(&mut self, p: &Placement, to: Area, clip: &Area) {
        let r = to.meet(clip).meet(&self.area());
        if r.empty() || p.image.w == 0 || p.image.h == 0 {
            return;
        }
        let (sx, sy, sw, sh) = p.src;
        let (tw, th) = ((to.x1 - to.x0) as u64, (to.y1 - to.y0) as u64);
        // At its own size there is nothing to average: it is copied row by row.
        if (u64::from(sw), u64::from(sh)) == (tw, th) {
            let left = sx as usize + (r.x0 - to.x0) as usize;
            let n = ((r.x1 - r.x0) as usize).min((p.image.w as usize).saturating_sub(left));
            let mut buf = Vec::new();
            for y in r.y0..r.y1 {
                let row = p.image.row(sy + (y - to.y0) as u32, &mut buf);
                let Some(row) = row.get(left * 4..(left + n) * 4) else { return };
                let out = self.span(r.x0, r.x1, y);
                if p.image.ready {
                    crate::gfx::blend_row(out, row, 255);
                    continue;
                }
                for (o, s) in out.as_chunks_mut::<4>().0.iter_mut().zip(row.as_chunks::<4>().0) {
                    match u32::from(s[3]) {
                        0 => {}
                        255 => *o = [s[2], s[1], s[0], 255],
                        a => {
                            for c in 0..3 {
                                let old = div255(u32::from(o[2 - c]) * (255 - a));
                                o[2 - c] = (div255(u32::from(s[c]) * a) + old) as u8;
                            }
                            o[3] = (a + div255(u32::from(o[3]) * (255 - a))) as u8;
                        }
                    }
                }
            }
            return;
        }
        let at = |v: i32, o: i32, n: u32, t: u64| (((v - o) as u64 * 2 + 1) * u64::from(n) / (2 * t)) as u32;
        // When shrinking, the average of the points that fall inside.
        let (kx, ky) = ((u64::from(sw) / tw).clamp(1, 8) as u32, (u64::from(sh) / th).clamp(1, 8) as u32);
        let mut bufs: [Vec<u8>; 8] = Default::default();
        for y in r.y0..r.y1 {
            let iy = sy + at(y, to.y0, sh, th);
            let w = p.image.w;
            let mut bufs = bufs.iter_mut().zip(0..ky);
            let rows: [&[u8]; 8] = std::array::from_fn(|_| match bufs.next() {
                Some((b, j)) => p.image.row((iy + j).saturating_sub(ky / 2), b),
                None => &[],
            });
            let out = self.span(r.x0, r.x1, y).as_chunks_mut::<4>().0;
            for (o, x) in out.iter_mut().zip(r.x0..) {
                let ix = sx + at(x, to.x0, sw, tw);
                let mut sum = [0u32; 4];
                let mut n = 0;
                for row in &rows[..ky as usize] {
                    for i in 0..kx {
                        let px = (ix + i).saturating_sub(kx / 2);
                        if px < w {
                            let k = px as usize * 4;
                            if let Some(s) = row.get(k..k + 4) {
                                let a = u32::from(s[3]);
                                for c in 0..3 {
                                    // The ones that are ready have the red last and the opacity applied.
                                    sum[c] +=
                                        if p.image.ready { u32::from(s[2 - c]) * 255 } else { u32::from(s[c]) * a };
                                }
                                sum[3] += a;
                                n += 1;
                            }
                        }
                    }
                }
                if n == 0 || sum[3] == 0 {
                    continue;
                }
                let a = sum[3] / n;
                for c in 0..3 {
                    o[2 - c] = (div255(sum[c] / n) + div255(u32::from(o[2 - c]) * (255 - a))).min(255) as u8;
                }
                o[3] = (a + div255(u32::from(o[3]) * (255 - a))).min(255) as u8;
            }
        }
    }
}

/// A single row in the terminal font (for the previews in the settings).
pub fn plain_text(pm: &mut tiny_skia::Pixmap, font: &mut TermFont, text: &str, (x, y): (i32, i32), c: Rgba) {
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let mut canvas = Canvas { data: pm.data_mut(), w, h };
    let all = canvas.area();
    let ink = c.bytes();
    for (i, ch) in text.chars().enumerate() {
        let d = font.char(ch, Style { bold: false, italic: false }, 1, false);
        for g in d.iter() {
            canvas.glyph(g, x + i as i32 * font.m.w as i32, y, ink, 255, &all);
        }
    }
}

#[inline(always)]
fn div255(v: u32) -> u32 {
    (v + 128 + ((v + 128) >> 8)) >> 8
}

/// What bold text gets besides thicker letters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bold {
    Same,
    /// The colors, their lighter version.
    Bright,
    /// What has no color, this one.
    Ink([u8; 3]),
}

/// The app's own colors and how those of the text look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tones {
    pub selection: Rgba,
    pub found: Rgba,
    pub found_now: Rgba,
    pub good: Rgba,
    pub bad: Rgba,
    pub busy: Rgba,
    pub readable: bool,
    pub bold: Bold,
    /// 1 if the pane has the focus; less, dimmed.
    pub strength: f32,
    /// Mark of each command on the side, and how long it took on the right.
    pub marks: bool,
}

/// What is animated inside a row: how far along a job is.
pub struct Shine {
    pub line: usize,
    /// In which columns.
    pub from: usize,
    pub to: usize,
    pub fill: Fill,
    /// Changes with each frame.
    pub key: u64,
}

/// How. `show`: how much is seen, from 0 (the usual text) to 1.
pub enum Fill {
    /// A drawing instead of the letters, `dy` pixels lower than the row.
    Art { pm: tiny_skia::Pixmap, dy: i32, show: f32 },
    /// The letters take the color `tint` up to `front` (in columns; `None`: only around the light),
    /// and a light at `light` runs over them.
    Ink { front: Option<f32>, light: f32, t: f32, tint: Rgba, glow: Rgba, show: f32 },
}

impl Shine {
    /// The color of the letter in column `x`.
    fn shade(&self, x: usize, c: [u8; 3]) -> [u8; 3] {
        let Fill::Ink { front, light, tint, glow, show, .. } = &self.fill else { return c };
        if !(self.from..self.to).contains(&x) {
            return c;
        }
        let x = (x - self.from) as f32;
        let bell = |w: f32| (-((x - light) / w).powi(2)).exp();
        let (full, spark) = match front {
            Some(f) => {
                let in_it = (f - x).clamp(0.0, 1.0);
                (in_it, bell(2.6) * 0.7 * in_it)
            }
            None => (bell(7.0), bell(2.6) * 0.5),
        };
        mix(mix(c, tint.bytes(), full * show), glow.bytes(), spark * show)
    }
}

/// How the text cursor looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caret {
    pub style: CursorStyle,
    /// Thickness of its lines, in pixels.
    pub width: i32,
    /// Whether what is typed goes there.
    pub focus: bool,
}

/// What to show besides the text.
#[derive(Default)]
pub struct Extras<'a> {
    pub selection: Option<&'a Selection>,
    pub found: &'a [Match],
    pub found_now: Option<usize>,
    /// What is underlined under the pointer: from, to.
    pub hover: Option<Match>,
    /// `None`: hidden.
    pub cursor: Option<Caret>,
    /// What is being composed with the keyboard (languages with an input method).
    pub preedit: &'a str,
    /// How far down the content is shifted, in pixels (smooth scrolling).
    pub shift: i32,
    /// Where the cursor is seen if it is traveling, in pixels from the first cell.
    pub cursor_at: Option<(f32, f32)>,
    pub live: &'a [Shine],
    /// What covers a password, in the cursor's row.
    pub mask: Option<&'a Shine>,
    /// How what is being typed could continue, after the cursor, and how much of it is seen.
    pub ghost: Option<(&'a str, f32)>,
    /// The colors of what is being typed.
    pub ink: &'a [Tint],
}

pub struct View {
    /// Where the first cell goes.
    pub x: i32,
    pub y: i32,
    /// How far painting is allowed.
    pub clip: Area,
    keys: Vec<u64>,
    contrast: HashMap<([u8; 3], [u8; 3]), [u8; 3]>,
    /// How the cursor was drawn.
    cursor: Option<(Area, Caret)>,
    tones: Option<Tones>,
    epoch: u64,
}

impl Default for View {
    fn default() -> Self {
        View {
            x: 0,
            y: 0,
            clip: Area::default(),
            keys: Vec::new(),
            contrast: HashMap::new(),
            cursor: None,
            tones: None,
            epoch: 0,
        }
    }
}

/// A fast mix (64-bit FNV per word).
struct Hash(u64);

impl Hash {
    fn add(&mut self, v: u64) -> &mut Self {
        self.0 = (self.0 ^ v).wrapping_mul(0x0100_0000_01b3).rotate_left(23);
        self
    }
}

struct Shown<'a> {
    p: &'a Placement,
    to: Area,
}

impl View {
    /// What is painted is no longer valid.
    pub fn forget(&mut self) {
        self.keys.clear();
        self.cursor = None;
    }

    /// Is it fully drawn? (No, if something was painted over it.)
    pub fn intact(&self) -> bool {
        !self.keys.is_empty() && self.keys.iter().all(|k| *k != 0)
    }

    /// Something was painted over `r`: those rows are drawn again.
    pub fn spoiled(&mut self, r: &Area, cell_h: usize, shift: i32) {
        for (i, k) in self.keys.iter_mut().enumerate() {
            let y = self.y + shift + (i as i32 - 1) * cell_h as i32;
            if Area::new(self.clip.x0, y, self.clip.x1, y + cell_h as i32).touches(r) {
                *k = 0;
            }
        }
    }

    /// Draws what changed and notes where.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        c: &mut Canvas,
        core: &Core,
        font: &mut TermFont,
        backdrop: &[[u8; 4]],
        tones: &Tones,
        ex: &Extras,
        damage: &mut Vec<Area>,
    ) {
        let m = font.m;
        let (cw, ch) = (m.w as i32, m.h as i32);
        let rows = core.rows();
        if self.tones != Some(*tones) {
            self.tones = Some(*tones);
            self.contrast.clear();
            self.epoch += 1;
        }
        if self.keys.len() != rows + 2 {
            self.keys = vec![0; rows + 2];
        }
        let top = core.view_top();
        let live = core.view == 0;
        let (cx, cy) = core.cursor();
        let cursor_row = live.then_some(cy);

        // The cursor, where it is seen now.
        let wide = core.grid.line(top + cy).is_some_and(|r| r.at(cx).attr.has(Attr::WIDE));
        let cells = if wide { 2 } else { 1 };
        let cur = ex.cursor.filter(|_| live || ex.cursor_at.is_some()).map(|caret| {
            let (px, py) = ex.cursor_at.unwrap_or(((cx as i32 * cw) as f32, (cy as i32 * ch) as f32));
            let (px, py) = (self.x + px.round() as i32, self.y + ex.shift + py.round() as i32);
            (Area::new(px, py, px + cw * cells, py + ch), caret)
        });
        let cur_area = cur.map_or(Area::default(), |(r, ..)| r);
        let old = std::mem::replace(&mut self.cursor, cur);
        let moved = old != cur;
        let old_cursor = old.map_or(Area::default(), |(r, ..)| r);

        let pictures = self.pictures(core, top, rows, cw, ch, ex.shift);
        let mut under_cursor = Vec::new();
        for i in 0..rows + 2 {
            // One extra row above and another below, for when the content is halfway.
            let y = self.y + ex.shift + (i as i32 - 1) * ch;
            let band = Area::new(self.clip.x0, y, self.clip.x1, y + ch).meet(&self.clip);
            if band.empty() {
                self.keys[i] = 1;
                continue;
            }
            let abs = (top + i).checked_sub(1).filter(|_| ex.shift != 0 || (1..=rows).contains(&i));
            let row = abs.and_then(|a| core.grid.head(a));
            let mut h = Hash(0xcbf2_9ce4_8422_2325);
            h.add(row.map_or(0, |r| r.seq)).add(font.generation).add(self.epoch).add(y as u64);
            h.add(core.modes.reverse_screen.into());
            let a = abs.unwrap_or(usize::MAX);
            // What is selected and what was found look just as they are: nothing is animated there.
            let mut plain = false;
            if let Some((x0, x1)) = ex.selection.and_then(|s| s.columns(a, core.cols())) {
                h.add(1 << 40 | (x0 as u64) << 20 | x1 as u64);
                plain = true;
            }
            for (k, f) in spans(ex.found, a, core.cols()) {
                h.add(2 << 40 | (f.0 as u64) << 20 | f.1 as u64).add((ex.found_now == Some(k)).into());
                plain = true;
            }
            if let Some(f) = ex.hover.and_then(|f| span(&f, a, core.cols())) {
                h.add(3 << 40 | (f.0 as u64) << 20 | f.1 as u64);
            }
            let live = ex.live.iter().chain(ex.mask).rfind(|s| s.line == a && !plain);
            if let Some(s) = live {
                h.add(5 << 40).add(s.key);
            }
            for p in pictures.iter().filter(|p| p.to.touches(&band)) {
                h.add(p.p.key).add((p.to.y0 - y) as u64).add(Rc::as_ptr(&p.p.image) as usize as u64);
            }
            let here = cursor_row.filter(|r| *r + 1 == i);
            if here.is_some() {
                // Ligatures of symbols open up where the cursor is.
                h.add(4 << 40 | cx as u64);
                for b in ex.preedit.bytes() {
                    h.add(b.into());
                }
                if let Some((text, show)) = ex.ghost {
                    h.add(6 << 40).add(show.to_bits().into());
                    text.bytes().for_each(|b| _ = h.add(b.into()));
                }
            }
            for t in ex.ink.iter().filter(|t| t.line == a) {
                h.add(7 << 40 | (t.from as u64) << 20 | t.to as u64).add(t.color.bits().into());
            }
            let mark = row.filter(|_| tones.marks).and_then(|r| self.mark(core, r, tones));
            if let Some((col, _)) = mark {
                h.add(col.premul8().iter().fold(5, |a, b| a << 8 | u64::from(*b)));
            }
            let note = row.filter(|_| tones.marks).and_then(|r| self.note(core, r));
            for b in note.iter().flat_map(|(t, _)| t.bytes()) {
                h.add(b.into());
            }
            let key = h.0 | 1;
            let under = moved && (band.touches(&old_cursor) || band.touches(&cur_area));
            if self.keys[i] == key && !under {
                continue;
            }
            self.keys[i] = key;
            if band.touches(&cur_area) {
                under_cursor.push(band);
            }
            c.backdrop(band, backdrop);
            if let Some((color, half)) = mark {
                let bar = (2.0 * m.line).round().max(2.0) as i32;
                let x = (self.x - bar - (cw as f32 * 0.7).round() as i32).max(self.clip.x0);
                let pad = if half { ch / 6 } else { 0 };
                c.blend(Area::new(x, y + pad, x + bar, y + ch - if half { ch / 8 } else { 0 }).meet(&band), color);
            }
            if let Some(row) = core.grid.line(a) {
                let line = Line { row: &row, abs: a, y, band, cursor: here.map(|_| cx), note, live };
                self.line(c, core, font, tones, ex, &line, &pictures);
            }
            damage.push(band);
        }
        // Only where the old content was erased: halfway between two rows, the other one already has
        // it.
        if let Some((r, caret)) = cur {
            for band in under_cursor {
                self.paint_cursor(c, core, font, tones, (r, band), caret, ex);
            }
        }
    }

    /// The images in view, with their place in the window.
    fn pictures<'a>(&self, core: &'a Core, top: usize, rows: usize, cw: i32, ch: i32, shift: i32) -> Vec<Shown<'a>> {
        let mut out = Vec::new();
        let first = top.saturating_sub(400).max(core.grid.span().0);
        for l in first..(top + rows + 1).min(core.grid.span().1) {
            let Some(row) = core.grid.head(l) else { continue };
            for p in row.images {
                let y = self.y + shift + (l as i32 - top as i32) * ch + i32::from(p.dy);
                let x = self.x + i32::from(p.col) * cw + i32::from(p.dx);
                // Zero means “whatever the cells measure”.
                let side = |px: u32, cells: u16, cell: i32| if px == 0 { i32::from(cells) * cell } else { px as i32 };
                let to = Area::new(x, y, x + side(p.px.0, p.cols, cw), y + side(p.px.1, p.rows, ch));
                if to.touches(&self.clip) {
                    out.push(Shown { p, to });
                }
            }
        }
        out.sort_by_key(|s| s.p.z);
        out
    }

    /// The mark on the side: how the command typed on that line ended.
    fn mark(&self, core: &Core, r: Head, t: &Tones) -> Option<(Rgba, bool)> {
        let id = (r.prompt != 0).then_some(r.prompt)?;
        let c = core.command(id)?;
        let color = match (c.took, c.exit) {
            (None, _) => t.busy,
            (_, Some(0) | None) => t.good,
            _ => t.bad,
        };
        Some((color.fade(t.strength), true))
    }

    /// How long the command on that line took (if it took any time) and what error it ended with.
    fn note(&self, core: &Core, r: Head) -> Option<(String, bool)> {
        let c = core.command((r.prompt != 0).then_some(r.prompt)?)?;
        let bad = c.exit.filter(|e| *e != 0);
        let took = c.took?;
        let time = (took.as_millis() >= 1000).then(|| duration(took));
        let text = match (bad, time) {
            (Some(e), Some(t)) => format!("✕ {e} · {t}"),
            (Some(e), None) => format!("✕ {e}"),
            (None, Some(t)) => t,
            (None, None) => return None,
        };
        Some((text, bad.is_some()))
    }

    /// The two colors of a cell. The background, only if it is not the window's.
    fn colors(&mut self, core: &Core, cell: &Cell, t: &Tones) -> ([u8; 3], Option<[u8; 3]>) {
        let mut fg = cell.fg;
        let bold = if cell.attr.has(Attr::BOLD) { t.bold } else { Bold::Same };
        if bold == Bold::Bright
            && let termkyn_vt::cell::ColorKind::Index(i @ 0..8) = fg.kind()
        {
            fg = Color::index(i + 8);
        }
        let mut f = match bold {
            // Only over the window's background and with its text color: a program that sets one of the
            // two already chose how it goes with the other.
            Bold::Ink(c) if fg == Color::DEFAULT && cell.bg == Color::DEFAULT => {
                match core.colors.fg.or(core.colors.bg) {
                    None if !cell.attr.has(Attr::REVERSE) && !core.modes.reverse_screen => c,
                    _ => core.rgb(fg, true),
                }
            }
            _ => core.rgb(fg, true),
        };
        let mut b = (cell.bg != Color::DEFAULT || core.colors.bg.is_some()).then(|| core.rgb(cell.bg, false));
        if cell.attr.has(Attr::REVERSE) != core.modes.reverse_screen {
            (f, b) = (b.unwrap_or_else(|| core.rgb(Color::DEFAULT, false)), Some(f));
        }
        let back = b.unwrap_or(core.theme.bg);
        if cell.attr.has(Attr::HIDDEN) {
            f = back;
        } else if cell.attr.has(Attr::DIM) {
            f = mix(f, back, 0.42);
        }
        // The tips between two ribbons take the color of the one next to them: they are not letters.
        let tip = matches!(cell.raw(), 0xe0b0..=0xe0d4);
        if t.readable && !tip && !cell.attr.has(Attr::HIDDEN) {
            f = *self.contrast.entry((f, back)).or_insert_with(|| {
                let to = |c: [u8; 3]| Rgba::rgb8(c[0], c[1], c[2]);
                crate::theme::readable(to(f), to(back), 4.5).bytes()
            });
        }
        (f, b)
    }

    #[allow(clippy::too_many_arguments)]
    fn line(
        &mut self,
        c: &mut Canvas,
        core: &Core,
        font: &mut TermFont,
        t: &Tones,
        ex: &Extras,
        l: &Line,
        pictures: &[Shown],
    ) {
        let m = font.m;
        let (cw, ch) = (m.w as i32, m.h as i32);
        let cols = core.cols();
        let used = l.row.occupied().min(cols);
        let (x0, y) = (self.x, l.y);
        let alpha = (t.strength * 255.0).round() as u32;
        let at = |x: usize| x0 + x as i32 * cw;
        // The backgrounds, in stretches of the same color. The last column's reaches the edge: a full
        // screen program looks complete.
        let mut x = 0;
        let mut colors: Vec<([u8; 3], Option<[u8; 3]>)> = Vec::with_capacity(used);
        for i in 0..used {
            let mut cell = l.row.at(i);
            if cell.fg == Color::DEFAULT
                && let Some(t) = ex.ink.iter().find(|t| t.line == l.abs && (t.from..t.to).contains(&i))
            {
                cell.fg = t.color;
            }
            colors.push(self.colors(core, &cell, t));
        }
        // What the drawing of a progress covers, and how much of what is below still shows.
        let art = l.live.and_then(|s| match &s.fill {
            Fill::Art { pm, dy, show } => Some((s.from..s.to, pm, *dy, *show)),
            Fill::Ink { .. } => None,
        });
        let under = |x: usize| art.as_ref().filter(|a| a.0.contains(&x)).map_or(1.0, |a| 1.0 - a.3);
        while x < used {
            let bg = colors[x].1;
            let from = x;
            while x < used && colors[x].1 == bg && under(x) == under(from) {
                x += 1;
            }
            if let Some(bg) = bg.filter(|_| under(from) > 0.0) {
                let r = Area::new(at(from), y, at(x), y + ch).meet(&l.band);
                if t.strength < 1.0 {
                    c.blend(r, Rgba::rgb8(bg[0], bg[1], bg[2]).with_alpha(t.strength));
                } else {
                    c.solid(r, bg);
                }
            }
        }
        for p in pictures.iter().filter(|p| p.p.z < 0) {
            c.picture(p.p, p.to, &l.band);
        }
        if let Some((a, b)) = ex.selection.and_then(|s| s.columns(l.abs, cols)) {
            c.blend(Area::new(at(a), y, at(b), y + ch).meet(&l.band), t.selection);
        }
        for (k, (a, b)) in spans(ex.found, l.abs, cols) {
            let color = if ex.found_now == Some(k) { t.found_now } else { t.found };
            c.blend(Area::new(at(a), y, at(b), y + ch).meet(&l.band), color);
        }

        if let Some(s) = l.live
            && let Fill::Ink { front: Some(front), t: time, tint, show, .. } = &s.fill
        {
            // How far it goes, over the spaces too. The edge ripples.
            let (a, b) = (at(s.from) as f32, at(s.to) as f32);
            let edge = a + front * cw as f32;
            let (soft, line) = (tint.with_alpha(0.14 * show * t.strength), tint.with_alpha(0.55 * show * t.strength));
            for py in 0..ch {
                let wave = (py as f32 * 5.0 / ch as f32 + time * 5.0).sin() * m.line * 1.2;
                let e = (edge + wave).clamp(a, b) as i32;
                c.blend(Area::new(a as i32, y + py, e, y + py + 1).meet(&l.band), soft);
                if *front > 0.05 && *front < (s.to - s.from) as f32 - 0.05 {
                    c.blend(Area::new(e, y + py, e + (m.line.round() as i32).max(1), y + py + 1).meet(&l.band), line);
                }
            }
        }
        let shade = |x: usize, fg: [u8; 3]| l.live.map_or(fg, |s| s.shade(x, fg));

        let hover = ex.hover.and_then(|f| span(&f, l.abs, cols));
        let mut x = 0;
        let mut run = String::new();
        while x < used {
            let cell = l.row.at(x);
            let (fg, _) = colors[x];
            let a = cell.attr;
            let style = Style { bold: a.has(Attr::BOLD), italic: a.has(Attr::ITALIC) };
            let cells = if a.has(Attr::WIDE) { 2 } else { 1 };
            let mut n = cells;
            if a.has(Attr::SPACER) || a.has(Attr::SKIP) || a.has(Attr::HIDDEN) {
                x += 1;
                continue;
            }
            let draw = |c: &mut Canvas, d: &Drawn, x: usize| {
                let alpha = (alpha as f32 * under(x)) as u32;
                if alpha > 0 {
                    let fg = shade(x, fg);
                    d.iter().for_each(|g| c.glyph(g, at(x), y, fg, alpha, &l.band));
                }
            };
            if cell.is_cluster() {
                let d = font.cluster(core.clusters.get(&cell), style, cells);
                draw(c, &d, x);
            } else if let Some(ch) = cell.char() {
                if joins(ch) {
                    // A run of symbols of the same style can be joined.
                    run.clear();
                    let mut e = x;
                    while e < used && e - x < 16 && Some(e) != l.cursor && under(e) == under(x) {
                        let k = l.row.at(e);
                        match k.char().filter(|c| joins(*c) && !k.is_cluster()) {
                            Some(c) if k.attr == a && colors[e].0 == fg && k.bg == cell.bg => run.push(c),
                            _ => break,
                        }
                        e += 1;
                    }
                    n = (e - x).max(1);
                    if let Some(d) = (n > 1).then(|| font.joined(&run, style)).flatten() {
                        draw(c, &d, x);
                    } else {
                        for (i, k) in run.chars().enumerate() {
                            draw(c, &font.char(k, style, 1, false), x + i);
                        }
                        if run.is_empty() {
                            draw(c, &font.char(ch, style, 1, false), x);
                        }
                    }
                } else {
                    let room = x + cells >= cols || l.row.at(x + cells).is_blank() || x + cells >= used;
                    draw(c, &font.char(ch, style, cells, room), x);
                }
            }
            for i in (0..n).filter(|i| under(x + i) == 1.0) {
                let fg = shade(x + i, colors[(x + i).min(used - 1)].0);
                self.strokes(c, core, &l.row.at(x + i), fg, m, at(x + i), y, t, &l.band);
            }
            x += n;
        }
        if let Some((span, pm, dy, show)) = &art {
            c.stamp(pm, (at(span.start), y + dy), show * t.strength, &l.band);
        }
        if let Some((a, b)) = hover {
            let color = colors.get(a).map_or(core.theme.fg, |c| c.0);
            let (t, u) = (m.line.round() as i32, y + m.under);
            c.solid(Area::new(at(a), u, at(b.min(used.max(a + 1))), u + t).meet(&l.band), color);
        }
        for p in pictures.iter().filter(|p| p.p.z >= 0) {
            c.picture(p.p, p.to, &l.band);
        }
        if let Some((text, bad)) = &l.note {
            let n = text.chars().count();
            if used + n + 3 <= cols {
                let color = if *bad { t.bad } else { Rgba::rgb8(core.theme.fg[0], core.theme.fg[1], core.theme.fg[2]) };
                let strength = (if *bad { 0.85 } else { 0.45 } * t.strength * 255.0) as u32;
                for (i, k) in text.chars().enumerate() {
                    for d in font.char(k, Style::default(), 1, false).iter() {
                        c.glyph(d, at(cols - n + i), y, color.bytes(), strength, &l.band);
                    }
                }
            }
        }
        if let (Some(cx), Some((text, show))) = (l.cursor, ex.ghost) {
            let alpha = (show * t.strength * 255.0) as u32;
            let mut x = cx;
            for k in text.chars() {
                let n = termkyn_vt::term::width(k);
                for d in font.char(k, Style::default(), n, false).iter() {
                    c.glyph(d, at(x), y, core.theme.fg, alpha, &l.band);
                }
                x += n;
            }
        }
        if let Some(cx) = l.cursor.filter(|_| !ex.preedit.is_empty()) {
            self.preedit(c, core, font, ex.preedit, at(cx), l);
        }
    }

    /// What is being composed, over the text and underlined.
    fn preedit(&self, c: &mut Canvas, core: &Core, font: &mut TermFont, text: &str, x: i32, l: &Line) {
        let m = font.m;
        let widths: Vec<(char, usize)> =
            text.chars().map(|k| (k, termkyn_vt::term::width(k))).filter(|(_, w)| *w > 0).collect();
        let total = widths.iter().map(|w| w.1).sum::<usize>() as i32 * m.w as i32;
        let mut x = x.min(self.x + core.cols() as i32 * m.w as i32 - total).max(self.x);
        c.solid(Area::new(x, l.y, x + total, l.y + m.h as i32).meet(&l.band), core.theme.bg);
        let u = l.y + m.under;
        c.solid(Area::new(x, u, x + total, u + m.line as i32 + 1).meet(&l.band), core.theme.fg);
        for (k, w) in widths {
            for g in font.char(k, Style::default(), w, false).iter() {
                c.glyph(g, x, l.y, core.theme.fg, 255, &l.band);
            }
            x += (w * m.w) as i32;
        }
    }

    /// Underlines, strikethrough and overline.
    #[allow(clippy::too_many_arguments)]
    fn strokes(
        &self,
        c: &mut Canvas,
        core: &Core,
        cell: &Cell,
        fg: [u8; 3],
        m: crate::termfont::Metrics,
        x: i32,
        y: i32,
        tones: &Tones,
        band: &Area,
    ) {
        let a = cell.attr;
        let extra = core.extras.get(cell.extra);
        let link = extra.is_some_and(|e| e.link.is_some());
        let u = a.underline();
        if u == Underline::None && !link && !a.has(Attr::STRIKE | Attr::OVERLINE) {
            return;
        }
        let (w, t) = (m.w as i32, (m.line.round() as i32).max(1));
        let color = extra.map(|e| e.underline).filter(|c| *c != Color::DEFAULT).map_or(fg, |c| core.rgb(c, true));
        let ink = |c: [u8; 3]| Rgba::rgb8(c[0], c[1], c[2]).with_alpha(tones.strength);
        let mut bar = |x0: i32, x1: i32, y0: i32, color: Rgba| {
            c.blend(Area::new(x + x0, y0, x + x1, y0 + t).meet(band), color);
        };
        let uy = y + m.under;
        match u {
            Underline::None if link => {
                // A link set by the program: dots, until the pointer goes over it.
                let step = (2 * t).max(2);
                for k in (0..w).step_by(2 * step as usize) {
                    bar(k, (k + step).min(w), uy, ink(color).fade(0.55));
                }
            }
            Underline::None => {}
            Underline::Single => bar(0, w, uy, ink(color)),
            Underline::Double => {
                let low = (uy + t).min(y + m.h as i32 - t);
                bar(0, w, low - 2 * t, ink(color));
                bar(0, w, low, ink(color));
            }
            Underline::Dotted => {
                for k in (0..w).step_by(2 * t as usize) {
                    bar(k, (k + t).min(w), uy, ink(color));
                }
            }
            Underline::Dashed => {
                let d = (w / 3).max(1);
                bar(0, d, uy, ink(color));
                bar(w - d, w, uy, ink(color));
            }
            Underline::Curly => {
                let amp = (m.h as f32 / 14.0).max(1.2);
                let mid = (uy as f32 + t as f32 / 2.0).min((y + m.h as i32) as f32 - amp - t as f32 / 2.0);
                let half = m.line.max(1.0) / 2.0 + 0.2;
                let c2 = ink(color);
                for k in 0..w {
                    let wave = mid + amp * ((k as f32 + 0.5) / w as f32 * std::f32::consts::TAU).sin();
                    for py in (wave - half - 1.0).floor() as i32..=(wave + half + 1.0).ceil() as i32 {
                        let d = (py as f32 + 0.5 - wave).abs();
                        let cov = (half + 0.5 - d).clamp(0.0, 1.0);
                        if cov > 0.0 {
                            c.blend(Area::new(x + k, py, x + k + 1, py + 1).meet(band), c2.fade(cov));
                        }
                    }
                }
            }
        }
        if a.has(Attr::STRIKE) {
            c.blend(Area::new(x, y + m.strike, x + w, y + m.strike + t).meet(band), ink(fg));
        }
        if a.has(Attr::OVERLINE) {
            c.blend(Area::new(x, y, x + w, y + t).meet(band), ink(fg));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_cursor(
        &mut self,
        c: &mut Canvas,
        core: &Core,
        font: &mut TermFont,
        t: &Tones,
        (r, clip): (Area, Area),
        caret: Caret,
        ex: &Extras,
    ) {
        let color = core.colors.cursor.unwrap_or(core.theme.cursor);
        let ink = Rgba::rgb8(color[0], color[1], color[2]).with_alpha(t.strength.max(0.75));
        let (w, h) = (r.x1 - r.x0, r.y1 - r.y0);
        let frame = |t: i32| {
            [
                Area::new(r.x0, r.y0, r.x1, r.y0 + t),
                Area::new(r.x0, r.y1 - t, r.x1, r.y1),
                Area::new(r.x0, r.y0 + t, r.x0 + t, r.y1 - t),
                Area::new(r.x1 - t, r.y0 + t, r.x1, r.y1 - t),
            ]
        };
        if !caret.focus {
            // Without focus, just a thin frame; fainter if that is already how it looks with it.
            let ink = if caret.style == CursorStyle::Outline { ink.with_alpha(ink.a * 0.5) } else { ink };
            for e in frame((font.m.line.round() as i32).max(1)) {
                c.blend(e.meet(&clip), ink);
            }
            return;
        }
        // What it covers with color, where the letter below has to change to stay readable.
        let (across, down) = (caret.width.clamp(1, w), caret.width.clamp(1, h));
        let full = match caret.style {
            CursorStyle::Block => r,
            CursorStyle::Rounded => {
                c.rounded(r, (w.min(h) as f32 * 0.35).max(2.0), ink, &clip);
                r
            }
            CursorStyle::Half => Area { y0: r.y0 + h / 2, ..r },
            CursorStyle::Bar => Area { x1: r.x0 + across, ..r },
            CursorStyle::Underline => Area { y0: r.y1 - down, ..r },
            CursorStyle::Outline => {
                // At most, a hole of a third of the cell.
                for e in frame(caret.width.clamp(1, (w / 3).max(1))) {
                    c.blend(e.meet(&clip), ink);
                }
                return;
            }
            CursorStyle::Corners => {
                let t = caret.width.clamp(1, (w / 3).max(1));
                let (lx, ly) = ((w * 2 / 5).max(t), (h / 4).max(t));
                for (x0, x1, side) in [(r.x0, r.x0 + lx, r.x0), (r.x1 - lx, r.x1, r.x1 - t)] {
                    for e in [
                        Area::new(x0, r.y0, x1, r.y0 + t),
                        Area::new(side, r.y0 + t, side + t, r.y0 + ly),
                        Area::new(side, r.y1 - ly, side + t, r.y1 - t),
                        Area::new(x0, r.y1 - t, x1, r.y1),
                    ] {
                        c.blend(e.meet(&clip), ink);
                    }
                }
                return;
            }
        };
        let r2 = full.meet(&clip);
        if caret.style != CursorStyle::Rounded {
            c.blend(r2, ink);
        }
        // A thin line does not hide the letter.
        let thin = match caret.style {
            CursorStyle::Bar => across * 2 < w,
            CursorStyle::Underline => down * 4 < h,
            _ => false,
        };
        if thin || !ex.preedit.is_empty() {
            return;
        }
        // The letter below, in the background color.
        let (cx, cy) = core.cursor();
        let Some(row) = core.grid.line(core.view_top() + cy) else { return };
        let cell = row.at(cx);
        let (fg, bg) = self.colors(core, &cell, t);
        let back = bg.unwrap_or(core.theme.bg);
        let to = |c: [u8; 3]| Rgba::rgb8(c[0], c[1], c[2]);
        let ink = if to(back).contrast(&to(color)) >= 2.5 { back } else { fg };
        let ink = if to(ink).contrast(&to(color)) >= 2.0 {
            ink
        } else if to(color).is_dark() {
            [255; 3]
        } else {
            [0; 3]
        };
        let style = Style { bold: cell.attr.has(Attr::BOLD), italic: cell.attr.has(Attr::ITALIC) };
        let cells = if cell.attr.has(Attr::WIDE) { 2 } else { 1 };
        // The first letter of the suggestion shows too.
        let ghost = ex.ghost.filter(|_| cell.is_blank()).and_then(|g| g.0.chars().next());
        let d = if cell.attr.has(Attr::HIDDEN) {
            return;
        } else if let Some(k) = ghost {
            font.char(k, style, termkyn_vt::term::width(k), false)
        } else if cell.is_cluster() {
            font.cluster(core.clusters.get(&cell), style, cells)
        } else {
            match cell.char() {
                Some(k) => font.char(k, style, cells, false),
                None => return,
            }
        };
        let (x, y) = (self.x + (cx * font.m.w) as i32, self.y + ex.shift + (cy * font.m.h) as i32);
        for g in d.iter() {
            c.glyph(g, x, y, ink, 255, &r2);
        }
    }
}

struct Line<'a> {
    row: &'a Row,
    abs: usize,
    y: i32,
    band: Area,
    cursor: Option<usize>,
    note: Option<(String, bool)>,
    live: Option<&'a Shine>,
}

/// A duration, short: “3.2 s”, “1 min 5 s”, “2 h 10 min”.
pub fn duration(d: std::time::Duration) -> String {
    let s = d.as_secs();
    if s < 60 {
        let v = d.as_millis() as f32 / 1000.0;
        return crate::trf!("{} s", i18n::decimal(&if s < 10 { format!("{v:.1}") } else { format!("{v:.0}") }));
    }
    if s < 3600 { format!("{} min {} s", s / 60, s % 60) } else { format!("{} h {} min", s / 3600, s / 60 % 60) }
}

/// The columns of `m` on line `l`.
fn span(m: &Match, l: usize, cols: usize) -> Option<(usize, usize)> {
    let ((l0, x0), (l1, x1)) = *m;
    if l < l0 || l > l1 {
        return None;
    }
    let r = (if l == l0 { x0 } else { 0 }, if l == l1 { x1 } else { cols });
    (r.0 < r.1).then_some(r)
}

/// The matches that touch line `l` (the list is in order).
fn spans(list: &[Match], l: usize, cols: usize) -> impl Iterator<Item = (usize, (usize, usize))> {
    let from = list.partition_point(|m| m.1.0 < l);
    list[from..]
        .iter()
        .enumerate()
        .take_while(move |(_, m)| m.0.0 <= l)
        .filter_map(move |(i, m)| span(m, l, cols).map(|s| (from + i, s)))
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    std::array::from_fn(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round() as u8)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::config::{Config, Text};
    use crate::theme::{self, SystemLook};
    use termkyn_vt::Term;

    pub const TONES: Tones = Tones {
        selection: Rgba { r: 0.3, g: 0.5, b: 1.0, a: 0.4 },
        found: Rgba { r: 1.0, g: 0.8, b: 0.2, a: 0.3 },
        found_now: Rgba { r: 1.0, g: 0.6, b: 0.1, a: 0.6 },
        good: Rgba { r: 0.3, g: 0.8, b: 0.5, a: 1.0 },
        bad: Rgba { r: 1.0, g: 0.4, b: 0.4, a: 1.0 },
        busy: Rgba { r: 1.0, g: 0.7, b: 0.2, a: 1.0 },
        readable: false,
        bold: Bold::Same,
        strength: 1.0,
        marks: true,
    };

    pub struct Bench {
        pub t: Term,
        pub font: TermFont,
        pub view: View,
        pub px: Vec<u8>,
        pub w: i32,
        pub h: i32,
    }

    impl Bench {
        pub fn new(cols: usize, rows: usize, size: f32, scale: f32) -> Bench {
            let sys = SystemLook { dark: true, accent: None };
            let mut t = Term::new(cols, rows, 1000);
            t.set_theme(theme::terminal(&Config::factory(), &sys));
            let font = TermFont::new(&Text { ligatures: true, ..Text::default() }, size, scale, None);
            let pad = 12;
            let (w, h) = ((cols * font.m.w) as i32 + 2 * pad, (rows * font.m.h) as i32 + 2 * pad);
            let view = View { x: pad, y: pad, clip: Area::new(0, 0, w, h), ..View::default() };
            Bench { t, font, view, px: vec![0; (w * h * 4) as usize], w, h }
        }

        pub fn draw(&mut self, ex: &Extras) -> Vec<Area> {
            let mut damage = Vec::new();
            let mut c = Canvas { data: &mut self.px, w: self.w, h: self.h };
            let back = vec![[0x1a, 0x1b, 0x21, 255]; self.h as usize];
            self.view.draw(&mut c, &self.t, &mut self.font, &back, &TONES, ex, &mut damage);
            damage
        }

        pub fn save(&self, name: &str) {
            let Ok(dir) = std::env::var("TERMKYN_SHOTS") else { return };
            let mut p = tiny_skia::Pixmap::new(self.w as u32, self.h as u32).unwrap();
            p.data_mut().copy_from_slice(&self.px);
            crate::gfx::save_png(&p, &format!("{dir}/{name}.png"));
        }
    }

    pub const SAMPLE: &str = "\x1b]133;A\x07\x1b[1;32mana@home\x1b[0m \x1b[1;34m~/projects\x1b[0m \u{e0b0} \u{f07c} ls -la => != === -> <=\r\n\
        \x1b[31mred \x1b[32mgreen \x1b[33myellow \x1b[34mblue \x1b[35mmagenta \x1b[36mcyan\x1b[0m normal \x1b[2mfaint\x1b[0m\r\n\
        \x1b[1mbold \x1b[3mboth\x1b[0m \x1b[3mitalic\x1b[0m \x1b[4munderlined\x1b[0m \x1b[4:3m\x1b[58;5;1mwavy\x1b[0m \x1b[9mstruck\x1b[0m \x1b[7minverted\x1b[0m\r\n\
        ┌──────┬──────┐ ╔══╦══╗ ╭──╮ ▁▂▃▄▅▆▇█ ░▒▓ ⣿⡇⠿\r\n\
        │ box  │ more │ ║  ║  ║ │  │ \x1b[44m fill \x1b[48;2;200;80;40m color \x1b[0m\r\n\
        └──────┴──────┘ ╚══╩══╝ ╰──╯ àéîõü ñ ¿? e\u{301} ¡!\r\n";

    /// Bold text gets its color, like dnf's new versions, only when the program chose no other.
    #[test]
    fn bold_in_color() {
        let blue = [0x3d, 0xae, 0xe9];
        let seen = |text: &str, bold: Bold| {
            let mut b = Bench::new(8, 1, 12.0, 1.0);
            b.t.feed(text.as_bytes());
            let cell = b.t.grid.row(0).at(0);
            let got = b.view.colors(&b.t, &cell, &Tones { bold, ..TONES });
            let core: &Core = &b.t;
            (got, [core.rgb(Color::DEFAULT, true), core.rgb(Color::index(1), true), core.rgb(Color::index(9), true)])
        };
        let ((f, b), [fg, ..]) = seen("\x1b[1mx", Bold::Ink(blue));
        assert_eq!((f, b), (blue, None));
        assert_eq!(seen("\x1b[1mx", Bold::Same).0.0, fg);
        assert_eq!(seen("\x1b[1mx", Bold::Bright).0.0, fg);
        // Not bold, with a color or a background of its own, inverted, or in a program with its own.
        for text in [
            "x",
            "\x1b[1;31mx",
            "\x1b[1;44mx",
            "\x1b[1;7mx",
            "\x1b]10;#abcdef\x07\x1b[1mx",
            "\x1b]11;#102030\x07\x1b[1mx",
        ] {
            let ((f, b), _) = seen(text, Bold::Ink(blue));
            assert!(f != blue && b != Some(blue), "{text:?}");
        }
        let ((f, _), [_, red, bright]) = seen("\x1b[1;31mx", Bold::Bright);
        assert!(f == bright && f != red);
    }

    /// Painting in pieces gives the same as painting everything again.
    #[test]
    fn what_changed_equals_everything() {
        let mut b = Bench::new(64, 12, 12.0, 1.0);
        let cur = |b: &Bench| Extras {
            cursor: caret(CursorStyle::Block.asked(b.t.modes.shape), 2, true),
            ..Extras::default()
        };
        b.t.feed(SAMPLE.as_bytes());
        let ex = cur(&b);
        assert!(b.draw(&ex).len() >= 12);
        b.save("sample");
        assert!(b.draw(&ex).is_empty(), "without changes nothing is painted");
        let mut rng = 7u32;
        let pieces = [
            "some ",
            "\r\n",
            "\x1b[3;5Hx=>y",
            "\x1b[H\x1b[2K",
            "\x1b[41mz\x1b[m",
            "日本",
            "\x1b[5S",
            "\x1b[2J",
            SAMPLE,
        ];
        for step in 0..300 {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            b.t.feed(pieces[(rng >> 16) as usize % pieces.len()].as_bytes());
            let found = [
                ((b.t.view_top() + 2, 1), (b.t.view_top() + 2, 6)),
                ((b.t.view_top() + 4, 0), (b.t.view_top() + 5, 3)),
            ];
            let n = if step % 3 == 0 { 2 } else { 0 };
            let cells = (b.font.m.w as f32, b.font.m.h as f32);
            let ex = Extras {
                cursor: caret(CursorStyle::ALL[step % CursorStyle::ALL.len()], 1 + step as i32 % 9, step % 5 != 0),
                found: &found[..n],
                found_now: (step % 2 == 0).then_some(0),
                shift: if step % 7 == 0 { 5 } else { 0 },
                cursor_at: (step % 4 == 0).then_some((cells.0 * 3.4, cells.1 * 2.6)),
                ..Extras::default()
            };
            b.draw(&ex);
            let got = b.px.clone();
            b.view.forget();
            b.draw(&ex);
            assert!(got == b.px, "step {step}");
        }
    }

    /// At its own size it is copied directly: it has to give the same as the general path, also
    /// when cut off by the edges and with transparency.
    #[test]
    fn direct_image_equals_the_general_one() {
        let (w, h) = (23u32, 17u32);
        let rgba: Vec<u8> = (0..w * h * 4).map(|i| (i.wrapping_mul(2_654_435_761) >> 23) as u8).collect();
        // Another one that is nearly empty: it is stored in another way.
        let mut few = rgba.clone();
        few.as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
            .filter(|(i, _)| i / 5 % 6 != 0)
            .for_each(|(_, p)| *p = [0; 4]);
        let images = [rgba, few].map(|d| std::rc::Rc::new(termkyn_vt::image::Image::new(w, h, d)));
        assert!(images[1].bytes() < images[0].bytes() / 2);
        let clip = Area::new(0, 0, 40, 30);
        let spots = [(5, 4, (0, 0, w, h)), (-7, -3, (0, 0, w, h)), (30, 20, (0, 0, w, h)), (2, 2, (4, 3, 11, 9))];
        for (image, (x, y, src)) in images.iter().flat_map(|i| spots.map(|s| (i, s))) {
            let (image, px) = (image.clone(), (src.2, src.3));
            let p = Placement { image, id: 0, pid: 0, key: 1, col: 0, cols: 1, rows: 1, dx: 0, dy: 0, px, src, z: 0 };
            let (sw, sh) = (src.2 as i32, src.3 as i32);
            let mut a = vec![90u8; 40 * 30 * 4];
            Canvas { data: &mut a, w: 40, h: 30 }.picture(&p, Area::new(x, y, x + sw, y + sh), &clip);
            // Point by point, without the function.
            let mut buf = Vec::new();
            let mut b = vec![90u8; 40 * 30 * 4];
            for (j, i) in (0..sh).flat_map(|j| (0..sw).map(move |i| (j, i))) {
                let (px, py) = (x + i, y + j);
                if !(0..40).contains(&px) || !(0..30).contains(&py) {
                    continue;
                }
                let row = p.image.row(src.1 + j as u32, &mut buf);
                let s = &row[((src.0 as i32 + i) * 4) as usize..][..4];
                let o = &mut b[((py * 40 + px) * 4) as usize..][..4];
                let a = u32::from(s[3]);
                for c in 0..3 {
                    let old = div255(u32::from(o[2 - c]) * (255 - a));
                    o[2 - c] = (div255(u32::from(s[c]) * a) + old).min(255) as u8;
                }
                o[3] = (a + div255(u32::from(o[3]) * (255 - a))).min(255) as u8;
            }
            assert_eq!(a, b, "at {x}, {y}");
        }
    }

    /// An image requested with a size in cells fills them completely.
    #[test]
    fn image_in_cells() {
        let mut b = Bench::new(12, 6, 12.0, 1.0);
        let red = termkyn_vt::image::to_base64(&[255, 0, 0].repeat(4 * 4));
        b.t.feed(format!("\x1b_Ga=T,f=24,s=4,v=4,c=3,r=2,q=2;{red}\x1b\\").as_bytes());
        b.draw(&Extras::default());
        let (cw, ch) = (b.font.m.w, b.font.m.h);
        let at = |x: usize, y: usize| b.px[((y + b.view.y as usize) * b.w as usize + x + b.view.x as usize) * 4 + 2];
        assert_eq!((at(cw * 3 - 1, ch * 2 - 1), at(0, 0)), (255, 255));
        assert_ne!(at(cw * 3 + 1, ch * 2 - 1), 255);
        assert_ne!(at(0, ch * 2 + 1), 255);
    }

    fn caret(style: CursorStyle, width: i32, focus: bool) -> Option<Caret> {
        Some(Caret { style, width, focus })
    }

    /// Each cursor paints what it should and never leaves its cell, whatever its thickness.
    #[test]
    fn cursor_styles_and_thickness() {
        for scale in [1.0, 1.5, 2.0] {
            let mut b = Bench::new(12, 3, 12.0, scale);
            b.t.feed(b"\x1b[2;4H\x1b[2;3H");
            b.draw(&Extras::default());
            let clean = b.px.clone();
            let (cw, ch) = (b.font.m.w as i32, b.font.m.h as i32);
            let (x0, y0) = (b.view.x + 2 * cw, b.view.y + ch);
            // How many pixels change, and the box around them, from the corner of the cell.
            let mut paint = |style, width, focus| {
                b.view.forget();
                b.draw(&Extras { cursor: caret(style, width, focus), ..Extras::default() });
                let mut r = Area::default();
                let mut n = 0;
                for (i, (p, q)) in b.px.chunks_exact(4).zip(clean.chunks_exact(4)).enumerate() {
                    if p != q {
                        let (x, y) = (i as i32 % b.w - x0, i as i32 / b.w - y0);
                        r = r.join(&Area::new(x, y, x + 1, y + 1));
                        n += 1;
                    }
                }
                (n, r)
            };
            let cell = Area::new(0, 0, cw, ch);
            assert_eq!(paint(CursorStyle::Block, 2, true), (cw * ch, cell));
            assert_eq!(paint(CursorStyle::Half, 2, true), (cw * (ch - ch / 2), Area { y0: ch / 2, ..cell }));
            let (n, r) = paint(CursorStyle::Rounded, 2, true);
            assert!(r == cell && n < cw * ch && n > cw * ch * 8 / 10, "{n} {r:?}");
            for t in [1, 2, 3, 5, 8, 16, 99] {
                let (bar, line) = (t.min(cw), t.min(ch));
                assert_eq!(paint(CursorStyle::Bar, t, true), (bar * ch, Area { x1: bar, ..cell }));
                assert_eq!(paint(CursorStyle::Underline, t, true), (cw * line, Area { y0: ch - line, ..cell }));
                // The ones with a hole keep it.
                let k = t.min(cw / 3);
                assert_eq!(paint(CursorStyle::Outline, t, true), (cw * ch - (cw - 2 * k) * (ch - 2 * k), cell));
                let (n, r) = paint(CursorStyle::Corners, t, true);
                assert!(r == cell && n < paint(CursorStyle::Outline, t, true).0, "{t}: {n} {r:?}");
            }
            // Without focus all are the same thin frame.
            for &s in CursorStyle::ALL {
                assert_eq!(paint(s, 8, false), paint(CursorStyle::Block, 1, false), "{s:?}");
            }
        }
    }

    /// With the cursor traveling between two rows, a change in one does not draw it twice in the
    /// other.
    #[test]
    fn cursor_between_two_rows() {
        for focus in [true, false] {
            let mut b = Bench::new(20, 6, 12.0, 1.0);
            let at = Some((3.0 * b.font.m.w as f32, 1.5 * b.font.m.h as f32));
            let ex = Extras { cursor: caret(CursorStyle::Block, 2, focus), cursor_at: at, ..Extras::default() };
            b.t.feed(b"red\r\ntan\r\nblue\r\nyellow\r\n");
            // Translucent: drawn twice, it shows.
            let half = Tones { strength: 0.5, ..TONES };
            let draw = |b: &mut Bench| {
                let mut c = Canvas { data: &mut b.px, w: b.w, h: b.h };
                let back = vec![[0x1a, 0x1b, 0x21, 255]; b.h as usize];
                b.view.draw(&mut c, &b.t, &mut b.font, &back, &half, &ex, &mut Vec::new());
            };
            draw(&mut b);
            b.t.feed(b"\x1b7\x1b[2;1Hmore\x1b8");
            draw(&mut b);
            let got = b.px.clone();
            b.view.forget();
            draw(&mut b);
            assert!(got == b.px, "focus: {focus}");
        }
    }

    #[test]
    fn cursor_and_rows() {
        let mut b = Bench::new(20, 6, 12.0, 1.0);
        b.t.feed(b"some");
        let ex = Extras { cursor: caret(CursorStyle::Block, 2, true), ..Extras::default() };
        b.draw(&ex);
        b.t.feed(b"x");
        assert_eq!(b.draw(&ex).len(), 1, "typing a letter paints one row");
        b.t.feed(b"\r\n");
        assert!(b.draw(&ex).len() <= 2);
        // With odd scales nothing is left outside either.
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let mut b = Bench::new(64, 8, 11.0, scale);
            b.t.feed(SAMPLE.as_bytes());
            b.draw(&Extras { cursor: caret(CursorStyle::Bar, 2, true), ..Extras::default() });
            b.save(&format!("sample-{scale}"));
        }
    }
}
