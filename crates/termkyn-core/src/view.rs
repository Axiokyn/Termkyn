//! La pantalla de una terminal: dibuja las celdas y vuelve a pintar solo los renglones que
//! cambiaron.

use crate::color::Rgba;
use crate::fontdb::Style;
use crate::i18n;
use crate::termfont::{Drawn, Glyph, Ink, TermFont, joins};
use std::collections::HashMap;
use std::rc::Rc;
use termkyn_vt::grid::Row;
use termkyn_vt::image::Placement;
use termkyn_vt::select::{Match, Selection};
use termkyn_vt::term::{Core, CursorShape};
use termkyn_vt::{Attr, Cell, Color, Underline};

/// Un rectángulo en píxeles: desde, hasta (sin incluir).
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

/// Un dibujo de píxeles RGBA con la opacidad ya aplicada.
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

    /// El fondo de la ventana: un color por fila de píxeles.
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
                self.span(r.x0, r.x1, y).as_chunks_mut::<4>().0.fill([c[0], c[1], c[2], 255]);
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
        let c = c.map(u32::from);
        for py in r.y0..r.y1 {
            let row = (py - y) as usize * g.w + skip;
            let out = self.span(r.x0, r.x1, py).as_chunks_mut::<4>().0;
            match &g.ink {
                Ink::Mask(m) => {
                    for (p, cov) in out.iter_mut().zip(&m[row..row + n]) {
                        let a = div255(u32::from(*cov) * alpha);
                        if a == 0 {
                            continue;
                        }
                        let inv = 255 - a;
                        for k in 0..3 {
                            p[k] = div255(c[k] * a + u32::from(p[k]) * inv) as u8;
                        }
                        p[3] = (a + div255(u32::from(p[3]) * inv)) as u8;
                    }
                }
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

    /// Una imagen, estirada a `to`.
    fn picture(&mut self, p: &Placement, to: Area, clip: &Area) {
        let r = to.meet(clip).meet(&self.area());
        if r.empty() || p.image.w == 0 || p.image.h == 0 {
            return;
        }
        let (sx, sy, sw, sh) = p.src;
        let (tw, th) = ((to.x1 - to.x0) as u64, (to.y1 - to.y0) as u64);
        let at = |v: i32, o: i32, n: u32, t: u64| (((v - o) as u64 * 2 + 1) * u64::from(n) / (2 * t)) as u32;
        // Al achicar, el promedio de los puntos que caen adentro.
        let (kx, ky) = ((u64::from(sw) / tw).clamp(1, 8) as u32, (u64::from(sh) / th).clamp(1, 8) as u32);
        for y in r.y0..r.y1 {
            let iy = sy + at(y, to.y0, sh, th);
            let w = p.image.w;
            let out = self.span(r.x0, r.x1, y).as_chunks_mut::<4>().0;
            for (o, x) in out.iter_mut().zip(r.x0..) {
                let ix = sx + at(x, to.x0, sw, tw);
                let mut sum = [0u32; 4];
                let mut n = 0;
                for j in 0..ky {
                    for i in 0..kx {
                        let (px, py) = ((ix + i).saturating_sub(kx / 2), (iy + j).saturating_sub(ky / 2));
                        if px < w && py < p.image.h {
                            let k = ((py * w + px) * 4) as usize;
                            if let Some(s) = p.image.rgba.get(k..k + 4) {
                                let a = u32::from(s[3]);
                                for c in 0..3 {
                                    sum[c] += u32::from(s[c]) * a;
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
                    o[c] = (div255(sum[c] / n) + div255(u32::from(o[c]) * (255 - a))).min(255) as u8;
                }
                o[3] = (a + div255(u32::from(o[3]) * (255 - a))).min(255) as u8;
            }
        }
    }
}

/// Un renglón suelto con la letra de la terminal (para las muestras de los ajustes).
pub fn plain_text(pm: &mut tiny_skia::Pixmap, font: &mut TermFont, text: &str, (x, y): (i32, i32), c: Rgba) {
    let (w, h) = (pm.width() as i32, pm.height() as i32);
    let mut canvas = Canvas { data: pm.data_mut(), w, h };
    let all = canvas.area();
    let [r, g, b, _] = c.with_alpha(1.0).premul8();
    let ink = [r, g, b];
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

/// Los colores propios de la app y cómo se ven los del texto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tones {
    pub selection: Rgba,
    pub found: Rgba,
    pub found_now: Rgba,
    pub good: Rgba,
    pub bad: Rgba,
    pub busy: Rgba,
    pub readable: bool,
    pub bold_bright: bool,
    /// 1 si el panel tiene el foco; menos, apagado.
    pub strength: f32,
    /// Marca de cada comando al costado, y cuánto tardó a la derecha.
    pub marks: bool,
}

/// Qué mostrar además del texto.
#[derive(Default)]
pub struct Extras<'a> {
    pub selection: Option<&'a Selection>,
    pub found: &'a [Match],
    pub found_now: Option<usize>,
    /// Lo que se subraya bajo el puntero: desde, hasta.
    pub hover: Option<Match>,
    /// El cursor: forma y si la ventana tiene el foco. `None`: no se ve.
    pub cursor: Option<(CursorShape, bool)>,
    /// Lo que se está componiendo con el teclado (idiomas con método de entrada).
    pub preedit: &'a str,
    /// Cuánto baja el contenido, en píxeles (desplazamiento suave).
    pub shift: i32,
    /// Dónde se ve el cursor si está viajando, en píxeles desde la primera celda.
    pub cursor_at: Option<(f32, f32)>,
}

pub struct View {
    /// Dónde va la primera celda.
    pub x: i32,
    pub y: i32,
    /// Hasta dónde se puede pintar.
    pub clip: Area,
    keys: Vec<u64>,
    contrast: HashMap<([u8; 3], [u8; 3]), [u8; 3]>,
    /// Cómo quedó dibujado el cursor.
    cursor: Option<(Area, CursorShape, bool)>,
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

/// Una mezcla rápida (FNV de 64 bits por palabra).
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
    /// Lo que está pintado ya no sirve.
    pub fn forget(&mut self) {
        self.keys.clear();
        self.cursor = None;
    }

    /// Algo se pintó encima de `r`: esos renglones se vuelven a dibujar.
    pub fn spoiled(&mut self, r: &Area, cell_h: usize, shift: i32) {
        for (i, k) in self.keys.iter_mut().enumerate() {
            let y = self.y + shift + (i as i32 - 1) * cell_h as i32;
            if Area::new(self.clip.x0, y, self.clip.x1, y + cell_h as i32).touches(r) {
                *k = 0;
            }
        }
    }

    /// Dibuja lo que cambió y anota dónde.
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

        // El cursor, donde se ve ahora.
        let wide = core.grid.line(top + cy).is_some_and(|r| r.at(cx).attr.has(Attr::WIDE));
        let cells = if wide { 2 } else { 1 };
        let cur = ex.cursor.filter(|_| live || ex.cursor_at.is_some()).map(|(shape, focus)| {
            let (px, py) = ex.cursor_at.unwrap_or(((cx as i32 * cw) as f32, (cy as i32 * ch) as f32));
            let (px, py) = (self.x + px.round() as i32, self.y + ex.shift + py.round() as i32);
            let t = (m.line.round() as i32).max(1) + 1;
            let r = match shape {
                _ if !focus => Area::new(px, py, px + cw * cells, py + ch),
                CursorShape::Block => Area::new(px, py, px + cw * cells, py + ch),
                CursorShape::Bar => Area::new(px, py, px + t, py + ch),
                CursorShape::Underline => Area::new(px, py + ch - t, px + cw * cells, py + ch),
            };
            (r, shape, focus)
        });
        let cur_area = cur.map_or(Area::default(), |(r, ..)| r);
        let old = std::mem::replace(&mut self.cursor, cur);
        let moved = old != cur;
        let old_cursor = old.map_or(Area::default(), |(r, ..)| r);

        let pictures = self.pictures(core, top, rows, cw, ch, ex.shift);
        let mut hit = false;
        for i in 0..rows + 2 {
            // Un renglón de más arriba y otro abajo, para cuando el contenido está a medio camino.
            let y = self.y + ex.shift + (i as i32 - 1) * ch;
            let band = Area::new(self.clip.x0, y, self.clip.x1, y + ch).meet(&self.clip);
            if band.empty() {
                self.keys[i] = 0;
                continue;
            }
            let abs = (top + i).checked_sub(1).filter(|_| ex.shift != 0 || (1..=rows).contains(&i));
            let row = abs.and_then(|a| core.grid.line(a));
            let mut h = Hash(0xcbf2_9ce4_8422_2325);
            h.add(row.map_or(0, |r| r.seq)).add(font.generation).add(self.epoch).add(y as u64);
            h.add(core.modes.reverse_screen.into());
            let a = abs.unwrap_or(usize::MAX);
            if let Some((x0, x1)) = ex.selection.and_then(|s| s.columns(a, core.cols())) {
                h.add(1 << 40 | (x0 as u64) << 20 | x1 as u64);
            }
            for (k, f) in spans(ex.found, a, core.cols()) {
                h.add(2 << 40 | (f.0 as u64) << 20 | f.1 as u64).add((ex.found_now == Some(k)).into());
            }
            if let Some(f) = ex.hover.and_then(|f| span(&f, a, core.cols())) {
                h.add(3 << 40 | (f.0 as u64) << 20 | f.1 as u64);
            }
            for p in pictures.iter().filter(|p| p.to.touches(&band)) {
                h.add(p.p.key).add((p.to.y0 - y) as u64).add(Rc::as_ptr(&p.p.image) as usize as u64);
            }
            let here = cursor_row.filter(|r| *r + 1 == i);
            if here.is_some() {
                // Las uniones de signos se abren donde está el cursor.
                h.add(4 << 40 | cx as u64);
                for b in ex.preedit.bytes() {
                    h.add(b.into());
                }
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
            hit |= band.touches(&cur_area);
            c.backdrop(band, backdrop);
            if let Some((color, half)) = mark {
                let bar = (2.0 * m.line).round().max(2.0) as i32;
                let x = (self.x - bar - (cw as f32 * 0.7).round() as i32).max(self.clip.x0);
                let pad = if half { ch / 6 } else { 0 };
                c.blend(Area::new(x, y + pad, x + bar, y + ch - if half { ch / 8 } else { 0 }).meet(&band), color);
            }
            if let Some(row) = row {
                let line = Line { row, abs: a, y, band, cursor: here.map(|_| cx), note };
                self.line(c, core, font, tones, ex, &line, &pictures);
            }
            damage.push(band);
        }
        if let Some((r, shape, focus)) = cur
            && (hit || moved)
        {
            self.paint_cursor(c, core, font, tones, r, shape, focus, ex);
        }
    }

    /// Las imágenes a la vista, con su lugar en la ventana.
    fn pictures<'a>(&self, core: &'a Core, top: usize, rows: usize, cw: i32, ch: i32, shift: i32) -> Vec<Shown<'a>> {
        let mut out = Vec::new();
        let first = top.saturating_sub(400).max(core.grid.span().0);
        for l in first..(top + rows + 1).min(core.grid.span().1) {
            let Some(list) = core.grid.line(l).and_then(|r| r.images.as_deref()) else { continue };
            for p in list {
                let y = self.y + shift + (l as i32 - top as i32) * ch + i32::from(p.dy);
                let x = self.x + i32::from(p.col) * cw + i32::from(p.dx);
                let to = Area::new(x, y, x + p.px.0 as i32, y + p.px.1 as i32);
                if to.touches(&self.clip) {
                    out.push(Shown { p, to });
                }
            }
        }
        out.sort_by_key(|s| s.p.z);
        out
    }

    /// La marca del costado: cómo terminó el comando que se escribió en esa línea.
    fn mark(&self, core: &Core, r: &Row, t: &Tones) -> Option<(Rgba, bool)> {
        let id = (r.prompt != 0).then_some(r.prompt)?;
        let c = core.command(id)?;
        let color = match (c.took, c.exit) {
            (None, _) => t.busy,
            (_, Some(0) | None) => t.good,
            _ => t.bad,
        };
        Some((color.fade(t.strength), true))
    }

    /// Cuánto tardó el comando de esa línea (si tardó) y con qué error terminó.
    fn note(&self, core: &Core, r: &Row) -> Option<(String, bool)> {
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

    /// Los dos colores de una celda. El fondo, solo si no es el de la ventana.
    fn colors(&mut self, core: &Core, cell: &Cell, t: &Tones) -> ([u8; 3], Option<[u8; 3]>) {
        let mut fg = cell.fg;
        if t.bold_bright
            && cell.attr.has(Attr::BOLD)
            && let termkyn_vt::cell::ColorKind::Index(i @ 0..8) = fg.kind()
        {
            fg = Color::index(i + 8);
        }
        let mut f = core.rgb(fg, true);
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
        if t.readable && !cell.attr.has(Attr::HIDDEN) {
            f = *self.contrast.entry((f, back)).or_insert_with(|| {
                let to = |c: [u8; 3]| Rgba::rgb8(c[0], c[1], c[2]);
                let [r, g, b, _] = crate::theme::readable(to(f), to(back), 4.5).premul8();
                [r, g, b]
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
        // Los fondos, de a tramos del mismo color. El de la última columna llega hasta el borde: un
        // programa de pantalla completa se ve entero.
        let mut x = 0;
        let mut colors: Vec<([u8; 3], Option<[u8; 3]>)> = Vec::with_capacity(used);
        for i in 0..used {
            colors.push(self.colors(core, &l.row.at(i), t));
        }
        while x < used {
            let bg = colors[x].1;
            let from = x;
            while x < used && colors[x].1 == bg {
                x += 1;
            }
            if let Some(bg) = bg {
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
                for g in d.iter() {
                    c.glyph(g, at(x), y, fg, alpha, &l.band);
                }
            };
            if cell.is_cluster() {
                let d = font.cluster(core.clusters.get(&cell), style, cells);
                draw(c, &d, x);
            } else if let Some(ch) = cell.char() {
                if joins(ch) {
                    // Un tramo de signos del mismo estilo puede ir unido.
                    run.clear();
                    let mut e = x;
                    while e < used && e - x < 16 && Some(e) != l.cursor {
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
            for i in 0..n {
                self.strokes(c, core, &l.row.at(x + i), colors[(x + i).min(used - 1)].0, m, at(x + i), y, t, &l.band);
            }
            x += n;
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
                let [r, g, b, _] = color.with_alpha(1.0).premul8();
                let strength = (if *bad { 0.85 } else { 0.45 } * t.strength * 255.0) as u32;
                for (i, k) in text.chars().enumerate() {
                    for d in font.char(k, Style::default(), 1, false).iter() {
                        c.glyph(d, at(cols - n + i), y, [r, g, b], strength, &l.band);
                    }
                }
            }
        }
        if let Some(cx) = l.cursor.filter(|_| !ex.preedit.is_empty()) {
            self.preedit(c, core, font, ex.preedit, at(cx), l);
        }
    }

    /// Lo que se está componiendo, encima del texto y subrayado.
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

    /// Subrayados, tachado y línea de arriba.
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
                // Un enlace puesto por el programa: puntos, hasta que se pasa por encima.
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
        r: Area,
        shape: CursorShape,
        focus: bool,
        ex: &Extras,
    ) {
        let color = core.colors.cursor.unwrap_or(core.theme.cursor);
        let ink = Rgba::rgb8(color[0], color[1], color[2]).with_alpha(t.strength.max(0.75));
        let line = (font.m.line.round() as i32).max(1);
        let r2 = r.meet(&self.clip);
        if !focus {
            // Sin foco, solo el contorno.
            for e in [
                Area::new(r.x0, r.y0, r.x1, r.y0 + line),
                Area::new(r.x0, r.y1 - line, r.x1, r.y1),
                Area::new(r.x0, r.y0 + line, r.x0 + line, r.y1 - line),
                Area::new(r.x1 - line, r.y0 + line, r.x1, r.y1 - line),
            ] {
                c.blend(e.meet(&self.clip), ink);
            }
            return;
        }
        c.blend(r2, ink);
        if shape != CursorShape::Block || !ex.preedit.is_empty() {
            return;
        }
        // La letra de abajo, con el color del fondo.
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
        let d = if cell.attr.has(Attr::HIDDEN) {
            return;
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
}

/// Un tiempo, corto: «3,2 s», «1 min 5 s», «2 h 10 min».
pub fn duration(d: std::time::Duration) -> String {
    let s = d.as_secs();
    if s < 60 {
        let v = d.as_millis() as f32 / 1000.0;
        return crate::trf!("{} s", i18n::decimal(&if s < 10 { format!("{v:.1}") } else { format!("{v:.0}") }));
    }
    if s < 3600 { format!("{} min {} s", s / 60, s % 60) } else { format!("{} h {} min", s / 3600, s / 60 % 60) }
}

/// Las columnas de `m` en la línea `l`.
fn span(m: &Match, l: usize, cols: usize) -> Option<(usize, usize)> {
    let ((l0, x0), (l1, x1)) = *m;
    if l < l0 || l > l1 {
        return None;
    }
    let r = (if l == l0 { x0 } else { 0 }, if l == l1 { x1 } else { cols });
    (r.0 < r.1).then_some(r)
}

/// Lo encontrado que toca la línea `l` (la lista va en orden).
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
        bold_bright: false,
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
            let Ok(dir) = std::env::var("TERMKYN_CAPTURAS") else { return };
            let mut p = tiny_skia::Pixmap::new(self.w as u32, self.h as u32).unwrap();
            p.data_mut().copy_from_slice(&self.px);
            p.save_png(format!("{dir}/{name}.png")).unwrap();
        }
    }

    pub const SAMPLE: &str = "\x1b]133;A\x07\x1b[1;32mana@casa\x1b[0m \x1b[1;34m~/proyectos\x1b[0m \u{e0b0} \u{f07c} ls -la => != === -> <=\r\n\
        \x1b[31mrojo \x1b[32mverde \x1b[33mamarillo \x1b[34mazul \x1b[35mmagenta \x1b[36mcian\x1b[0m normal \x1b[2mtenue\x1b[0m\r\n\
        \x1b[1mnegrita \x1b[3mlas dos\x1b[0m \x1b[3mcursiva\x1b[0m \x1b[4msubrayado\x1b[0m \x1b[4:3m\x1b[58;5;1mondas\x1b[0m \x1b[9mtachado\x1b[0m \x1b[7minvertido\x1b[0m\r\n\
        ┌──────┬──────┐ ╔══╦══╗ ╭──╮ ▁▂▃▄▅▆▇█ ░▒▓ ⣿⡇⠿\r\n\
        │ caja │ otra │ ║  ║  ║ │  │ \x1b[44m fondo \x1b[48;2;200;80;40m color \x1b[0m\r\n\
        └──────┴──────┘ ╚══╩══╝ ╰──╯ áéíóú ñ ¿? e\u{301} ¡!\r\n";

    /// Pintar de a pedazos da lo mismo que pintar todo de nuevo.
    #[test]
    fn lo_que_cambio_es_igual_a_todo() {
        let mut b = Bench::new(64, 12, 12.0, 1.0);
        let cur = |b: &Bench| Extras { cursor: Some((b.t.modes.shape.unwrap_or_default(), true)), ..Extras::default() };
        b.t.feed(SAMPLE.as_bytes());
        let ex = cur(&b);
        assert!(b.draw(&ex).len() >= 12);
        b.save("muestra");
        assert!(b.draw(&ex).is_empty(), "sin cambios no se pinta nada");
        let mut rng = 7u32;
        let pieces = [
            "hola ",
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
                cursor: Some((CursorShape::Block, step % 5 != 0)),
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
            assert!(got == b.px, "paso {step}");
        }
    }

    #[test]
    fn cursor_y_renglones() {
        let mut b = Bench::new(20, 6, 12.0, 1.0);
        b.t.feed(b"hola");
        let ex = Extras { cursor: Some((CursorShape::Block, true)), ..Extras::default() };
        b.draw(&ex);
        b.t.feed(b"x");
        assert_eq!(b.draw(&ex).len(), 1, "escribir una letra pinta un renglón");
        b.t.feed(b"\r\n");
        assert!(b.draw(&ex).len() <= 2);
        // Con escalas raras tampoco queda nada afuera.
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let mut b = Bench::new(64, 8, 11.0, scale);
            b.t.feed(SAMPLE.as_bytes());
            b.draw(&Extras { cursor: Some((CursorShape::Bar, true)), ..Extras::default() });
            b.save(&format!("muestra-{scale}"));
        }
    }
}
