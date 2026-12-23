//! Drawing in logical coordinates with scale `s` to physical pixels, on the CPU, over a
//! tiny-skia `PixmapMut`. It is Dokyn's, without the OpenGL part.
//!
//! The pixels are blue, green, red and opacity, which is what desktops ask for: that way what is
//! drawn is shown as is. tiny-skia believes they are in another order, but it treats the three
//! colors the same: it is enough to give them to it already swapped.

use crate::color::Rgba;
use crate::geom::Rect;
use crate::glyphs::GlyphCache;
use crate::text::{Fonts, Weight};
use std::collections::HashMap;
use std::rc::Rc;
use tiny_skia::{
    FillRule, FilterQuality, GradientStop, LineCap, LinearGradient, Mask, Paint, Path, PathBuilder, Pattern, Pixmap,
    PixmapMut, PixmapPaint, Point, RadialGradient, Shader, SpreadMode, Stroke, Transform,
};

/// Premultiplied color, in the order of the pixels.
type Premul = [f32; 4];
/// Rectangle `[x, y, width, height]` in physical pixels.
type Quad = [f32; 4];

/// Shadows of up to this many pixels are kept prebuilt (256 KiB each at most).
const SHADOW_IMG_MAX: f32 = 65_536.0;

/// Resources shared by all windows.
pub struct Res {
    pub fonts: Fonts,
    pub glyphs: GlyphCache,
    shadows: HashMap<(u32, u32), Rc<Pixmap>>,
    /// Small shadows already built whole, by physical (radius, blur, width, height).
    shadow_imgs: HashMap<(u32, u32, u32, u32), Rc<Pixmap>>,
}

impl Res {
    pub fn new(fonts: Fonts) -> Res {
        Res { fonts, glyphs: GlyphCache::default(), shadows: HashMap::new(), shadow_imgs: HashMap::new() }
    }

    /// Drops what can be built again (shadows and paths), to free memory when a large menu is
    /// closed.
    pub fn trim(&mut self) {
        self.shadows.clear();
        self.shadow_imgs.clear();
    }

    /// Whole shadow of `w`×`h` pixels built from the `(rad, blur)` base, kept so it can be copied
    /// as is: all the cells of a grid have the same one.
    fn shadow_img(&mut self, rad: u32, blur: u32, w: u32, h: u32) -> Option<Rc<Pixmap>> {
        let key = (rad, blur, w, h);
        if let Some(p) = self.shadow_imgs.get(&key) {
            return Some(p.clone());
        }
        let tile = self.shadow_tile(rad, blur)?;
        let mut pm = Pixmap::new(w, h)?;
        let edge = (rad + 2 * blur) as f32;
        let (fw, fh) = (w as f32, h as f32);
        let e = edge.min(fw * 0.5).min(fh * 0.5);
        let r = (0.0, 0.0, fw, fh);
        if e >= edge && blur >= 12 {
            shadow_fast(&mut pm.as_mut(), &tile, 1.0, r, edge, (0, 0, w as i32, h as i32), true);
        } else {
            shadow_nine(&mut pm.as_mut(), &tile, 1.0, r, e, None);
        }
        let rc = Rc::new(pm);
        if self.shadow_imgs.len() >= 24 {
            self.shadow_imgs.clear();
        }
        self.shadow_imgs.insert(key, rc.clone());
        Some(rc)
    }

    /// Base shadow (9 parts) for a radius and blur in physical pixels.
    fn shadow_tile(&mut self, rad: u32, blur: u32) -> Option<Rc<Pixmap>> {
        let key = (rad, blur);
        if let Some(p) = self.shadows.get(&key) {
            return Some(p.clone());
        }
        let edge = rad + 2 * blur;
        let size = 2 * edge + 4;
        let mut alpha = vec![0u8; (size * size) as usize];
        // Opaque rounded rectangle inside the blur margin.
        let mut pm = Pixmap::new(size, size)?;
        let r = Rect::new(2.0 * blur as f32, 2.0 * blur as f32, (size - 4 * blur) as f32, (size - 4 * blur) as f32);
        if let Some(path) = rrect_path(r, rad as f32) {
            let mut paint = Paint::default();
            paint.set_color(tiny_skia::Color::BLACK);
            paint.anti_alias = true;
            pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        }
        for (i, p) in pm.pixels().iter().enumerate() {
            alpha[i] = p.alpha();
        }
        box_blur(&mut alpha, size as usize, size as usize, blur as usize);
        let mut out = Pixmap::new(size, size)?;
        for (i, px) in out.data_mut().chunks_exact_mut(4).enumerate() {
            px[3] = alpha[i];
        }
        let rc = Rc::new(out);
        if self.shadows.len() > 32 {
            self.shadows.clear();
        }
        self.shadows.insert(key, rc.clone());
        Some(rc)
    }
}

/// The same image, to lend it for a while.
pub fn again<'a>(pm: &'a mut PixmapMut) -> PixmapMut<'a> {
    let (w, h) = (pm.width(), pm.height());
    match PixmapMut::from_bytes(pm.data_mut(), w, h) {
        Some(p) => p,
        None => unreachable!("the size is the one it already had"),
    }
}

/// Swaps red and blue, in place: for the images that come from outside with the red first, or go
/// out that way. By 32-bit words, which the compiler can process several pixels at a time.
pub fn swap_red_blue(bytes: &mut [u8]) {
    let (px, _) = bytes.as_chunks_mut::<4>();
    for p in px {
        let v = u32::from_le_bytes(*p);
        *p = ((v & 0xff00_ff00) | ((v >> 16) & 0xff) | ((v & 0xff) << 16)).to_le_bytes();
    }
}

/// Box blur in 3 passes (approximates a Gaussian), alpha channel only.
pub fn box_blur(a: &mut [u8], w: usize, h: usize, r: usize) {
    if r == 0 || w == 0 || h == 0 {
        return;
    }
    let r = (r / 2).max(1);
    let mut tmp = vec![0u8; a.len()];
    for _ in 0..3 {
        blur_pass(a, &mut tmp, w, h, r, true);
        blur_pass(&tmp, a, w, h, r, false);
    }
}

fn blur_pass(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize, horizontal: bool) {
    let (len, lines) = if horizontal { (w, h) } else { (h, w) };
    let idx = |line: usize, i: usize| if horizontal { line * w + i } else { i * w + line };
    let div = (2 * r + 1) as u32;
    for line in 0..lines {
        let mut acc: u32 = 0;
        for k in 0..=r.min(len.saturating_sub(1)) {
            acc += src[idx(line, k)] as u32;
        }
        for i in 0..len {
            dst[idx(line, i)] = (acc / div) as u8;
            let add = i + r + 1;
            if add < len {
                acc += src[idx(line, add)] as u32;
            }
            if i >= r {
                acc -= src[idx(line, i - r)] as u32;
            }
        }
    }
}

/// Rounded rectangle (radius limited to half of the shorter side).
pub fn rrect_path(r: Rect, rad: f32) -> Option<Path> {
    if r.w <= 0.0 || r.h <= 0.0 {
        return None;
    }
    let rad = rad.max(0.0).min(r.w * 0.5).min(r.h * 0.5);
    if rad < 0.01 && r.w >= 2.0 && r.h >= 2.0 {
        return Some(PathBuilder::from_rect(tiny_skia::Rect::from_xywh(r.x, r.y, r.w, r.h)?));
    }
    let rad = rad.max(0.01);
    // Bézier constant for a quarter circle.
    let k = rad * 0.552_284_8;
    let (x0, y0, x1, y1) = (r.x, r.y, r.right(), r.bottom());
    let mut pb = PathBuilder::new();
    pb.move_to(x0 + rad, y0);
    pb.line_to(x1 - rad, y0);
    pb.cubic_to(x1 - rad + k, y0, x1, y0 + rad - k, x1, y0 + rad);
    pb.line_to(x1, y1 - rad);
    pb.cubic_to(x1, y1 - rad + k, x1 - rad + k, y1, x1 - rad, y1);
    pb.line_to(x0 + rad, y1);
    pb.cubic_to(x0 + rad - k, y1, x0, y1 - rad + k, x0, y1 - rad);
    pb.line_to(x0, y0 + rad);
    pb.cubic_to(x0, y0 + rad - k, x0 + rad - k, y0, x0 + rad, y0);
    pb.close();
    pb.finish()
}

/// "Squircle" (superellipse) like the icon plates.
pub fn squircle_path(r: Rect) -> Option<Path> {
    let mut pb = PathBuilder::new();
    let (cx, cy, a, b) = (r.cx(), r.cy(), r.w * 0.5, r.h * 0.5);
    let n = 5.0f32;
    let steps = 64;
    for i in 0..=steps {
        let t = i as f32 / steps as f32 * std::f32::consts::TAU;
        let (c, s) = (t.cos(), t.sin());
        let x = cx + a * c.signum() * c.abs().powf(2.0 / n);
        let y = cy + b * s.signum() * s.abs().powf(2.0 / n);
        if i == 0 { pb.move_to(x, y) } else { pb.line_to(x, y) }
    }
    pb.close();
    pb.finish()
}

/// Circular arc as Bézier curves (90° each at most). Angles in radians, 0 = up, clockwise.
pub fn arc_path(cx: f32, cy: f32, r: f32, start: f32, sweep: f32) -> Option<Path> {
    let sweep = sweep.clamp(-std::f32::consts::TAU, std::f32::consts::TAU);
    let n = (sweep.abs() / std::f32::consts::FRAC_PI_2).ceil().max(1.0) as usize;
    let step = sweep / n as f32;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    // Point on the circle for an angle measured from the top, clockwise.
    let pt = |a: f32| (cx + r * a.sin(), cy - r * a.cos());
    let tan = |a: f32| (a.cos(), a.sin());
    let mut pb = PathBuilder::new();
    let (x0, y0) = pt(start);
    pb.move_to(x0, y0);
    for i in 0..n {
        let a0 = start + step * i as f32;
        let a1 = a0 + step;
        let (p0, p1) = (pt(a0), pt(a1));
        let (t0, t1) = (tan(a0), tan(a1));
        pb.cubic_to(p0.0 + k * r * t0.0, p0.1 + k * r * t0.1, p1.0 - k * r * t1.0, p1.1 - k * r * t1.1, p1.0, p1.1);
    }
    pb.finish()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HAlign {
    Left,
    Center,
    Right,
}

/// Linear gradient in logical coordinates (the colors already include the global opacity).
#[derive(Clone, Debug)]
pub struct Gradient {
    p0: (f32, f32),
    p1: (f32, f32),
    stops: Vec<(f32, Rgba)>,
}

impl Gradient {
    fn skia(&self) -> Option<Shader<'static>> {
        let st: Vec<GradientStop> = self.stops.iter().map(|(p, c)| GradientStop::new(*p, c.to_skia())).collect();
        LinearGradient::new(
            Point::from_xy(self.p0.0, self.p0.1),
            Point::from_xy(self.p1.0, self.p1.1),
            st,
            SpreadMode::Pad,
            Transform::identity(),
        )
    }

    /// Premultiplied color at `t` (0 = first color, 1 = last).
    fn at(&self, t: f32) -> Premul {
        let t = t.clamp(0.0, 1.0);
        let i = self.stops.iter().position(|(p, _)| *p >= t).unwrap_or(self.stops.len().saturating_sub(1));
        let Some(&(p1, b)) = self.stops.get(i) else { return [0.0; 4] };
        let (p0, a) = if i > 0 { self.stops[i - 1] } else { (p1, b) };
        let k = if p1 > p0 { (t - p0) / (p1 - p0) } else { 1.0 };
        let mix = |x: f32, y: f32| (x + (y - x) * k).clamp(0.0, 1.0);
        let al = mix(a.a, b.a);
        [mix(a.b, b.b) * al, mix(a.g, b.g) * al, mix(a.r, b.r) * al, al]
    }
}

pub struct Painter<'a> {
    pm: PixmapMut<'a>,
    /// Physical size of the target.
    pw: u32,
    ph: u32,
    /// Scale from logical to physical.
    pub s: f32,
    /// Global opacity (for fades).
    pub alpha: f32,
    pub res: &'a mut Res,
    /// Clip (logical) for text and images; changed with `set_clip`.
    clip: Option<Rect>,
    /// Clip mask, for what tiny-skia draws. It is the size of the surface and makes everything
    /// slower: it is only built when something gets cut by the edge (`clip_to`).
    clip_mask: Option<Mask>,
    /// What is about to be drawn needs the mask.
    masked: bool,
    /// `clear()` on the CPU waits for the first drawing: if it is a rectangle that covers
    /// everything, it is painted directly instead of clearing and then blending.
    pending_clear: bool,
}

impl Drop for Painter<'_> {
    fn drop(&mut self) {
        self.flush_clear();
    }
}

impl<'a> Painter<'a> {
    /// Paints with the CPU on `pm`.
    pub fn new(pm: PixmapMut<'a>, s: f32, res: &'a mut Res) -> Painter<'a> {
        let (pw, ph) = (pm.width(), pm.height());
        Painter { pm, pw, ph, s, alpha: 1.0, res, clip: None, clip_mask: None, masked: false, pending_clear: false }
    }

    /// Does the pending clear before painting with the CPU.
    fn flush_clear(&mut self) {
        if self.pending_clear {
            self.pending_clear = false;
            let pm = &mut self.pm;
            pm.fill(tiny_skia::Color::TRANSPARENT);
        }
    }

    /// Limits what is drawn to `c` (logical).
    pub fn set_clip(&mut self, c: Option<Rect>) {
        if self.clip == c {
            return;
        }
        self.clip = c;
        self.clip_mask = None;
    }

    /// Before drawing something that takes up `b` (logical) with tiny-skia: is any of it visible?
    /// Turns the mask on only if the clip cuts it.
    fn clip_to(&mut self, b: Rect) -> bool {
        self.masked = false;
        let Some(c) = self.clip else { return true };
        // One extra pixel for the antialiasing.
        let b = self.phys(b).inset(-1.0);
        let c = self.phys(c);
        if !c.intersects(&b) {
            return false;
        }
        let inside = b.x >= c.x && b.y >= c.y && b.right() <= c.right() && b.bottom() <= c.bottom();
        if !inside {
            self.masked = true;
            if self.clip_mask.is_none() {
                self.clip_mask = self.clip.and_then(|c| self.rect_mask(c));
            }
        }
        true
    }

    /// What may be touched, in physical pixels: the surface limited to the clip.
    fn bounds_phys(&self) -> (i32, i32, i32, i32) {
        let (w, h) = (self.pw as i32, self.ph as i32);
        match self.clip_phys() {
            Some((x0, y0, x1, y1)) => (x0.max(0), y0.max(0), x1.min(w), y1.min(h)),
            None => (0, 0, w, h),
        }
    }

    /// Rounded rectangle on the CPU (`q` in physical pixels), without going through tiny-skia.
    fn rrect_cpu(&mut self, q: Quad, rad: f32, stroke: f32, color: impl Fn(f32) -> Premul) {
        self.flush_clear();
        let bounds = self.bounds_phys();
        let pm = &mut self.pm;
        raster_rrect(pm, q, rad, stroke, bounds, color);
    }

    pub fn clip(&self) -> Option<Rect> {
        self.clip
    }

    fn t(&self) -> Transform {
        Transform::from_scale(self.s, self.s)
    }

    fn phys(&self, r: Rect) -> Rect {
        Rect::new(r.x * self.s, r.y * self.s, r.w * self.s, r.h * self.s)
    }

    fn quad(&self, r: Rect) -> Quad {
        [r.x * self.s, r.y * self.s, r.w * self.s, r.h * self.s]
    }

    fn paint(&self, c: Rgba) -> Paint<'static> {
        let mut p = Paint::default();
        p.set_color(c.fade(self.alpha).to_skia());
        p.anti_alias = true;
        p
    }

    fn premul(&self, c: Rgba) -> Premul {
        let c = c.fade(self.alpha);
        let (r, g, b) = (c.r.clamp(0.0, 1.0), c.g.clamp(0.0, 1.0), c.b.clamp(0.0, 1.0));
        [b * c.a, g * c.a, r * c.a, c.a]
    }

    pub fn width(&self) -> f32 {
        self.pw as f32 / self.s
    }

    pub fn height(&self) -> f32 {
        self.ph as f32 / self.s
    }

    /// Clears everything to transparent.
    pub fn clear(&mut self) {
        self.pending_clear = true;
    }

    pub fn fill_all(&mut self, c: Rgba) {
        let skia = c.fade(self.alpha).to_skia();
        self.pending_clear = false;
        self.pm.fill(skia);
    }

    pub fn fill_rect(&mut self, r: Rect, c: Rgba) {
        if c.a <= 0.0 || r.is_empty() {
            return;
        }
        let s = self.s;
        let (pw, ph) = (r.w * s, r.h * s);
        // Thin lines: align them to whole pixels and without antialiasing (sharper, and
        // tiny-skia has edge cases with rectangles under 2 px).
        let thin = pw < 2.0 || ph < 2.0;
        let q = if thin {
            [(r.x * s).round(), (r.y * s).round(), pw.round().max(1.0), ph.round().max(1.0)]
        } else {
            [r.x * s, r.y * s, pw, ph]
        };
        // With half a pixel of margin: with a fractional scale, the logical width times the scale gives
        // 2560.9998 instead of 2561 (and blending the whole screen costs 40 times more).
        let (fw, fh) = (self.pw as f32 - 0.5, self.ph as f32 - 0.5);
        let covers = q[0] <= 0.5 && q[1] <= 0.5 && q[0] + q[2] >= fw && q[1] + q[3] >= fh;
        if self.pending_clear && covers {
            // On an empty buffer, painting a color that covers everything is copying it, without blending.
            self.pending_clear = false;
            let col = c.fade(self.alpha).to_skia();
            let pm = &mut self.pm;
            pm.fill(col);
            return;
        }
        let col = self.premul(c);
        self.rrect_cpu(q, 0.0, 0.0, |_| col);
    }

    pub fn fill_rrect(&mut self, r: Rect, rad: f32, c: Rgba) {
        if c.a <= 0.0 {
            return;
        }
        if rad * self.s < 0.25 {
            self.fill_rect(r, c);
            return;
        }
        let col = self.premul(c);
        self.rrect_cpu(self.quad(r), rad * self.s, 0.0, |_| col);
    }

    pub fn fill_path(&mut self, path: &Path, c: Rgba) {
        if c.a <= 0.0 {
            return;
        }
        if !self.clip_to(path_rect(path)) {
            return;
        }
        self.flush_clear();
        let p = self.paint(c);
        let t = self.t();
        let pm = &mut self.pm;
        pm.fill_path(path, &p, FillRule::Winding, t, self.clip_mask.as_ref().filter(|_| self.masked));
    }

    pub fn fill_path_grad(&mut self, path: &Path, g: &Gradient) {
        if !self.clip_to(path_rect(path)) {
            return;
        }
        self.flush_clear();
        let Some(shader) = g.skia() else { return };
        let p = Paint { shader, anti_alias: true, ..Paint::default() };
        let t = self.t();
        let pm = &mut self.pm;
        pm.fill_path(path, &p, FillRule::Winding, t, self.clip_mask.as_ref().filter(|_| self.masked));
    }

    pub fn stroke_path(&mut self, path: &Path, width: f32, c: Rgba) {
        self.stroke_path_cap(path, width, c, false);
    }

    /// Stroke with rounded ends (clock hands, gauge rings).
    pub fn stroke_path_round(&mut self, path: &Path, width: f32, c: Rgba) {
        self.stroke_path_cap(path, width, c, true);
    }

    fn stroke_path_cap(&mut self, path: &Path, width: f32, c: Rgba, round: bool) {
        if width <= 0.0 || c.a <= 0.0 {
            return;
        }
        if !self.clip_to(path_rect(path).inset(-width)) {
            return;
        }
        self.flush_clear();
        let p = self.paint(c);
        let cap = if round { LineCap::Round } else { LineCap::Butt };
        let st = Stroke { width, line_cap: cap, ..Stroke::default() };
        let t = self.t();
        let pm = &mut self.pm;
        pm.stroke_path(path, &p, &st, t, self.clip_mask.as_ref().filter(|_| self.masked));
    }

    fn grad(&self, p0: (f32, f32), p1: (f32, f32), stops: &[(f32, Rgba)]) -> Option<Gradient> {
        if stops.is_empty() {
            return None;
        }
        Some(Gradient { p0, p1, stops: stops.iter().map(|(p, c)| (*p, c.fade(self.alpha))).collect() })
    }

    /// Vertical gradient (in logical coordinates).
    pub fn vgrad(&self, y0: f32, y1: f32, stops: &[(f32, Rgba)]) -> Option<Gradient> {
        self.grad((0.0, y0), (0.0, y1), stops)
    }

    pub fn hgrad(&self, x0: f32, x1: f32, stops: &[(f32, Rgba)]) -> Option<Gradient> {
        self.grad((x0, 0.0), (x1, 0.0), stops)
    }

    /// Gradient from one point to another.
    pub fn lgrad(&self, p0: (f32, f32), p1: (f32, f32), stops: &[(f32, Rgba)]) -> Option<Gradient> {
        self.grad(p0, p1, stops)
    }

    pub fn fill_rrect_vgrad(&mut self, r: Rect, rad: f32, top: Rgba, bottom: Rgba) {
        self.fill_rrect_stops(r, rad, &[(0.0, top), (1.0, bottom)]);
    }

    /// Rounded rectangle with a vertical gradient of several colors (top to bottom).
    pub fn fill_rrect_stops(&mut self, r: Rect, rad: f32, stops: &[(f32, Rgba)]) {
        let Some(g) = self.vgrad(r.y, r.bottom(), stops) else { return };
        // Each row is a single color.
        let (y0, h) = (r.y * self.s, (r.h * self.s).max(0.001));
        self.rrect_cpu(self.quad(r), rad * self.s, 0.0, |y| g.at((y - y0) / h));
    }

    pub fn stroke_rrect(&mut self, r: Rect, rad: f32, width: f32, c: Rgba) {
        if width > 0.0 && c.a > 0.0 {
            let col = self.premul(c);
            self.rrect_cpu(self.quad(r), rad.max(0.0) * self.s, width * self.s, |_| col);
        }
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, rad: f32, c: Rgba) {
        if c.a > 0.0 {
            let rad = rad.max(0.1);
            let col = self.premul(c);
            let r = Rect::new(cx - rad, cy - rad, 2.0 * rad, 2.0 * rad);
            self.rrect_cpu(self.quad(r), rad * self.s, 0.0, |_| col);
        }
    }

    /// Radial glow (opaque center that fades out).
    pub fn glow(&mut self, cx: f32, cy: f32, rad: f32, c: Rgba) {
        if let Some(path) = PathBuilder::from_circle(cx, cy, rad.max(0.1)) {
            self.glow_in(&path, (cx, cy), rad, c);
        }
    }

    /// The same glow, without leaving `path`: a shine on a shape.
    pub fn glow_in(&mut self, path: &Path, (cx, cy): (f32, f32), rad: f32, c: Rgba) {
        if rad <= 0.5 || c.a <= 0.0 || !self.clip_to(path_rect(path)) {
            return;
        }
        self.flush_clear();
        let stops = vec![
            GradientStop::new(0.0, c.fade(self.alpha).to_skia()),
            GradientStop::new(1.0, c.with_alpha(0.0).to_skia()),
        ];
        if let Some(shader) = RadialGradient::new(
            Point::from_xy(cx, cy),
            Point::from_xy(cx, cy),
            rad,
            stops,
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            let p = Paint { shader, anti_alias: true, ..Paint::default() };
            let t = self.t();
            let pm = &mut self.pm;
            pm.fill_path(path, &p, FillRule::Winding, t, self.clip_mask.as_ref().filter(|_| self.masked));
        }
    }

    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, c: Rgba) {
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y0);
        pb.line_to(x1, y1);
        if let Some(path) = pb.finish() {
            self.stroke_path(&path, width, c);
        }
    }

    /// Line with rounded ends.
    pub fn line_round(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, c: Rgba) {
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y0);
        pb.line_to(x1, y1);
        if let Some(path) = pb.finish() {
            self.stroke_path_round(&path, width, c);
        }
    }

    /// Circular arc with rounded ends. Angles in radians, 0 = up and clockwise (like a gauge).
    pub fn arc(&mut self, cx: f32, cy: f32, r: f32, start: f32, sweep: f32, width: f32, c: Rgba) {
        if sweep.abs() < 1e-3 || r <= 0.0 {
            return;
        }
        if let Some(path) = arc_path(cx, cy, r, start, sweep) {
            self.stroke_path_round(&path, width, c);
        }
    }

    /// Soft shadow of a rounded rectangle (9 parts, cheap even if the size changes).
    pub fn shadow(&mut self, r: Rect, rad: f32, blur: f32, c: Rgba, dy: f32) {
        self.shadow_with(r, rad, blur, c, dy, true);
    }

    /// Shadow of something opaque that is going to cover it: without the middle (in a large window,
    /// painting it costs more than everything else).
    pub fn shadow_under(&mut self, r: Rect, rad: f32, blur: f32, c: Rgba, dy: f32) {
        self.shadow_with(r, rad, blur, c, dy, false);
    }

    fn shadow_with(&mut self, r: Rect, rad: f32, blur: f32, c: Rgba, dy: f32, center: bool) {
        #[cfg(test)]
        drawn::raise();
        let a = c.a * self.alpha;
        if a <= 0.0 || blur <= 0.0 || r.is_empty() {
            return;
        }
        let s = self.s;
        let radp = (rad.min(r.w * 0.5).min(r.h * 0.5) * s).round().max(0.0) as u32;
        let blurp = (blur * s).round().clamp(1.0, 96.0) as u32;
        let Some(tile) = self.res.shadow_tile(radp, blurp) else { return };
        let edge = (radp + 2 * blurp) as f32;
        // Physical rectangle of the shadow (the original + 2*blur around).
        let x0 = (r.x * s) - 2.0 * blurp as f32;
        let y0 = ((r.y + dy) * s) - 2.0 * blurp as f32;
        let x1 = (r.right() * s) + 2.0 * blurp as f32;
        let y1 = ((r.bottom() + dy) * s) + 2.0 * blurp as f32;
        let e = edge.min((x1 - x0) * 0.5).min((y1 - y0) * 0.5);
        if !self.clip_to(Rect::new(x0 / s, y0 / s, (x1 - x0) / s, (y1 - y0) / s)) {
            return;
        }
        self.flush_clear();
        // Small shadows (that of each icon in a grid) are built once per size and then copied at
        // whole pixels: building them on every frame was almost half the work of changing pages
        // in the constellation.
        let (w, h) = ((x1 - x0).round(), (y1 - y0).round());
        if w >= 1.0
            && h >= 1.0
            && w * h <= SHADOW_IMG_MAX
            && let Some(img) = self.res.shadow_img(radp, blurp, w as u32, h as u32)
        {
            let bounds = self.bounds_phys();
            let pm = &mut self.pm;
            blit_clipped(pm, &img, x0.round() as i32, y0.round() as i32, a, bounds);
            return;
        }
        let bounds = self.bounds_phys();
        let mask = self.clip_mask.as_ref().filter(|_| self.masked);
        let pm = &mut self.pm;
        // On whole pixels it is the same, and otherwise, with some blur, shifting it by less than half
        // a pixel is not noticeable. (The window's went through the slow path: it was almost the whole
        // frame.)
        let whole = [x0, y0, x1, y1].iter().all(|v| (v - v.round()).abs() < 0.01);
        if e >= edge && (whole || blurp >= 6) {
            shadow_fast(pm, &tile, a, (x0, y0, x1, y1), edge, bounds, center);
        } else {
            shadow_nine(pm, &tile, a, (x0, y0, x1, y1), e, mask);
        }
    }
}

/// Shadow in 9 parts with bilinear filtering (works for any size).
fn shadow_nine(
    pm: &mut PixmapMut,
    tile: &Pixmap,
    a: f32,
    (x0, y0, x1, y1): (f32, f32, f32, f32),
    e: f32,
    mask: Option<&Mask>,
) {
    {
        let ts = tile.width() as f32;
        // Columns and rows: [x0, x0+e] [x0+e, x1-e] [x1-e, x1] in the target; in the source
        // [0, e] [e, ts-e] [ts-e, ts].
        let dx = [x0, x0 + e, x1 - e, x1];
        let dyv = [y0, y0 + e, y1 - e, y1];
        let sx = [0.0, e, ts - e, ts];
        let sy = [0.0, e, ts - e, ts];
        for row in 0..3 {
            for col in 0..3 {
                let (dw, dh) = (dx[col + 1] - dx[col], dyv[row + 1] - dyv[row]);
                let (sw, sh) = (sx[col + 1] - sx[col], sy[row + 1] - sy[row]);
                if dw <= 0.0 || dh <= 0.0 || sw <= 0.0 || sh <= 0.0 {
                    continue;
                }
                let Some(dst) = tiny_skia::Rect::from_xywh(dx[col], dyv[row], dw, dh) else { continue };
                let t = Transform::from_translate(dx[col], dyv[row])
                    .pre_scale(dw / sw, dh / sh)
                    .pre_translate(-sx[col], -sy[row]);
                let shader = Pattern::new(tile.as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, a, t);
                let p = Paint { shader, anti_alias: false, ..Paint::default() };
                fill_rect_in(pm, dst, &p, mask);
            }
        }
    }
}

/// Shadow when the base fits whole (the common case): corners copied 1:1, edges stretching a
/// single row or column of the base and the center as a flat color (or nothing, if something
/// opaque is going to cover it: `center`). Without leaving `bounds`.
fn shadow_fast(
    pm: &mut PixmapMut,
    tile: &Pixmap,
    a: f32,
    (x0, y0, x1, y1): (f32, f32, f32, f32),
    edge: f32,
    bounds: (i32, i32, i32, i32),
    center: bool,
) {
    let (x0, y0, x1, y1, edge) =
        (x0.round() as i32, y0.round() as i32, x1.round() as i32, y1.round() as i32, edge as i32);
    let (ts, mid) = (tile.width() as i32, tile.width() as i32 / 2);
    let k = (a.clamp(0.0, 1.0) * 255.0).round() as u32;
    let (inner0, inner1) = (x0 + edge, x1 - edge);
    let stride = pm.width() as usize * 4;
    let (src, data) = (tile.data(), pm.data_mut());
    for py in y0.max(bounds.1)..y1.min(bounds.3) {
        let in_middle = py >= y0 + edge && py < y1 - edge;
        let ty = if py < y0 + edge {
            py - y0
        } else if in_middle {
            mid
        } else {
            ts - (y1 - py)
        };
        let row = &mut data[py as usize * stride..(py as usize + 1) * stride];
        // From column `sx` of the base to `px0..px1` of the target.
        let mut copy = |px0: i32, px1: i32, sx: i32| {
            let (a, b) = (px0.max(bounds.0), px1.min(bounds.2));
            if a < b {
                let from = ((ty * ts + sx + a - px0) * 4) as usize;
                let n = (b - a) as usize * 4;
                blend_row(&mut row[a as usize * 4..b as usize * 4], &src[from..from + n], k);
            }
        };
        copy(x0, inner0, 0);
        copy(inner1, x1, ts - edge);
        let (a, b) = (inner0.max(bounds.0), inner1.min(bounds.2));
        if a < b && (center || !in_middle) {
            let at = ((ty * ts + mid) * 4) as usize;
            let alpha = div255(u32::from(src[at + 3]) * k) as u8;
            blend_span(&mut row[a as usize * 4..b as usize * 4], [0, 0, 0, alpha]);
        }
    }
}

impl Painter<'_> {
    fn clip_phys(&self) -> Option<(i32, i32, i32, i32)> {
        self.clip.map(|c| {
            let (x, y, w, h) = self.phys(c).round_out();
            (x, y, x + w, y + h)
        })
    }

    /// Where an image goes in physical pixels and whether it lands 1:1 (unscaled).
    fn image_dest(&self, pix: &Pixmap, dest: Rect) -> (f32, f32, f32, f32, bool) {
        let s = self.s;
        let (pw, ph) = (pix.width() as f32, pix.height() as f32);
        let (kx, ky) = (dest.w * s / pw, dest.h * s / ph);
        let exact = (kx - 1.0).abs() < 0.001 && (ky - 1.0).abs() < 0.001;
        let (tx, ty) = (dest.x * s, dest.y * s);
        let (tx, ty) = if exact { (tx.round(), ty.round()) } else { (tx, ty) };
        (tx, ty, kx, ky, exact)
    }

    /// Image stretched to `dest` (logical).
    pub fn image(&mut self, pix: &Pixmap, dest: Rect, opacity: f32) {
        let a = (opacity * self.alpha).clamp(0.0, 1.0);
        if a <= 0.0 || dest.is_empty() {
            return;
        }
        if let Some(c) = self.clip
            && !c.intersects(&dest)
        {
            return;
        }
        let (tx, ty, kx, ky, exact) = self.image_dest(pix, dest);
        self.flush_clear();
        if exact {
            // Unscaled: blend it directly, without tiny-skia's general path (which filters every pixel
            // even when not needed and was the most expensive part of changing pages).
            let bounds = self.bounds_phys();
            let pm = &mut self.pm;
            blit_clipped(pm, pix, tx as i32, ty as i32, a, bounds);
            return;
        }
        if !self.clip_to(dest) {
            return;
        }
        let paint = PixmapPaint { opacity: a, quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
        let t = Transform::from_row(kx, 0.0, 0.0, ky, tx, ty);
        let pm = &mut self.pm;
        pm.draw_pixmap(0, 0, pix.as_ref(), &paint, t, self.clip_mask.as_ref().filter(|_| self.masked));
    }

    /// Paints with `c` what `cover` says, `w` points wide, with its corner at that pixel.
    pub fn tint(&mut self, cover: &[u8], w: usize, at: (i32, i32), c: Rgba) {
        self.flush_clear();
        let bounds = self.bounds_phys();
        tint_all(&mut self.pm, (cover, w), at, c.fade(self.alpha), bounds);
    }

    fn rect_mask(&self, c: Rect) -> Option<Mask> {
        let mut m = Mask::new(self.pw, self.ph)?;
        let path =
            PathBuilder::from_rect(tiny_skia::Rect::from_xywh(c.x * self.s, c.y * self.s, c.w * self.s, c.h * self.s)?);
        m.fill_path(&path, FillRule::Winding, false, Transform::identity());
        Some(m)
    }

    /// Image clipped to a shape (e.g. the avatar in a circle).
    pub fn image_clipped(&mut self, pix: &Rc<Pixmap>, dest: Rect, clip: &Path, opacity: f32) {
        let (pw, ph) = (pix.width() as f32, pix.height() as f32);
        if !self.clip_to(path_rect(clip)) {
            return;
        }
        self.flush_clear();
        // In logical coordinates: `fill_path` applies the scale to the path and also to the fill.
        let t = Transform::from_row(dest.w / pw, 0.0, 0.0, dest.h / ph, dest.x, dest.y);
        let shader =
            Pattern::new(pix.as_ref().as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, opacity * self.alpha, t);
        let p = Paint { shader, anti_alias: true, ..Paint::default() };
        let tt = self.t();
        let pm = &mut self.pm;
        pm.fill_path(clip, &p, FillRule::Winding, tt, self.clip_mask.as_ref().filter(|_| self.masked));
    }

    /// The interface's own glyph, centered in `dest`.
    pub fn glyph(&mut self, name: &str, dest: Rect, c: Rgba) {
        if c.a <= 0.0 {
            return;
        }
        let px = (dest.w.min(dest.h) * self.s).round().max(4.0) as u32;
        // Transparency goes as the image's opacity: that way a fade doesn't draw the SVG again on
        // every frame (the cache is by opaque color).
        if let Some(pix) = self.res.glyphs.get(name, px, c.with_alpha(1.0)) {
            let size = px as f32 / self.s;
            let d = Rect::centered(dest.cx(), dest.cy(), size, size);
            // Align to a physical pixel so the strokes look sharp.
            let d = Rect::new((d.x * self.s).round() / self.s, (d.y * self.s).round() / self.s, d.w, d.h);
            self.image(&pix, d, c.a);
        }
    }

    pub fn measure(&self, text: &str, size: f32, w: Weight) -> f32 {
        self.res.fonts.measure(text, size * self.s, w) / self.s
    }

    pub fn ellipsize(&self, text: &str, size: f32, w: Weight, max_w: f32) -> String {
        self.res.fonts.ellipsize(text, size * self.s, w, max_w * self.s)
    }

    pub fn wrap(&self, text: &str, size: f32, w: Weight, max_w: f32, lines: usize) -> Vec<String> {
        let out = self.res.fonts.wrap(text, size * self.s, w, max_w * self.s, lines);
        if out.iter().any(|l| l.ends_with('…') && !text.contains(l.as_str())) {
            note_truncated(text);
        }
        out
    }

    /// Approximate line height.
    pub fn line_h(&self, size: f32) -> f32 {
        size * 1.3
    }

    /// Text with its top edge at `y`. Returns the logical width.
    pub fn text(&mut self, text: &str, x: f32, y: f32, size: f32, w: Weight, c: Rgba) -> f32 {
        let sp = size * self.s;
        let (asc, desc) = self.res.fonts.metrics(sp, w);
        // Center the asc-desc box within a line height of 1.3 × size.
        let box_h = asc - desc;
        let baseline = y * self.s + (self.line_h(size) * self.s - box_h) * 0.5 + asc;
        let col = c.fade(self.alpha);
        #[cfg(test)]
        drawn::note(self, text, Rect::new(x, y, self.measure(text, size, w), self.line_h(size)));
        let x = x * self.s;
        self.flush_clear();
        let clip = self.clip_phys();
        let pm = &mut self.pm;
        self.res.fonts.draw(pm, text, x, baseline, sp, w, col, clip) / self.s
    }

    /// Text centered vertically in `r`, aligned and trimmed with "…".
    pub fn text_in(&mut self, text: &str, r: Rect, size: f32, w: Weight, c: Rgba, align: HAlign) -> f32 {
        let t = self.ellipsize(text, size, w, r.w);
        if t != text {
            note_truncated(text);
        }
        let tw = self.measure(&t, size, w);
        let x = match align {
            HAlign::Left => r.x,
            HAlign::Center => r.cx() - tw * 0.5,
            HAlign::Right => r.right() - tw,
        };
        let y = r.cy() - self.line_h(size) * 0.5;
        self.text(&t, x, y, size, w, c);
        tw
    }
}

thread_local! {
    /// Texts shortened with “…” (only if requested with `watch_truncated`, to review the interface
    /// without looking at screenshots).
    static TRUNCATED: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

/// All the texts drawn and where they end up, for the tests.
#[cfg(test)]
pub mod drawn {
    use super::{Painter, Rect};
    use std::cell::RefCell;

    /// A text, where it is and on which layer: what has a shadow (a menu over the pane) covers what
    /// is below, so they don't overlap.
    pub type Text = (String, Rect, usize);

    thread_local! {
        static DRAWN: RefCell<Option<(Vec<Text>, usize)>> = const { RefCell::new(None) };
    }

    pub fn watch() {
        DRAWN.set(Some(Default::default()));
    }

    pub fn take() -> Vec<Text> {
        DRAWN.take().unwrap_or_default().0
    }

    pub fn raise() {
        DRAWN.with_borrow_mut(|v| v.iter_mut().for_each(|(_, layer)| *layer += 1));
    }

    /// Only what is visible: neither what is transparent nor what falls outside the clip.
    pub fn note(p: &Painter, text: &str, r: Rect) {
        let r = p.clip.map_or(r, |c| {
            let (x0, y0) = (r.x.max(c.x), r.y.max(c.y));
            Rect::new(x0, y0, r.right().min(c.right()) - x0, r.bottom().min(c.bottom()) - y0)
        });
        if r.w > 0.5 && r.h > 0.5 && p.alpha > 0.0 {
            DRAWN.with_borrow_mut(|v| v.iter_mut().for_each(|(v, layer)| v.push((text.to_string(), r, *layer))));
        }
    }
}

/// Records a text that didn't fit where it goes (if someone is watching).
pub fn note_truncated(text: &str) {
    TRUNCATED.with(|v| {
        if let Some(v) = v.borrow_mut().as_mut() {
            v.push(text.to_string());
        }
    });
}

/// Starts recording the texts that don't fit in their place.
pub fn watch_truncated() {
    TRUNCATED.with(|v| *v.borrow_mut() = Some(Vec::new()));
}

/// Runs `f` without recording the texts it cuts.
pub fn without_truncated<T>(f: impl FnOnce() -> T) -> T {
    let kept = TRUNCATED.with(|v| v.borrow_mut().take());
    let out = f();
    TRUNCATED.with(|v| *v.borrow_mut() = kept);
    out
}

/// The texts shortened since the last call.
pub fn take_truncated() -> Vec<String> {
    TRUNCATED.with(|v| v.borrow_mut().as_mut().map(std::mem::take).unwrap_or_default())
}

/// `fill_rect` clipped to the buffer first: without antialiasing, tiny-skia paints an extra
/// column on the right when the rectangle starts to the left of the buffer (it showed as a dark
/// line in shadows that go past the edge).
/// Blends `src` (premultiplied RGBA) over `dst` with its corner at (`x`, `y`) and the given
/// opacity. What falls outside `dst` is clipped.
pub fn blit_over(dst: &mut PixmapMut, src: &Pixmap, x: i32, y: i32, opacity: f32) {
    let all = (0, 0, dst.width() as i32, dst.height() as i32);
    blit_clipped(dst, src, x, y, opacity, all);
}

/// `blit_over` without leaving `bounds` (left, top, right, bottom; inside `dst`).
fn blit_clipped(dst: &mut PixmapMut, src: &Pixmap, x: i32, y: i32, opacity: f32, bounds: (i32, i32, i32, i32)) {
    let k = (opacity.clamp(0.0, 1.0) * 255.0).round() as u32;
    let dw = dst.width() as i32;
    let (sw, sh) = (src.width() as i32, src.height() as i32);
    let (x0, y0) = (x.max(bounds.0), y.max(bounds.1));
    let (x1, y1) = ((x + sw).min(bounds.2), (y + sh).min(bounds.3));
    if k == 0 || x0 >= x1 || y0 >= y1 {
        return;
    }
    let n = (x1 - x0) as usize * 4;
    let sdata = src.data();
    let ddata = dst.data_mut();
    for row in y0..y1 {
        let so = (((row - y) * sw + (x0 - x)) * 4) as usize;
        let d0 = ((row * dw + x0) * 4) as usize;
        let (Some(s), Some(d)) = (sdata.get(so..so + n), ddata.get_mut(d0..d0 + n)) else { return };
        blend_row(d, s, k);
    }
}

/// `v / 255`, rounded. It just fits in 16 bits (255 × 255 + 128 + 254).
#[inline(always)]
fn over255(v: u16) -> u16 {
    let v = v + 128;
    (v + (v >> 8)) >> 8
}

/// Four pixels: what there is, what goes on top and how much it covers, each channel with its own.
/// All of them with the same operations, so the compiler uses the vector instructions.
type Four = [u8; 16];

/// One row of `blit_over`: source over with opacity `k` (0..=255).
pub fn blend_row(d: &mut [u8], s: &[u8], k: u32) {
    let k = k as u16;
    let mix = |d: &mut Four, s: &Four| {
        let mut v = [0u16; 16];
        for (v, s) in v.iter_mut().zip(s) {
            *v = over255(u16::from(*s) * k);
        }
        let inv: [u16; 16] = std::array::from_fn(|i| 255 - v[i | 3]);
        for ((d, v), inv) in d.iter_mut().zip(v).zip(inv) {
            *d = (v + over255(u16::from(*d) * inv)).min(255) as u8;
        }
    };
    let (dp, dr) = d.as_chunks_mut::<16>();
    let (sp, sr) = s.as_chunks::<16>();
    for (d, s) in dp.iter_mut().zip(sp) {
        // Almost everything is empty or covers it all.
        match u128::from_le_bytes(*s) & ALPHAS {
            0 => {}
            ALPHAS if k == 255 => *d = *s,
            _ => mix(d, s),
        }
    }
    if !dr.is_empty() {
        let (mut a, mut b) = ([0; 16], [0; 16]);
        a[..dr.len()].copy_from_slice(dr);
        b[..sr.len()].copy_from_slice(sr);
        mix(&mut a, &b);
        dr.copy_from_slice(&a[..dr.len()]);
    }
}

const ALPHAS: u128 = 0xff00_0000_ff00_0000_ff00_0000_ff00_0000;

/// Paints with `color` what `cover` says, `w` points wide, without leaving `bounds`.
pub fn tint_all(
    pm: &mut PixmapMut,
    (cover, w): (&[u8], usize),
    (x, y): (i32, i32),
    color: Rgba,
    bounds: (i32, i32, i32, i32),
) {
    let pw = pm.width() as i32;
    let (x0, x1) = (x.max(bounds.0).max(0), (x + w as i32).min(bounds.2).min(pw));
    let alpha = (color.a.clamp(0.0, 1.0) * 255.0).round() as u8;
    if x0 >= x1 || alpha == 0 {
        return;
    }
    let c = color.with_alpha(1.0).premul8();
    let rows = pm.data_mut().as_chunks_mut::<4>().0.chunks_exact_mut(pw as usize);
    let top = y.max(bounds.1).max(0);
    let from = cover.chunks_exact(w).skip((top - y) as usize);
    for (row, cover) in rows.take(bounds.3.max(0) as usize).skip(top as usize).zip(from) {
        tint_row(&mut row[x0 as usize..x1 as usize], &cover[(x0 - x) as usize..], c, alpha);
    }
}

/// One row of a letter: the color `c`, as much as each pixel is covered.
pub fn tint_row(out: &mut [[u8; 4]], cover: &[u8], c: [u8; 4], alpha: u8) {
    let c: [u16; 16] = std::array::from_fn(|i| u16::from(c[i % 4]));
    let alpha = u16::from(alpha);
    let mix = |d: &mut Four, cover: [u8; 4]| {
        let a: [u16; 16] = std::array::from_fn(|i| over255(u16::from(cover[i / 4]) * alpha));
        for ((d, a), c) in d.iter_mut().zip(a).zip(c) {
            *d = over255(c * a + u16::from(*d) * (255 - a)) as u8;
        }
    };
    let n = out.len().min(cover.len());
    let (dp, dr) = out[..n].as_flattened_mut().as_chunks_mut::<16>();
    let (sp, sr) = cover[..n].as_chunks::<4>();
    for (d, s) in dp.iter_mut().zip(sp) {
        if *s != [0; 4] {
            mix(d, *s);
        }
    }
    if !dr.is_empty() {
        let (mut a, mut b) = ([0; 16], [0; 4]);
        a[..dr.len()].copy_from_slice(dr);
        b[..sr.len()].copy_from_slice(sr);
        if b != [0; 4] {
            mix(&mut a, b);
            dr.copy_from_slice(&a[..dr.len()]);
        }
    }
}

/// The space a path takes up.
fn path_rect(p: &Path) -> Rect {
    let b = p.bounds();
    Rect::new(b.left(), b.top(), b.width(), b.height())
}

/// Blends a premultiplied color over a whole row of pixels.
fn blend_span(row: &mut [u8], c: [u8; 4]) {
    if c[3] == 255 {
        row.as_chunks_mut::<4>().0.fill(c);
        return;
    }
    if c[3] == 0 {
        return;
    }
    let inv = u16::from(255 - c[3]);
    // It just fits in 16 bits (255 × 255 + 128 + 254). 4 pixels at a time, so the compiler uses the
    // vector instructions.
    let mix = |d: u8, c: u8| {
        let v = u16::from(d) * inv + 128;
        c.saturating_add(((v + (v >> 8)) >> 8) as u8)
    };
    let four: [u8; 16] = std::array::from_fn(|i| c[i % 4]);
    let (chunks, rest) = row.as_chunks_mut::<16>();
    for px in chunks {
        for (d, c) in px.iter_mut().zip(four) {
            *d = mix(*d, c);
        }
    }
    for (d, c) in rest.iter_mut().zip(four) {
        *d = mix(*d, c);
    }
}

/// Filled rounded rectangle (`stroke` = 0) or just its border inward, in physical pixels and
/// without leaving `bounds`. `color` gives the premultiplied color of each row (by the height
/// of its center). The antialiasing comes from the distance to the edge, as in the OpenGL
/// shader: it is only computed at the corners and edges, the rest is painted in one go.
fn raster_rrect(
    pm: &mut PixmapMut,
    q: Quad,
    rad: f32,
    stroke: f32,
    bounds: (i32, i32, i32, i32),
    color: impl Fn(f32) -> Premul,
) {
    let [x, y, w, h] = q;
    if !(w > 0.0 && h > 0.0) || !q.iter().all(|v| v.is_finite()) {
        return;
    }
    let (hw, hh) = (w * 0.5, h * 0.5);
    let (cx, cy) = (x + hw, y + hh);
    let rad = rad.max(0.0).min(hw).min(hh);
    let inner = (stroke > 0.0).then(|| (hw - stroke, hh - stroke, (rad - stroke).max(0.0)));
    let cover = |dx: f32, dy: f32, (hw, hh, r): (f32, f32, f32)| {
        if r < 0.25 {
            // Square corner: how much of each pixel is covered across times how much is covered down.
            return (hw + 0.5 - dx).clamp(0.0, 1.0) * (hh + 0.5 - dy).clamp(0.0, 1.0);
        }
        let (ex, ey) = (dx - (hw - r), dy - (hh - r));
        let out = (ex.max(0.0).powi(2) + ey.max(0.0).powi(2)).sqrt();
        (0.5 - (out + ex.max(ey).min(0.0) - r)).clamp(0.0, 1.0)
    };
    let cov = |px: f32, py: f32| {
        let (dx, dy) = ((px - cx).abs(), (py - cy).abs());
        let o = cover(dx, dy, (hw, hh, rad));
        match inner {
            Some(i) if i.0 > 0.0 && i.1 > 0.0 => (o - cover(dx, dy, i)).max(0.0),
            _ => o,
        }
    };
    let (x0, x1) = ((x.floor() as i32).max(bounds.0), ((x + w).ceil() as i32).min(bounds.2));
    let (y0, y1) = ((y.floor() as i32).max(bounds.1), ((y + h).ceil() as i32).min(bounds.3));
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    // From `zone` px of the side inward, the whole row has the same coverage. At the height of the
    // corners the strip is as wide as the radius; elsewhere the border is enough.
    let middle = |zone: f32| {
        let a = ((x + zone).ceil() as i32).clamp(x0, x1);
        let b = ((x + w - zone).floor() as i32).clamp(x0, x1);
        if a < b { (a, b) } else { (x1, x1) }
    };
    let (by_corners, by_sides) = (middle(rad.max(stroke) + 2.0), middle(stroke + 2.0));
    let stride = pm.width() as usize * 4;
    let data = pm.data_mut();
    let to8 = |c: Premul, k: f32| c.map(|v| (v * k * 255.0).round().clamp(0.0, 255.0) as u8);
    for py in y0..y1 {
        let yc = py as f32 + 0.5;
        let c = color(yc);
        let (ma, mb) = if (yc - cy).abs() > hh - rad.max(stroke) - 2.0 { by_corners } else { by_sides };
        let base = py as usize * stride;
        let Some(row) = data.get_mut(base + x0 as usize * 4..base + x1 as usize * 4) else { return };
        let at = |px: i32| (px - x0) as usize * 4;
        let edge = |row: &mut [u8], a: i32, b: i32| {
            for px in a..b {
                let k = cov(px as f32 + 0.5, yc);
                if k > 0.0 {
                    blend_span(&mut row[at(px)..at(px) + 4], to8(c, k));
                }
            }
        };
        edge(row, x0, ma);
        edge(row, mb, x1);
        if ma < mb {
            let k = cov(cx, yc);
            if k > 0.0 {
                blend_span(&mut row[at(ma)..at(mb)], to8(c, k));
            }
        }
    }
}

/// `v / 255` rounded, without dividing (for `v` up to 255 × 255).
fn div255(v: u32) -> u32 {
    let v = v + 128;
    (v + (v >> 8)) >> 8
}

fn fill_rect_in(pm: &mut PixmapMut, r: tiny_skia::Rect, paint: &Paint, mask: Option<&Mask>) {
    let (w, h) = (pm.width() as f32, pm.height() as f32);
    let (l, t) = (r.left().max(0.0), r.top().max(0.0));
    let (rt, b) = (r.right().min(w), r.bottom().min(h));
    if let Some(r) = tiny_skia::Rect::from_ltrb(l, t, rt, b) {
        pm.fill_rect(r, paint, Transform::identity(), mask);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn res() -> Res {
        Res::new(Fonts::empty())
    }

    /// Premultiplied image with alphas from 0 to 255 and varied colors.
    fn sample(w: u32, h: u32, seed: u32) -> Pixmap {
        let mut pm = Pixmap::new(w, h).expect("pixmap");
        for (i, px) in pm.data_mut().chunks_exact_mut(4).enumerate() {
            let v = (i as u32).wrapping_mul(2_654_435_761).wrapping_add(seed);
            let a = (v >> 24) as u8;
            let c = |k: u32| ((v >> k) & 0xff) as u16 * u16::from(a) / 255;
            px.copy_from_slice(&[c(0) as u8, c(8) as u8, c(16) as u8, a]);
        }
        pm
    }

    /// Four pixels at a time gives the same as one by one, also in what is left over at the end.
    #[test]
    fn letters_by_fours() {
        let c = [200, 90, 13, 255];
        for (n, alpha) in [(1, 255), (3, 128), (4, 255), (7, 77), (64, 255), (61, 200)] {
            let mut a = sample(n, 1, 31 * n);
            let cover: Vec<u8> = (0..n).map(|i| [0, 255, 17, 0, 0, 0, 0, 0, 130][i as usize % 9]).collect();
            let mut b = a.clone();
            for (px, m) in b.data_mut().as_chunks_mut::<4>().0.iter_mut().zip(&cover) {
                let k = div255(u32::from(*m) * u32::from(alpha));
                *px = std::array::from_fn(|i| div255(c[i] * k + u32::from(px[i]) * (255 - k)) as u8);
            }
            tint_row(a.data_mut().as_chunks_mut::<4>().0, &cover, c.map(|v| v as u8), alpha);
            assert_eq!(a.data(), b.data(), "{n} pixels at {alpha}");
        }
    }

    #[test]
    fn fast_copy_equals_tiny_skia() {
        let src = sample(37, 23, 7);
        for (x, y, op) in [(5, 3, 1.0), (-9, -4, 1.0), (40, 30, 0.5), (12, 8, 0.33), (-20, 15, 0.8)] {
            let mut a = sample(64, 48, 99);
            let mut b = a.clone();
            blit_over(&mut a.as_mut(), &src, x, y, op);
            let paint = PixmapPaint { opacity: op, quality: FilterQuality::Nearest, ..PixmapPaint::default() };
            // The way the app used to draw it: at (0, 0) with a translation.
            let t = Transform::from_translate(x as f32, y as f32);
            b.draw_pixmap(0, 0, src.as_ref(), &paint, t, None);
            let worst = a.data().iter().zip(b.data()).map(|(p, q)| p.abs_diff(*q)).max().unwrap_or(0);
            assert!(worst <= 2, "at ({x}, {y}) with opacity {op}: difference {worst}");
        }
    }

    /// A small shadow is built once and copied: same as drawing it in place.
    #[test]
    fn cached_shadow_equals_the_drawn_one() {
        let mut r = res();
        let mut cached = Pixmap::new(200, 160).unwrap();
        Painter::new(cached.as_mut(), 1.0, &mut r).shadow(
            Rect::new(40.0, 30.0, 90.0, 80.0),
            18.0,
            6.0,
            Rgba::BLACK.with_alpha(0.5),
            3.0,
        );
        let tile = r.shadow_tile(18, 6).unwrap();
        let mut direct = Pixmap::new(200, 160).unwrap();
        // The same physical rectangle that `shadow` builds: the original plus 2 × blur.
        let rect = (40.0 - 12.0, 33.0 - 12.0, 130.0 + 12.0, 113.0 + 12.0);
        shadow_nine(&mut direct.as_mut(), &tile, 0.5, rect, 18.0 + 12.0, None);
        let (d, at) = max_diff(&cached, &direct);
        assert!(d <= 2, "difference {d} at {at:?}");
        assert!(!r.shadow_imgs.is_empty(), "it was not saved");
    }

    /// The handmade rectangle against tiny-skia's: with half pixels, large and small radii,
    /// borders, transparency and going past the sides.
    #[test]
    fn hand_made_rectangles_equal_tiny_skia() {
        let col = Rgba::new(0.9, 0.4, 0.2, 1.0);
        for (i, (r, rad, stroke)) in [
            (Rect::new(10.0, 8.0, 60.0, 40.0), 12.0, 0.0),
            (Rect::new(10.5, 8.25, 60.3, 40.6), 0.0, 0.0),
            (Rect::new(10.3, 8.7, 61.0, 41.0), 20.5, 0.0),
            (Rect::new(-20.0, -15.0, 70.0, 60.0), 14.0, 0.0),
            (Rect::new(50.0, 40.0, 90.0, 70.0), 30.0, 0.0),
            (Rect::new(12.0, 9.0, 70.0, 50.0), 10.0, 2.0),
            (Rect::new(12.0, 9.0, 70.0, 50.0), 0.0, 1.0),
            (Rect::new(30.0, 20.0, 24.0, 24.0), 12.0, 0.0),
        ]
        .into_iter()
        .enumerate()
        {
            for a in [1.0, 0.35] {
                let c = col.with_alpha(a);
                let mut mine = sample(100, 80, 5);
                let mut skia = mine.clone();
                let mut rs = res();
                {
                    let mut p = Painter::new(mine.as_mut(), 1.0, &mut rs);
                    if stroke > 0.0 { p.stroke_rrect(r, rad, stroke, c) } else { p.fill_rrect(r, rad, c) }
                }
                let mut paint = Paint::default();
                paint.set_color(c.to_skia());
                paint.anti_alias = true;
                if stroke > 0.0 {
                    let path = rrect_path(r.inset(stroke * 0.5), (rad - stroke * 0.5).max(0.0)).unwrap();
                    let st = Stroke { width: stroke, ..Stroke::default() };
                    skia.stroke_path(&path, &paint, &st, Transform::identity(), None);
                } else {
                    let path = rrect_path(r, rad).unwrap();
                    skia.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
                }
                let diffs: Vec<u8> = mine.data().iter().zip(skia.data()).map(|(a, b)| a.abs_diff(*b)).collect();
                let worst = diffs.iter().max().copied().unwrap_or(0);
                let big = diffs.iter().filter(|d| **d > 12).count();
                // Only the antialiasing of the corners may vary a little.
                assert!(worst <= 64 && big <= 160, "case {i}, opacity {a}: worst {worst}, {big} different");
            }
        }
    }

    /// Clipped or whole, the image lands in the same place at any scale (at 1.5 the clipped one
    /// came out enlarged: cut thumbnails and striped cover art).
    #[test]
    fn clipped_image_equals_the_whole_when_scaled() {
        // Smooth, so the filtering doesn't matter: red across, green down.
        let mut img = Pixmap::new(64, 64).unwrap();
        for (i, px) in img.pixels_mut().iter_mut().enumerate() {
            let (x, y) = ((i % 64) as u8, (i / 64) as u8);
            *px = tiny_skia::PremultipliedColorU8::from_rgba(x * 4, y * 4, 90, 255).unwrap();
        }
        let img = Rc::new(img);
        let dest = Rect::new(12.0, 8.0, 40.0, 40.0);
        for s in [1.0, 1.25, 1.5, 2.0] {
            let side = (64.0 * s) as u32;
            let (mut whole, mut cut) = (Pixmap::new(side, side).unwrap(), Pixmap::new(side, side).unwrap());
            let mut rs = res();
            Painter::new(whole.as_mut(), s, &mut rs).image(&img, dest, 1.0);
            let path = rrect_path(dest, 0.0).unwrap();
            Painter::new(cut.as_mut(), s, &mut rs).image_clipped(&img, dest, &path, 1.0);
            let worst = whole.data().iter().zip(cut.data()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(worst <= 8, "scale {s}: they differ by {worst}");
        }
    }

    /// The clip cuts rectangles, shapes and images alike, and what is outside is not touched.
    #[test]
    fn the_clip_cuts_everything() {
        let clip = Rect::new(20.0, 16.0, 40.0, 30.0);
        let img = Rc::new(sample(50, 50, 3));
        let mut rs = res();
        let mut pm = Pixmap::new(90, 70).unwrap();
        {
            let mut p = Painter::new(pm.as_mut(), 1.0, &mut rs);
            p.set_clip(Some(clip));
            p.fill_rrect(Rect::new(0.0, 0.0, 90.0, 30.0), 8.0, Rgba::WHITE);
            p.fill_rrect_vgrad(Rect::new(5.0, 20.0, 80.0, 45.0), 9.0, Rgba::WHITE, Rgba::BLACK);
            p.shadow(Rect::new(10.0, 10.0, 60.0, 40.0), 8.0, 6.0, Rgba::BLACK, 2.0);
            p.image(&img, Rect::new(30.0, 10.0, 50.0, 50.0), 1.0);
            p.image(&img, Rect::new(5.0, 10.0, 70.0, 70.0), 0.7);
            p.line(0.0, 0.0, 90.0, 70.0, 3.0, Rgba::WHITE);
            p.glow(20.0, 16.0, 25.0, Rgba::WHITE);
            p.fill_circle(60.0, 46.0, 12.0, Rgba::WHITE);
        }
        let mut inside = 0;
        for y in 0..70u32 {
            for x in 0..90u32 {
                let a = pm.pixel(x, y).map_or(0, |p| p.alpha());
                if (20..60).contains(&x) && (16..46).contains(&y) {
                    inside += u32::from(a > 0);
                } else {
                    assert_eq!(a, 0, "painted outside, at ({x}, {y})");
                }
            }
        }
        assert_eq!(inside, 40 * 30, "something was left unpainted inside");
    }

    #[test]
    fn red_and_blue_swapped() {
        let mut v = [1, 2, 3, 4, 10, 20, 30, 40];
        swap_red_blue(&mut v);
        assert_eq!(v, [3, 2, 1, 4, 30, 20, 10, 40]);
    }

    #[test]
    fn shadow_and_rrect_stay_in_the_buffer() {
        let mut r = res();
        let mut pm = Pixmap::new(200, 100).unwrap();
        {
            let mut p = Painter::new(pm.as_mut(), 1.5, &mut r);
            p.shadow(Rect::new(10.0, 10.0, 100.0, 40.0), 12.0, 10.0, Rgba::BLACK.with_alpha(0.5), 3.0);
            p.fill_rrect(Rect::new(10.0, 10.0, 100.0, 40.0), 12.0, Rgba::WHITE);
            // Edge cases: zero sizes and huge radii.
            p.shadow(Rect::new(0.0, 0.0, 0.0, 0.0), 5.0, 5.0, Rgba::BLACK, 0.0);
            p.fill_rrect(Rect::new(0.0, 0.0, 3.0, 3.0), 999.0, Rgba::WHITE);
        }
        // Center painted white; far corner unpainted.
        assert_eq!(pm.pixel(90, 45).map(|p| p.red()), Some(255));
        assert_eq!(pm.pixel(199, 99).map(|p| p.alpha()), Some(0));
        // The shadow is visible below the rectangle.
        assert!(pm.pixel(90, 80).map(|p| p.alpha()).unwrap_or(0) > 0);
    }

    #[test]
    fn the_clip_applies_to_everything_on_the_cpu() {
        let mut r = res();
        let mut pm = Pixmap::new(120, 120).unwrap();
        let clip = Rect::new(20.0, 20.0, 60.0, 60.0);
        {
            let mut p = Painter::new(pm.as_mut(), 1.0, &mut r);
            p.set_clip(Some(clip));
            // Everything that follows goes past the clip on some side.
            p.fill_rect(Rect::new(0.0, 0.0, 120.0, 30.0), Rgba::WHITE);
            p.fill_rrect(Rect::new(0.0, 70.0, 120.0, 40.0), 8.0, Rgba::WHITE);
            p.fill_circle(85.0, 50.0, 12.0, Rgba::WHITE);
            p.line(0.0, 50.0, 120.0, 50.0, 3.0, Rgba::WHITE);
            p.shadow(Rect::new(70.0, 30.0, 40.0, 40.0), 6.0, 10.0, Rgba::BLACK, 2.0);
            p.glow(15.0, 15.0, 20.0, Rgba::WHITE);
        }
        for y in 0..120u32 {
            for x in 0..120u32 {
                let inside = clip.contains(x as f32 + 0.5, y as f32 + 0.5);
                let a = pm.pixel(x, y).map_or(0, |p| p.alpha());
                assert!(inside || a == 0, "painted outside the clip at ({x}, {y}): alpha {a}");
            }
        }
        // And inside it did paint.
        assert!(pm.pixel(50, 25).map_or(0, |p| p.alpha()) > 0);
    }

    fn max_diff(a: &Pixmap, b: &Pixmap) -> (u8, Option<(u32, u32)>) {
        let mut worst = (0u8, None);
        for (i, (pa, pb)) in a.data().chunks_exact(4).zip(b.data().chunks_exact(4)).enumerate() {
            let m = pa.iter().zip(pb).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
            if m > worst.0 {
                worst = (m, Some((i as u32 % a.width(), i as u32 / a.width())));
            }
        }
        worst
    }

    #[test]
    fn fast_shadow_equals_the_nine_part_one() {
        let mut r = res();
        let tile = r.shadow_tile(18, 30).unwrap();
        let edge = (18 + 2 * 30) as f32;
        let rect = (10.0, 12.0, 470.0, 352.0);
        let all = (0, 0, 480, 360);
        let mut fast = Pixmap::new(480, 360).unwrap();
        let mut nine = Pixmap::new(480, 360).unwrap();
        shadow_fast(&mut fast.as_mut(), &tile, 0.55, rect, edge, all, true);
        shadow_nine(&mut nine.as_mut(), &tile, 0.55, rect, edge, None);
        let (d, at) = max_diff(&fast, &nine);
        assert!(d <= 2, "difference {d} at {at:?}");
    }

    /// A shadow that goes past the left of the buffer (like that of the menus) doesn't leave a dark
    /// column where the center starts.
    #[test]
    fn shadow_cut_by_the_edge_has_no_seam() {
        let mut r = res();
        for blur in [20.0, 6.0] {
            let mut pm = Pixmap::new(300, 260).unwrap();
            {
                let mut p = Painter::new(pm.as_mut(), 1.5, &mut r);
                p.shadow(Rect::new(26.0, 26.0, 150.0, 120.0), 12.0, blur, Rgba::BLACK.with_alpha(0.3), 6.0);
            }
            let a = |x: u32, y: u32| i32::from(pm.pixel(x, y).unwrap().alpha());
            for y in (0..260).step_by(7) {
                for x in 1..299 {
                    // No pixel darker than its two neighbors by more than the rounding.
                    let bump = a(x, y) - a(x - 1, y).max(a(x + 1, y));
                    assert!(bump <= 1, "seam of {bump} at ({x}, {y}) with blur {blur}");
                }
            }
        }
    }

    #[test]
    fn deferred_clear_and_a_fill_that_covers_all() {
        let mut r = res();
        let mut a = Pixmap::new(64, 48).unwrap();
        let mut b = Pixmap::new(64, 48).unwrap();
        // Dirty buffers, like those recycled between frames.
        a.fill(tiny_skia::Color::WHITE);
        b.fill(tiny_skia::Color::WHITE);
        let c = Rgba::BLACK.with_alpha(0.4);
        {
            let mut p = Painter::new(a.as_mut(), 1.5, &mut r);
            p.clear();
            p.fill_rect(Rect::new(0.0, 0.0, 64.0, 48.0), c);
        }
        b.fill(tiny_skia::Color::TRANSPARENT);
        {
            let mut p = Painter::new(b.as_mut(), 1.5, &mut r);
            p.fill_rect(Rect::new(0.0, 0.0, 64.0, 48.0), c);
        }
        let (d, at) = max_diff(&a, &b);
        assert!(d <= 1, "difference {d} at {at:?}");
        // Without drawing anything after clearing, the buffer still ends up transparent.
        a.fill(tiny_skia::Color::WHITE);
        Painter::new(a.as_mut(), 1.0, &mut r).clear();
        assert_eq!(a.pixel(10, 10).map(|p| p.alpha()), Some(0));
    }

    #[test]
    fn gradient_past_the_bottom_with_a_clip() {
        // Like the theme previews at the end of the settings list.
        let mut r = res();
        let mut pm = Pixmap::new(500, 125).unwrap();
        for (k, card) in [Rect::new(20.0, 60.0, 150.0, 120.0), Rect::new(200.0, 70.0, 150.0, 190.0)].iter().enumerate()
        {
            let mut p = Painter::new(pm.as_mut(), 1.25, &mut r);
            if k == 0 {
                p.clear();
            }
            p.set_clip(Some(Rect::new(10.0, 10.0, 380.0, 80.0)));
            let stops = [(0.0, Rgba::rgb8(0, 0, 255)), (0.55, Rgba::rgb8(128, 0, 200)), (1.0, Rgba::rgb8(255, 0, 0))];
            let g = p.vgrad(card.y, card.bottom(), &stops).unwrap();
            p.fill_path_grad(&rrect_path(*card, 8.0).unwrap(), &g);
        }
        let px = |x, y| pm.pixel(x, y).map(|c| (c.blue(), c.green(), c.red(), c.alpha())).unwrap();
        assert_eq!(px(230, 110), (0, 0, 0, 0), "painted outside the shape");
        for x in [60, 300] {
            let (rr, _, bb, aa) = px(x, 110);
            assert!(aa == 255 && bb > rr, "the top of the gradient has to be blue at x {x}: {:?}", px(x, 110));
        }
    }

    #[test]
    fn blur_keeps_the_size() {
        let mut a = vec![0u8; 100];
        a[55] = 255;
        box_blur(&mut a, 10, 10, 4);
        assert!(a[55] < 255 && a[55] > 0);
        assert_eq!(a.len(), 100);
    }
}

/// Saves an image to look at it.
#[cfg(test)]
pub fn save_png(pm: &Pixmap, path: &str) {
    let mut out = pm.clone();
    swap_red_blue(out.data_mut());
    out.save_png(path).unwrap();
}

/// What the drawing tests share.
#[cfg(test)]
pub fn test_res() -> Res {
    Res::new(Fonts::load())
}
