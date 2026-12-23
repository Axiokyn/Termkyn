//! The animations of a download or an update. Each one is a drawing of what is seen at a given
//! instant: everything comes from the progress (0 to 1) and the time, with nothing kept between
//! one frame and the next.

use crate::anim::{ease_in_cubic, ease_out_back, ease_out_cubic};
use crate::color::Rgba;
use crate::config::Effect;
use crate::geom::{Rect, clamp01, lerp};
use crate::gfx::{HAlign, Painter, Res, rrect_path};
use crate::i18n;
use crate::text::Weight;
use crate::theme::hex;
use std::f32::consts::{PI, TAU};
use tiny_skia::{FillRule, Mask, Path, PathBuilder, Pixmap, Transform};

/// An instant of the animation.
#[derive(Clone, Copy, Debug)]
pub struct Scene {
    /// How far along it is, from 0 to 1. `None`: unknown.
    pub part: Option<f32>,
    /// Where the moving part is drawn.
    pub k: f32,
    /// Seconds since it started.
    pub t: f32,
    pub accent: Rgba,
    pub fg: Rgba,
    pub dark: bool,
}

impl Scene {
    /// Without knowing how much is left, it goes back and forth around the middle.
    pub fn sway(t: f32) -> f32 {
        0.5 + 0.27 * (t * 0.7).sin()
    }
}

/// Something random between 0 and 1, always the same for the same number.
fn noise(i: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
    x ^= x >> 15;
    x = x.wrapping_mul(0x85eb_ca6b);
    x ^= x >> 13;
    x = x.wrapping_mul(0xc2b2_ae35);
    x ^= x >> 16;
    (x >> 8) as f32 / 16_777_216.0
}

/// The one for this time, if “A different one each time” was chosen.
pub fn pick(e: Effect, seed: u32) -> Effect {
    if e != Effect::Surprise {
        return e;
    }
    let all: Vec<Effect> = Effect::ALL.iter().copied().filter(|e| *e != Effect::Surprise).collect();
    all[(noise(seed) * all.len() as f32) as usize % all.len()]
}

/// Draws it in `r`, with rounded ends.
pub fn draw(p: &mut Painter, e: Effect, r: Rect, rad: f32, s: &Scene, scale: f32) {
    let size = ((r.w * scale).round() as u32, (r.h * scale).round() as u32);
    let what = Strip { effect: e, flash: None, check: None };
    if let Some(pm) = strip(p.res, &what, s, size, rad, scale) {
        p.image(&pm, r, 1.0);
    }
}

/// An animation and what it ends with.
pub struct Strip {
    pub effect: Effect,
    /// Seconds since it completed: a flash sweeps across it.
    pub flash: Option<f32>,
    /// Since when it has a check mark in the middle, and in what color.
    pub check: Option<(f32, Rgba)>,
}

/// The drawing alone, of `size` pixels.
pub fn strip(res: &mut Res, what: &Strip, s: &Scene, size: (u32, u32), rad: f32, scale: f32) -> Option<Pixmap> {
    let (w, h) = size;
    let mut pm = Pixmap::new(w, h)?;
    // In its own drawing: nothing spills out, and there is no need to clip over the whole window.
    let (lw, lh) = (w as f32 / scale, h as f32 / scale);
    paint(&mut pm, res, what.effect, s, scale, (lw, lh));
    let mut p = Painter::new(pm.as_mut(), scale, res);
    if let Some(t) = what.flash.filter(|t| *t < 0.7) {
        let x = lerp(-lh * 2.0, lw + lh, ease_out_cubic(t / 0.7));
        for (dx, a) in [(0.0, 0.18), (lh * 0.35, 0.3), (lh * 0.7, 0.18)] {
            let x = x + dx;
            fill(
                &mut p,
                &[(x + lh * 0.6, 0.0), (x + lh * 1.2, 0.0), (x + lh * 0.6, lh), (x, lh)],
                Rgba::WHITE.with_alpha(a),
            );
        }
    }
    if let Some((t, c)) = what.check {
        check(&mut p, (lw * 0.5, lh * 0.5), lh * 0.42, t, c);
    }
    drop(p);
    let round = rrect_path(Rect::new(0.0, 0.0, w as f32, h as f32), rad * scale);
    if let (Some(path), Some(mut mask)) = (round, Mask::new(w, h)) {
        mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
        pm.apply_mask(&mask);
    }
    Some(pm)
}

fn paint(pm: &mut Pixmap, res: &mut Res, e: Effect, s: &Scene, scale: f32, (w, h): (f32, f32)) {
    let mut p = Painter::new(pm.as_mut(), scale, res);
    let b = Brush { w, h, k: clamp01(s.k), t: s.t, s };
    p.fill_all(s.fg.with_alpha(if s.dark { 0.07 } else { 0.055 }));
    match e {
        Effect::Water => b.water(&mut p),
        Effect::Rocket => b.rocket(&mut p),
        Effect::Train => b.train(&mut p),
        Effect::Blocks => b.blocks(&mut p),
        Effect::Muncher => b.muncher(&mut p),
        Effect::Cat => b.cat(&mut p),
        Effect::Plant => b.plant(&mut p),
        Effect::Boxes => b.boxes(&mut p),
        Effect::Snake => b.snake(&mut p),
        Effect::Comet => b.comet(&mut p),
        Effect::Equalizer => b.equalizer(&mut p),
        Effect::Rain => b.rain(&mut p),
        Effect::Ring => b.ring(&mut p),
        Effect::Plain | Effect::Surprise => b.plain(&mut p),
    }
}

struct Brush<'a> {
    w: f32,
    h: f32,
    k: f32,
    t: f32,
    s: &'a Scene,
}

fn poly(points: &[(f32, f32)]) -> Option<Path> {
    let mut b = PathBuilder::new();
    let (first, rest) = points.split_first()?;
    b.move_to(first.0, first.1);
    rest.iter().for_each(|(x, y)| b.line_to(*x, *y));
    b.close();
    b.finish()
}

fn fill(p: &mut Painter, points: &[(f32, f32)], c: Rgba) {
    if let Some(path) = poly(points) {
        p.fill_path(&path, c);
    }
}

const RAINBOW: [u32; 6] = [0xff5f6d, 0xffa24c, 0xffd84d, 0x5fd38a, 0x4aa8ff, 0xa479ff];
const FLAME: u32 = 0xff8a3d;

impl Brush<'_> {
    /// Where the moving part goes, leaving room at the ends.
    fn at(&self, left: f32, right: f32) -> f32 {
        lerp(left, self.w - right, self.k)
    }

    fn dim(&self, a: f32) -> Rgba {
        self.s.fg.with_alpha(a)
    }

    fn stars(&self, p: &mut Painter, n: u32, speed: f32) {
        for i in 0..n {
            let far = 0.3 + 0.7 * noise(i * 3 + 1);
            let x = (noise(i * 3) * self.w - self.t * speed * far).rem_euclid(self.w);
            let y = 3.0 + noise(i * 3 + 2) * (self.h - 6.0);
            let blink = 0.55 + 0.45 * (self.t * (1.5 + far) + i as f32 * 1.7).sin();
            p.fill_circle(x, y, 0.5 + 0.7 * far, self.dim(0.42 * blink * far));
        }
    }

    fn water(&self, p: &mut Painter) {
        let (w, h, t, c) = (self.w, self.h, self.t, self.s.accent);
        let front = self.k * (w + 14.0) - 7.0;
        let edge = |y: f32, late: f32| {
            front + (y * 0.13 + t * 3.1 + late).sin() * 4.0 + (y * 0.27 - t * 2.3 + late).sin() * 2.0
        };
        for (late, push, color) in [(1.9, 6.0, c.with_alpha(0.32)), (0.0, 0.0, c)] {
            let mut pts = vec![(0.0, 0.0)];
            pts.extend((0..=14).map(|i| i as f32 / 14.0 * h).map(|y| (edge(y, late) + push, y)));
            pts.push((0.0, h));
            if let Some(path) = poly(&pts) {
                match p.vgrad(0.0, h, &[(0.0, color.lighten(0.24)), (1.0, color.darken(0.10))]) {
                    Some(g) => p.fill_path_grad(&path, &g),
                    None => p.fill_path(&path, color),
                }
            }
        }
        // The bubbles rise, and vanish on reaching the top.
        for i in 0..16 {
            let x = noise(i * 5) * w + (t * 1.6 + i as f32).sin() * 2.0;
            let up = (t * (0.16 + 0.22 * noise(i * 5 + 1)) + noise(i * 5 + 2)).fract();
            let y = h * (1.05 - up * 1.1);
            let r = 1.1 + 2.2 * noise(i * 5 + 3);
            if x < edge(y, 0.0) - 5.0 {
                p.fill_circle(x, y, r, Rgba::WHITE.with_alpha(0.30 * (1.0 - up * 0.6)));
                p.fill_circle(x - r * 0.3, y - r * 0.3, r * 0.35, Rgba::WHITE.with_alpha(0.5));
            }
        }
        // The highlight at the top.
        let shine = Rect::new(8.0, h * 0.13, front - 18.0, h * 0.13);
        if shine.w > 4.0 {
            p.fill_rrect(shine, shine.h * 0.5, Rgba::WHITE.with_alpha(0.17));
        }
    }

    fn rocket(&self, p: &mut Painter) {
        let (w, h, t, c) = (self.w, self.h, self.t, self.s.accent);
        self.stars(p, 26, 34.0);
        // The planet it is heading to.
        let (px, r) = (w - h * 0.52, h * 0.30);
        p.glow(px, h * 0.5, r * 1.9, c.with_alpha(0.28));
        p.fill_circle(px, h * 0.5, r, c);
        p.fill_circle(px - r * 0.32, h * 0.5 - r * 0.28, r * 0.30, c.lighten(0.25));
        p.fill_circle(px + r * 0.34, h * 0.5 + r * 0.30, r * 0.20, c.darken(0.14));
        let ring: Vec<(f32, f32)> = (0..=24)
            .map(|i| i as f32 / 24.0 * PI)
            .map(|a| (px + a.cos() * r * 1.65, h * 0.5 + a.sin() * r * 0.42 - a.cos() * r * 0.3))
            .collect();
        for s in ring.windows(2) {
            p.line_round(s[0].0, s[0].1, s[1].0, s[1].1, 1.6, c.lighten(0.4));
        }
        let x = self.at(20.0, h + 14.0);
        let y = h * 0.5 + (t * 2.4).sin() * h * 0.06;
        let u = h / 40.0;
        let fire = hex(FLAME);
        // The trail, more and more transparent toward the back.
        if let (Some(path), Some(g)) = (
            poly(&[(0.0, y), (x - 10.0 * u, y - 3.2 * u), (x - 10.0 * u, y + 3.2 * u)]),
            p.hgrad(0.0, x, &[(0.0, fire.with_alpha(0.0)), (1.0, fire.with_alpha(0.55))]),
        ) {
            p.fill_path_grad(&path, &g);
        }
        let long = (13.0 + 4.0 * (t * 31.0).sin() + 2.0 * (t * 47.0).sin()) * u;
        fill(p, &[(x - 9.0 * u, y - 4.4 * u), (x - 9.0 * u - long, y), (x - 9.0 * u, y + 4.4 * u)], fire);
        fill(
            p,
            &[(x - 9.0 * u, y - 2.4 * u), (x - 9.0 * u - long * 0.55, y), (x - 9.0 * u, y + 2.4 * u)],
            hex(0xffe27a),
        );
        let red = hex(0xf0525f);
        for up in [-1.0, 1.0] {
            fill(
                p,
                &[(x - 3.0 * u, y + up * 4.0 * u), (x - 12.0 * u, y + up * 10.5 * u), (x - 9.5 * u, y + up * 3.0 * u)],
                red,
            );
        }
        let mut b = PathBuilder::new();
        b.move_to(x - 10.0 * u, y - 5.0 * u);
        b.quad_to(x + 5.0 * u, y - 7.5 * u, x + 15.0 * u, y);
        b.quad_to(x + 5.0 * u, y + 7.5 * u, x - 10.0 * u, y + 5.0 * u);
        b.close();
        if let Some(path) = b.finish() {
            let g = p.vgrad(y - 7.0 * u, y + 7.0 * u, &[(0.0, hex(0xffffff)), (1.0, hex(0xb9c0d4))]);
            match g {
                Some(g) => p.fill_path_grad(&path, &g),
                None => p.fill_path(&path, Rgba::WHITE),
            }
        }
        fill(p, &[(x + 8.0 * u, y - 4.3 * u), (x + 15.4 * u, y), (x + 8.0 * u, y + 4.3 * u)], red);
        p.fill_circle(x + 1.0 * u, y, 2.9 * u, hex(0x34425e));
        p.fill_circle(x + 0.4 * u, y - 0.6 * u, 1.7 * u, hex(0x7fd0ff));
    }

    fn train(&self, p: &mut Painter) {
        let (w, h, t, c) = (self.w, self.h, self.t, self.s.accent);
        let u = h / 40.0;
        let rail = h - 7.0 * u;
        // The hills in the background go by slowly.
        for (i, (y, amp, speed)) in [(0.55, 7.0, 5.0), (0.70, 5.0, 11.0)].into_iter().enumerate() {
            let mut pts = vec![(0.0, h)];
            pts.extend(
                (0..=30)
                    .map(|k| k as f32 / 30.0 * w)
                    .map(|x| (x, h * y + ((x + t * speed) * 0.035 + i as f32 * 2.0).sin() * amp * u)),
            );
            pts.push((w, h));
            fill(p, &pts, self.dim(0.05));
        }
        let mut x = -((t * 26.0).rem_euclid(9.0));
        while x < w {
            p.fill_rect(Rect::new(x, rail + 1.0, 3.5, 3.0 * u), self.dim(0.20));
            x += 9.0;
        }
        p.fill_rect(Rect::new(0.0, rail, w, 1.6), self.dim(0.34));
        let head = self.at(30.0 * u, 34.0 * u);
        p.fill_rect(Rect::new(0.0, rail, head, 1.6), c);
        // The station.
        let sx = w - 13.0 * u;
        p.fill_rrect(Rect::new(sx - 8.0 * u, rail - 15.0 * u, 16.0 * u, 15.0 * u), 1.5 * u, self.dim(0.30));
        fill(
            p,
            &[(sx - 11.0 * u, rail - 14.0 * u), (sx, rail - 23.0 * u), (sx + 11.0 * u, rail - 14.0 * u)],
            hex(0xf0525f),
        );
        p.fill_rrect(Rect::new(sx - 3.0 * u, rail - 9.0 * u, 6.0 * u, 9.0 * u), 1.0, hex(0xffd98a));
        // The smoke.
        for i in 0..7 {
            let a = (t * 0.75 + i as f32 / 7.0).fract();
            let (sx, sy) = (head + 6.0 * u - a * 34.0 * u, rail - 19.0 * u - a * 9.0 * u);
            p.fill_circle(sx, sy, (1.8 + a * 4.2) * u, self.dim(0.30 * (1.0 - a)));
        }
        let bounce = (t * 13.0).sin() * 0.35 * u;
        let wheel = |p: &mut Painter, x: f32, r: f32| {
            p.fill_circle(x, rail - r, r, hex(0x2b2f3a));
            p.fill_circle(x, rail - r, r * 0.55, hex(0xc9cfdd));
            let (s, k) = (t * 9.0).sin_cos();
            p.line(
                x - k * r * 0.8,
                rail - r - s * r * 0.8,
                x + k * r * 0.8,
                rail - r + s * r * 0.8,
                1.0,
                hex(0x2b2f3a),
            );
        };
        // The cars, behind the locomotive.
        for i in (0..12).rev() {
            let wx = head - (17.0 + (i + 1) as f32 * 21.0) * u + 4.0 * u;
            if wx < -24.0 * u {
                continue;
            }
            let color = c.mix(hex(RAINBOW[i % 6]), 0.55);
            let y = rail - 14.0 * u + bounce * if i % 2 == 0 { 1.0 } else { -1.0 };
            p.fill_rect(Rect::new(wx + 17.0 * u, rail - 6.0 * u, 5.0 * u, 1.5 * u), hex(0x2b2f3a));
            p.fill_rrect(Rect::new(wx, y, 18.0 * u, 10.5 * u), 2.0 * u, color);
            p.fill_rrect(Rect::new(wx + 2.5 * u, y + 2.2 * u, 5.4 * u, 3.8 * u), 0.8 * u, Rgba::WHITE.with_alpha(0.75));
            p.fill_rrect(
                Rect::new(wx + 10.0 * u, y + 2.2 * u, 5.4 * u, 3.8 * u),
                0.8 * u,
                Rgba::WHITE.with_alpha(0.75),
            );
            wheel(p, wx + 4.5 * u, 2.6 * u);
            wheel(p, wx + 13.5 * u, 2.6 * u);
        }
        // The locomotive.
        let (x, y) = (head - 17.0 * u, rail + bounce);
        let (body, dark) = (c.darken(0.04), c.darken(0.16));
        p.fill_rrect(Rect::new(x + 4.0 * u, y - 22.0 * u, 10.0 * u, 18.5 * u), 1.8 * u, dark);
        p.fill_rrect(Rect::new(x + 2.6 * u, y - 23.4 * u, 12.8 * u, 2.8 * u), 1.2 * u, body);
        p.fill_rrect(Rect::new(x + 6.0 * u, y - 18.6 * u, 6.0 * u, 5.0 * u), 0.8 * u, hex(0xffe9b0));
        p.fill_rrect(Rect::new(x + 13.0 * u, y - 14.5 * u, 15.0 * u, 11.0 * u), 3.2 * u, body);
        p.fill_rrect(Rect::new(x + 21.0 * u, y - 19.0 * u, 4.0 * u, 6.0 * u), 0.8 * u, dark);
        p.fill_circle(x + 28.0 * u, y - 9.4 * u, 1.7 * u, hex(0xffe27a));
        p.glow(x + 31.0 * u, y - 9.0 * u, 9.0 * u, hex(0xffe27a).with_alpha(0.35));
        wheel(p, x + 8.0 * u, 3.8 * u);
        wheel(p, x + 17.5 * u, 2.8 * u);
        wheel(p, x + 24.5 * u, 2.8 * u);
    }

    fn blocks(&self, p: &mut Painter) {
        // In a row of text fewer and bigger ones fit, aligned to the pixels: otherwise they are dust.
        let (low, scale) = (self.h < 26.0, p.s);
        let snap = |v: f32| if low { (v * scale).round() / scale } else { v };
        let (rows, gap, edge) =
            if low { (((self.h - 2.0) / 5.0).clamp(1.0, 4.0) as usize, snap(1.0), 1.0) } else { (4, 1.5, 3.0) };
        let c = snap(((self.h - 2.0 * edge) / rows as f32).max(2.0) - if low { 0.5 / scale } else { 0.0 });
        let cols = ((self.w - 2.0 * edge) / c).floor().max(1.0) as usize;
        let x0 = snap((self.w - cols as f32 * c + gap) * 0.5);
        let y0 = if low { snap((self.h - rows as f32 * c + gap) * 0.5) } else { edge };
        let round = if low { 1.0 } else { 2.0 };
        let n = cols * rows;
        let done = (self.k * n as f32 + 0.001).floor() as usize;
        let color = |i: usize| {
            let hue = hex(RAINBOW[(noise(i as u32 / 3 + 11) * 6.0) as usize % 6]);
            self.s.accent.mix(hue, 0.6)
        };
        let cell = |i: usize| (x0 + (i / rows) as f32 * c, y0 + (rows - 1 - i % rows) as f32 * c);
        for i in 0..n {
            let (x, y) = cell(i);
            let r = Rect::new(x, y, c - gap, c - gap);
            if i < done {
                let base = color(i);
                // A glint runs over what is already in place.
                let wave = (self.t * 0.45).fract() * (self.w + 90.0) - 45.0;
                let lit = clamp01(1.0 - (x + c * 0.5 - wave).abs() / 26.0) * 0.35;
                p.fill_rrect_vgrad(r, round, base.lighten(0.12 + lit), base.darken(0.05));
            } else {
                p.fill_rrect(r, round, self.dim(0.05));
            }
        }
        // The falling one settles and another one starts to fall.
        if done < n {
            let (x, y) = cell(done);
            let fall = (self.t * 1.25).fract();
            let k = ease_in_cubic(clamp01(fall / 0.6));
            let a = 1.0 - clamp01((fall - 0.8) / 0.2);
            let r = Rect::new(x, lerp(-c, y, k), c - gap, c - gap);
            p.fill_rrect(r, round, color(done).lighten(0.1).fade(a));
        }
    }

    fn muncher(&self, p: &mut Painter) {
        let (w, h, t) = (self.w, self.h, self.t);
        let r = h * 0.29;
        let x = self.at(r + 40.0, r + 10.0);
        let y = h * 0.5;
        // The dots that are left; the big one is at the end.
        let mut d = w - 12.0;
        let mut i = 0;
        while d > x + r * 0.4 && self.k < 1.0 {
            let big = i == 0;
            let r = if big { 4.6 + 0.8 * (t * 5.0).sin() } else { 2.0 };
            p.fill_circle(d, y, r, if big { hex(0xffb8a8) } else { self.dim(0.55) });
            d -= 13.0;
            i += 1;
        }
        p.fill_rrect(Rect::new(0.0, y - 1.0, (x - 46.0).max(0.0), 2.0), 1.0, self.s.accent.with_alpha(0.55));
        // The little ghosts follow it.
        for (i, c) in [0xff6b81, 0x5fd0ff].into_iter().enumerate() {
            let gx = x - r - 13.0 - i as f32 * 19.0;
            let gy = y + (t * 5.0 + i as f32 * 1.4).sin() * 1.6;
            let (gr, c) = (7.4, hex(c));
            let mut b = PathBuilder::new();
            b.move_to(gx - gr, gy + gr);
            b.line_to(gx - gr, gy);
            b.cubic_to(gx - gr, gy - gr * 1.33, gx + gr, gy - gr * 1.33, gx + gr, gy);
            b.line_to(gx + gr, gy + gr);
            for k in 1..=6 {
                let up = if (k + (t * 6.0) as i32) % 2 == 0 { 0.0 } else { 2.6 };
                b.line_to(gx + gr - k as f32 * gr / 3.0, gy + gr - up);
            }
            b.close();
            if let Some(path) = b.finish() {
                p.fill_path(&path, c);
            }
            for dx in [-2.6, 2.8] {
                p.fill_circle(gx + dx, gy - 1.6, 2.2, Rgba::WHITE);
                p.fill_circle(gx + dx + 0.9, gy - 1.4, 1.1, hex(0x2a3570));
            }
        }
        let open = 0.10 + 0.62 * (t * 9.0).sin().abs();
        let mut pts = vec![(x - r * 0.12, y)];
        pts.extend(
            (0..=36).map(|i| open + (TAU - 2.0 * open) * i as f32 / 36.0).map(|a| (x + r * a.cos(), y + r * a.sin())),
        );
        fill(p, &pts, hex(0xffd23f));
        p.fill_circle(x + r * 0.10, y - r * 0.52, r * 0.13, hex(0x3a3200));
    }

    fn cat(&self, p: &mut Painter) {
        let (h, t) = (self.h, self.t);
        self.stars(p, 22, 44.0);
        let u = h / 40.0;
        let x = self.at(26.0 * u, 20.0 * u);
        let y = h * 0.5 + (t * 7.0).sin() * 1.3 * u;
        // The rainbow ripples along.
        let band = 3.5 * u;
        for (i, c) in RAINBOW.into_iter().enumerate() {
            let top = |x: f32| y + (i as f32 - 3.0) * band + ((x * 0.16) - t * 9.0).sin() * 1.3 * u;
            let end = x - 9.0 * u;
            let n = (end / 5.0).ceil().max(1.0) as usize;
            let xs: Vec<f32> = (0..=n).map(|k| k as f32 / n as f32 * end).collect();
            let mut pts: Vec<(f32, f32)> = xs.iter().map(|x| (*x, top(*x))).collect();
            pts.extend(xs.iter().rev().map(|x| (*x, top(*x) + band + 0.3)));
            fill(p, &pts, hex(c));
        }
        let (gray, dark) = (hex(0x9aa3b5), hex(0x5d6678));
        // The tail and the legs.
        let tail = (t * 8.0).sin() * 4.0 * u;
        p.line_round(x - 11.0 * u, y + 2.0 * u, x - 17.0 * u, y - 2.0 * u + tail, 3.2 * u, gray);
        for (i, dx) in [-9.0, -4.0, 5.0, 10.0].into_iter().enumerate() {
            let step = (t * 14.0 + i as f32 * 1.6).sin() * 2.2 * u;
            p.line_round(x + dx * u, y + 6.0 * u, x + dx * u + step, y + 11.0 * u, 3.0 * u, dark);
        }
        // The back, with its toast.
        let toast = Rect::new(x - 13.0 * u, y - 9.0 * u, 23.0 * u, 17.0 * u);
        p.fill_rrect(toast, 4.5 * u, hex(0xe9b872));
        p.fill_rrect(toast.inset(2.0 * u), 3.2 * u, hex(0xff9ecb));
        for i in 0..7 {
            let (a, b) = (noise(i * 2 + 70), noise(i * 2 + 71));
            let at = (toast.x + 4.5 * u + a * 11.0 * u, toast.y + 4.0 * u + b * 9.0 * u);
            p.fill_circle(at.0, at.1, 0.9 * u, hex(0xe23f8a));
        }
        // The head.
        let (hx, hy) = (x + 10.0 * u, y + 0.5 * u);
        for s in [-1.0, 1.0] {
            fill(
                p,
                &[
                    (hx + s * 7.6 * u, hy - 2.0 * u),
                    (hx + s * 7.4 * u, hy - 10.4 * u),
                    (hx + s * 1.6 * u, hy - 5.4 * u),
                ],
                gray,
            );
        }
        p.fill_rrect(Rect::centered(hx, hy, 17.0 * u, 13.0 * u), 5.8 * u, gray);
        let blink = if (t * 0.4).fract() > 0.95 { 0.25 } else { 1.0 };
        for s in [-1.0, 1.0] {
            let eye = Rect::centered(hx + s * 3.9 * u, hy - 0.8 * u, 2.5 * u, 3.0 * u * blink);
            p.fill_rrect(eye, 1.2 * u * blink, hex(0x1f2430));
            p.fill_circle(hx + s * 5.9 * u, hy + 2.4 * u, 1.4 * u, hex(0xff9aa8));
        }
        p.line_round(hx - 1.8 * u, hy + 2.6 * u, hx, hy + 3.4 * u, 0.9 * u, hex(0x1f2430));
        p.line_round(hx, hy + 3.4 * u, hx + 1.8 * u, hy + 2.6 * u, 0.9 * u, hex(0x1f2430));
    }

    fn plant(&self, p: &mut Painter) {
        let (w, h, t) = (self.w, self.h, self.t);
        let u = h / 40.0;
        let (stem, leaf) = (hex(0x3fa45b), hex(0x5cc977));
        let base = 12.0 * u;
        let end = self.at(base + 6.0 * u, 16.0 * u);
        // The branch rises from the pot and moves forward swaying in the breeze.
        let y = |x: f32| {
            let start = 1.0 - clamp01((x - base) / (22.0 * u));
            let sway = (t * 1.3 + x * 0.02).sin() * 1.6 * u * clamp01((x - base) / 60.0);
            h * 0.5 + (x * 0.055).sin() * 5.5 * u + sway + start * start * 11.0 * u
        };
        p.fill_rect(Rect::new(0.0, h - 2.5 * u, w, 2.5 * u), hex(0x8a5a3c).with_alpha(0.55));
        let n = ((end - base) / 4.0).ceil().max(1.0) as usize;
        let xs: Vec<f32> = (0..=n).map(|i| lerp(base, end, i as f32 / n as f32)).collect();
        for s in xs.windows(2) {
            p.line_round(s[0], y(s[0]), s[1], y(s[1]), 2.4 * u, stem);
        }
        let mut i = 0;
        let mut x = base + 12.0 * u;
        while x < end - 2.0 {
            // Each leaf opens once the branch has gone past.
            let k = ease_out_back(clamp01((end - x) / (22.0 * u))).max(0.0);
            let up = if i % 2 == 0 { -1.0 } else { 1.0 };
            let (bx, by) = (x, y(x));
            if i % 5 == 3 {
                let (fx, fy) = (bx, by + up * 7.5 * u * k);
                p.line(bx, by, fx, fy, 1.4 * u, stem);
                let c = hex(RAINBOW[(i as usize / 5 * 2) % 6]);
                for a in 0..5 {
                    let (s, co) = (a as f32 / 5.0 * TAU + t * 0.3).sin_cos();
                    p.fill_circle(fx + co * 2.6 * u * k, fy + s * 2.6 * u * k, 2.1 * u * k, c);
                }
                p.fill_circle(fx, fy, 1.7 * u * k, hex(0xffe27a));
            } else {
                let (tx, ty) = (bx + 7.0 * u * k, by + up * (8.0 * u + (t * 1.7 + x).sin() * 0.8 * u) * k);
                let mut b = PathBuilder::new();
                b.move_to(bx, by);
                b.quad_to(bx - 1.5 * u * k, ty, tx, ty);
                b.quad_to(tx + 0.5 * u * k, by + up * 1.5 * u * k, bx, by);
                b.close();
                if let Some(path) = b.finish() {
                    p.fill_path(&path, if i % 2 == 0 { leaf } else { stem.lighten(0.06) });
                }
            }
            x += 11.0 * u;
            i += 1;
        }
        // The tip: a bud, and at the end a flower.
        let (tx, ty) = (end, y(end));
        let bloom = ease_out_back(clamp01((self.k - 0.96) / 0.04)).max(0.0);
        p.fill_circle(tx, ty, 2.4 * u, leaf);
        for a in 0..8 {
            let (s, c) = (a as f32 / 8.0 * TAU + t * 0.25).sin_cos();
            p.fill_circle(tx + c * 5.4 * u * bloom, ty + s * 5.4 * u * bloom, 3.3 * u * bloom, hex(0xff8fb7));
        }
        p.fill_circle(tx, ty, 3.6 * u * bloom, hex(0xffd84d));
        // The pot.
        let pot = hex(0xd9774b);
        fill(
            p,
            &[
                (base - 7.0 * u, h - 13.0 * u),
                (base + 7.0 * u, h - 13.0 * u),
                (base + 5.0 * u, h - 1.5 * u),
                (base - 5.0 * u, h - 1.5 * u),
            ],
            pot,
        );
        p.fill_rrect(Rect::new(base - 8.4 * u, h - 16.0 * u, 16.8 * u, 4.4 * u), 1.4 * u, pot.lighten(0.08));
    }

    fn boxes(&self, p: &mut Painter) {
        let (w, h, t, c) = (self.w, self.h, self.t, self.s.accent);
        let u = h / 40.0;
        let belt = h - 8.0 * u;
        let press = self.at(20.0 * u, 20.0 * u);
        let step = 24.0 * u;
        let cycle = t * 0.85;
        // The belt runs to the left; what goes under the press comes out closed.
        p.fill_rrect(Rect::new(0.0, belt, w, 6.0 * u), 0.0, self.dim(0.16));
        let slide = cycle.fract() * step;
        let mut x = -slide;
        while x < w {
            p.fill_rrect(Rect::new(x, belt + 1.6 * u, 2.0 * u, 2.8 * u), 1.0 * u, self.dim(0.30));
            x += step / 3.0;
        }
        let first = press % step;
        let from = cycle.floor() as i64;
        let mut i = 0i64;
        loop {
            // The center of a box is right under the press at the start of each cycle.
            let cx = first + i as f32 * step - slide;
            if cx - step > w {
                break;
            }
            let id = (i + from).unsigned_abs() as u32;
            let size = (12.0 + 4.0 * noise(id)) * u;
            let r = Rect::new(cx - 8.0 * u, belt - size, 16.0 * u, size);
            if cx <= press + 0.5 || self.k >= 1.0 {
                let card = hex(0xd9a066);
                p.fill_rrect(r, 1.6 * u, card);
                p.fill_rect(Rect::new(cx - 1.6 * u, r.y, 3.2 * u, r.h), c);
                p.fill_rect(Rect::new(r.x, r.y, r.w, 1.2 * u), card.lighten(0.16));
            } else {
                p.stroke_rrect(r.inset(0.6 * u), 1.4 * u, 1.2 * u, self.dim(0.42));
                p.line_round(r.x + 0.6 * u, r.y, r.x - 3.2 * u, r.y - 3.0 * u, 1.2 * u, self.dim(0.42));
                p.line_round(r.right() - 0.6 * u, r.y, r.right() + 3.2 * u, r.y - 3.0 * u, 1.2 * u, self.dim(0.42));
            }
            i += 1;
        }
        // The press comes down when the box is in place.
        let near = (cycle.fract() + 0.5).fract() - 0.5;
        let down = (1.0 - clamp01(near.abs() / 0.16)).powi(2);
        let y = lerp(5.0 * u, belt - 19.0 * u, down);
        p.fill_rect(Rect::new(press - 1.6 * u, 0.0, 3.2 * u, y), self.dim(0.45));
        p.fill_rrect(Rect::new(press - 8.5 * u, y - 1.0 * u, 17.0 * u, 4.6 * u), 1.6 * u, c.lighten(0.1));
        if down > 0.5 {
            for s in [-1.0, 1.0] {
                p.line_round(
                    press + s * 11.0 * u,
                    y + 2.0 * u,
                    press + s * 14.5 * u,
                    y - 1.0 * u,
                    1.2 * u,
                    c.with_alpha(0.8),
                );
            }
        }
    }

    fn snake(&self, p: &mut Painter) {
        let (h, t) = (self.h, self.t);
        let u = h / 40.0;
        let x = self.at(18.0 * u, 16.0 * u);
        let y = |x: f32| h * 0.5 + (x * 0.085 - t * 4.2).sin() * h * 0.17;
        // The apples still to be eaten.
        let mut a = self.w - 12.0 * u;
        while a > x + 9.0 * u {
            let ay = h * 0.5 + (t * 2.0 + a).sin() * 0.8;
            p.fill_circle(a, ay, 3.4 * u, hex(0xf0525f));
            p.line_round(a, ay - 3.0 * u, a + 1.4 * u, ay - 5.2 * u, 1.1 * u, hex(0x4caf6a));
            a -= 21.0 * u;
        }
        let (one, two) = (hex(0x54c777), hex(0x37a05b));
        let mut s = 0.0;
        while s < x {
            let k = s / x.max(1.0);
            let r = (2.2 + 2.9 * clamp01(k * 3.0)) * u;
            p.fill_circle(s, y(s), r, if (s / (7.0 * u)) as i32 % 2 == 0 { one } else { two });
            s += 2.2 * u;
        }
        let (hx, hy) = (x, y(x));
        if (t * 1.1).fract() < 0.35 {
            p.line_round(hx + 7.0 * u, hy, hx + 11.0 * u, hy, 1.1 * u, hex(0xf0525f));
            p.line_round(hx + 11.0 * u, hy, hx + 13.0 * u, hy - 1.6 * u, 1.0 * u, hex(0xf0525f));
            p.line_round(hx + 11.0 * u, hy, hx + 13.0 * u, hy + 1.6 * u, 1.0 * u, hex(0xf0525f));
        }
        p.fill_rrect(Rect::centered(hx + 2.0 * u, hy, 15.0 * u, 12.4 * u), 6.0 * u, one.lighten(0.04));
        for s in [-1.0, 1.0] {
            p.fill_circle(hx + 4.2 * u, hy + s * 3.2 * u, 2.1 * u, Rgba::WHITE);
            p.fill_circle(hx + 4.9 * u, hy + s * 3.2 * u, 1.1 * u, hex(0x1f2430));
        }
    }

    fn comet(&self, p: &mut Painter) {
        let (w, h, t, c) = (self.w, self.h, self.t, self.s.accent);
        self.stars(p, 30, 12.0);
        let x = self.at(14.0, 16.0);
        let y = h * 0.5;
        // Where it arrives.
        let beat = (t * 0.6).fract();
        p.arc(w - 12.0, y, 4.0 + 5.0 * beat, 0.0, TAU, 1.2, c.with_alpha(0.5 * (1.0 - beat)));
        p.arc(w - 12.0, y, 4.0, 0.0, TAU, 1.4, c.with_alpha(0.8));
        for (wide, a) in [(0.30, 0.30), (0.17, 0.55), (0.08, 0.95)] {
            let tail = poly(&[(0.0, y), (x, y - h * wide), (x + h * wide * 0.6, y), (x, y + h * wide)]);
            let light = c.lighten(0.10 + 0.30 * a);
            let g = p.hgrad(0.0, x, &[(0.0, light.with_alpha(0.0)), (1.0, light.with_alpha(a))]);
            if let (Some(path), Some(g)) = (tail, g) {
                p.fill_path_grad(&path, &g);
            }
        }
        // The sparks are left behind.
        for i in 0..22 {
            let a = (t * (0.35 + 0.4 * noise(i * 2)) + noise(i * 2 + 1)).fract();
            let sx = x - a * (x * 0.8).min(130.0);
            let sy = y + (noise(i * 7 + 3) - 0.5) * h * (0.25 + 0.65 * a);
            p.fill_circle(sx, sy, 1.5 * (1.0 - a) + 0.3, c.lighten(0.35).with_alpha(0.9 * (1.0 - a)));
        }
        p.glow(x, y, h * 0.62, c.lighten(0.15).with_alpha(0.55));
        p.fill_circle(x, y, h * 0.135, c.lighten(0.32));
        p.fill_circle(x, y, h * 0.085, Rgba::WHITE);
    }

    fn equalizer(&self, p: &mut Painter) {
        let (h, t) = (self.h, self.t);
        let n = ((self.w - 8.0) / 7.0).floor().max(1.0) as usize;
        let x0 = (self.w - n as f32 * 7.0 + 2.5) * 0.5;
        let [hue, s, l] = self.s.accent.to_hsl();
        for i in 0..n {
            let f = i as f32;
            let on = clamp01(self.k * n as f32 - f);
            // Several waves that do not line up: it never repeats the same drawing.
            let v = 0.5 + 0.5 * (t * 5.3 + f * 0.9).sin() * (t * 2.1 - f * 0.35).cos();
            let v = 0.22 + 0.66 * (0.6 * v + 0.4 * (0.5 + 0.5 * (t * 7.7 + f * 2.3).sin()));
            let tall = lerp(0.12, v, on) * h;
            let c = Rgba::from_hsl(hue + 70.0 * f / n as f32, s.max(0.45), l);
            let r = Rect::new(x0 + f * 7.0, (h - tall) * 0.5, 4.5, tall);
            p.fill_rrect_vgrad(r, 2.25, self.dim(0.14).mix(c.lighten(0.16), on), self.dim(0.14).mix(c, on));
        }
    }

    fn rain(&self, p: &mut Painter) {
        const LETTERS: &[u8] = b"01<>*+=/#%&$?ABCDEFKLMNRSTXZ23456789";
        let (h, t) = (self.h, self.t);
        let n = (self.w / 9.0).floor().max(1.0) as usize;
        let x0 = (self.w - n as f32 * 9.0) * 0.5;
        let front = self.k * n as f32;
        for i in 0..n {
            let on = clamp01(front - i as f32);
            let seed = i as u32 * 31;
            let speed = 20.0 + 26.0 * noise(seed);
            let long = h + 46.0;
            let run = t * speed + noise(seed + 1) * long;
            let (y, lap) = (run % long, (run / long) as u32);
            for j in 0..5u32 {
                let cy = y - j as f32 * 9.0;
                if !(-6.0..h + 6.0).contains(&cy) {
                    continue;
                }
                let which = noise(seed + lap * 7 + j * 3 + (t * 5.0 + j as f32) as u32 / 3);
                let c = char::from(LETTERS[(which * LETTERS.len() as f32) as usize % LETTERS.len()]);
                let a = 1.0 - j as f32 / 5.0;
                let lit = if j == 0 { self.s.accent.lighten(0.38) } else { self.s.accent.with_alpha(a) };
                let color = self.dim(0.13 * a).mix(lit, on);
                let r = Rect::centered(x0 + (i as f32 + 0.5) * 9.0, cy, 12.0, 10.0);
                p.text_in(c.encode_utf8(&mut [0; 4]), r, 9.0, Weight::Bold, color, HAlign::Center);
            }
        }
    }

    fn ring(&self, p: &mut Painter) {
        let (w, h, t, c) = (self.w, self.h, self.t, self.s.accent);
        let (x, y, r) = (w * 0.5, h * 0.5, h * 0.5 - 4.5);
        // Little dots reach it from both sides.
        for i in 0..18 {
            let side = if i % 2 == 0 { -1.0 } else { 1.0 };
            let a = (t * 0.42 + noise(i * 4 + 1)).fract();
            let far = lerp(w * 0.5, r + 5.0, a);
            let dy = (noise(i * 4 + 2) - 0.5) * h * 0.62 * (1.0 - a * 0.7);
            p.fill_circle(x + side * far, y + dy, 1.0 + 1.1 * a, c.with_alpha(0.75 * a.min((1.0 - a) * 6.0)));
        }
        p.glow(x, y, r * 1.7, c.with_alpha(0.16));
        p.arc(x, y, r, 0.0, TAU, 4.4, self.dim(0.13));
        match self.s.part {
            Some(k) => {
                p.arc(x, y, r, 0.0, TAU * k, 4.4, c);
                let (s, co) = (TAU * k).sin_cos();
                p.fill_circle(x + r * s, y - r * co, 3.4 + 0.5 * (t * 4.0).sin(), c.lighten(0.3));
                let text = i18n::number((k * 100.0).floor());
                p.text_in(
                    &text,
                    Rect::centered(x, y, r * 2.0, 14.0),
                    h * 0.29,
                    Weight::Bold,
                    self.s.fg,
                    HAlign::Center,
                );
            }
            None => {
                let long = 0.18 + 0.14 * (t * 2.2).sin();
                p.arc(x, y, r, t * 4.0, TAU * long, 4.4, c);
                p.arc(x, y, r * 0.56, -t * 5.0, TAU * 0.3, 3.0, c.with_alpha(0.55));
            }
        }
    }

    fn plain(&self, p: &mut Painter) {
        let (w, h, t, c) = (self.w, self.h, self.t, self.s.accent);
        let bar = Rect::new(10.0, h * 0.5 - 5.0, w - 20.0, 10.0);
        p.fill_rrect(bar, 5.0, self.dim(0.12));
        let full = match self.s.part {
            Some(k) => Rect::new(bar.x, bar.y, (bar.w * k).max(10.0), bar.h),
            // Without knowing how much is left, a stretch goes back and forth.
            None => {
                let long = bar.w * 0.28;
                Rect::new(bar.x + (bar.w - long) * (0.5 - 0.5 * (t * 1.8).cos()), bar.y, long, bar.h)
            }
        };
        let g = p.hgrad(full.x, full.right(), &[(0.0, c.darken(0.06)), (1.0, c.lighten(0.18))]);
        if let (Some(path), Some(g)) = (rrect_path(full, 5.0), g) {
            p.fill_path_grad(&path, &g);
        }
        p.glow(full.right() - 4.0, full.cy(), 13.0, c.lighten(0.2).with_alpha(0.45));
        // A glint runs along it.
        let at = full.x - 30.0 + (t * 0.55).fract() * (full.w + 60.0);
        let shine = p.hgrad(
            at - 22.0,
            at + 22.0,
            &[
                (0.0, Rgba::WHITE.with_alpha(0.0)),
                (0.5, Rgba::WHITE.with_alpha(0.42)),
                (1.0, Rgba::WHITE.with_alpha(0.0)),
            ],
        );
        if let (Some(path), Some(g)) = (rrect_path(full, 5.0), shine) {
            p.fill_path_grad(&path, &g);
        }
    }
}

/// How long the celebration lasts.
pub const PARTY: f32 = 2.4;

/// Confetti that bursts from the middle of `r` and falls. `t`: seconds since it finished.
pub fn confetti(p: &mut Painter, r: Rect, t: f32, seed: u32) {
    if !(0.0..PARTY).contains(&t) {
        return;
    }
    let out = 1.0 - clamp01((t - PARTY + 0.7) / 0.7);
    for i in 0..46u32 {
        let n = |k: u32| noise(seed.wrapping_mul(97) ^ (i * 13 + k));
        let (vx, vy) = ((n(0) - 0.5) * r.w * 1.5, -(0.7 + 0.9 * n(1)) * r.h * 1.5);
        // They shoot out fast and the air slows them down.
        let glide = 1.0 - (-t * 2.4).exp();
        let x = r.cx() + vx * glide * 0.75 + (t * (3.0 + 3.0 * n(2)) + i as f32).sin() * 4.0;
        let y = r.cy() + r.h * 0.2 + vy * glide * 0.42 + r.h * 0.62 * t * t * (0.5 + 0.5 * n(3));
        let (w, h) = (3.0 + 3.0 * n(4), 2.0 + 2.0 * n(5));
        // As it spins it is seen edge-on.
        let (s, c) = (t * (4.0 + 7.0 * n(6)) + n(7) * TAU).sin_cos();
        let (ax, ay, bx, by) = (c * w, s * w, -s * h * c.abs().max(0.25), c * h);
        let color = hex(RAINBOW[i as usize % 6]).with_alpha(out);
        fill(p, &[(x - ax, y - ay), (x + bx, y + by), (x + ax, y + ay), (x - bx, y - by)], color);
    }
}

/// A check mark that draws itself inside a circle.
pub fn check(p: &mut Painter, (x, y): (f32, f32), r: f32, t: f32, c: Rgba) {
    let k = ease_out_back(clamp01(t / 0.35)).max(0.0);
    let beat = clamp01(t / 0.7);
    p.arc(x, y, r * (1.0 + 0.7 * ease_out_cubic(beat)), 0.0, TAU, 1.5, c.with_alpha(0.5 * (1.0 - beat)));
    p.fill_circle(x, y, r * k, c);
    let d = clamp01((t - 0.18) / 0.3);
    let (a, b, e) = ((x - r * 0.42, y + r * 0.04), (x - r * 0.10, y + r * 0.36), (x + r * 0.46, y - r * 0.32));
    let (one, two) = (clamp01(d / 0.4), clamp01((d - 0.4) / 0.6));
    if one > 0.0 {
        p.line_round(a.0, a.1, lerp(a.0, b.0, one), lerp(a.1, b.1, one), r * 0.22, Rgba::WHITE);
    }
    if two > 0.0 {
        p.line_round(b.0, b.1, lerp(b.0, e.0, two), lerp(b.1, e.1, two), r * 0.22, Rgba::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::test_res;

    fn scene(part: Option<f32>, t: f32, dark: bool) -> Scene {
        let (accent, fg) = if dark { (hex(0x6aa5ff), hex(0xe8e8f0)) } else { (hex(0x2f6fe0), hex(0x20222a)) };
        Scene { part, k: part.unwrap_or_else(|| Scene::sway(t)), t, accent, fg, dark }
    }

    fn shot(res: &mut Res, e: Effect, s: &Scene, k: f32) -> Pixmap {
        let mut pm = Pixmap::new((272.0 * k) as u32, (40.0 * k) as u32).unwrap();
        paint(&mut pm, res, e, s, k, (272.0, 40.0));
        pm
    }

    /// `TERMKYN_SHOTS=… cargo test effects_show`: a sheet with all of them.
    #[test]
    fn effects_show() {
        let mut res = test_res();
        let all: Vec<Effect> = Effect::ALL.iter().copied().filter(|e| *e != Effect::Surprise).collect();
        let whens = [(Some(0.22), 1.3), (Some(0.68), 4.4), (Some(1.0), 9.0), (None, 2.0)];
        for dark in [true, false] {
            let mut sheet = Pixmap::new(280 * 4 + 8, 48 * all.len() as u32 + 8).unwrap();
            let back = if dark { hex(0x24252c) } else { hex(0xf4f4f8) };
            sheet.fill(back.to_skia());
            for (y, e) in all.iter().enumerate() {
                for (x, (part, t)) in whens.iter().enumerate() {
                    let pm = shot(&mut res, *e, &scene(*part, *t, dark), 1.0);
                    let used = pm.pixels().iter().filter(|p| p.alpha() > 100).count();
                    assert!(used > 100, "{e:?} does not show in {part:?}");
                    crate::gfx::blit_over(&mut sheet.as_mut(), &pm, 8 + x as i32 * 280, 8 + y as i32 * 48, 1.0);
                }
            }
            if let Ok(d) = std::env::var("TERMKYN_SHOTS") {
                crate::gfx::save_png(&sheet, &format!("{d}/effects-{}.png", if dark { "night" } else { "day" }));
            }
        }
    }

    /// Each one moves with time and with progress, and does not look like the others.
    #[test]
    fn effects_differ() {
        let mut res = test_res();
        let far = |a: &Pixmap, b: &Pixmap| {
            let n = a.data().chunks_exact(4).zip(b.data().chunks_exact(4)).filter(|(a, b)| a != b).count();
            n as f32 / (a.width() * a.height()) as f32
        };
        let mut seen: Vec<(Effect, Pixmap)> = Vec::new();
        for e in Effect::ALL.iter().copied().filter(|e| *e != Effect::Surprise) {
            let a = shot(&mut res, e, &scene(Some(0.5), 3.0, true), 1.0);
            let b = shot(&mut res, e, &scene(Some(0.5), 3.4, true), 1.0);
            let c = shot(&mut res, e, &scene(Some(0.62), 3.0, true), 1.0);
            assert!(far(&a, &b) > 0.004, "{e:?} stays still: {}", far(&a, &b));
            assert!(far(&a, &c) > 0.02, "{e:?} does not advance: {}", far(&a, &c));
            for (o, p) in &seen {
                assert!(far(&a, p) > 0.1, "{e:?} is the same as {o:?}");
            }
            seen.push((e, a));
        }
    }

    #[test]
    fn the_surprise_changes() {
        let got: std::collections::HashSet<Effect> = (0..200).map(|i| pick(Effect::Surprise, i)).collect();
        assert_eq!(got.len(), Effect::ALL.len() - 1);
        assert_eq!(pick(Effect::Train, 4), Effect::Train);
    }

    /// Odd sizes and times do not break it.
    #[test]
    fn odd_sizes() {
        let mut res = test_res();
        for e in Effect::ALL.iter().copied() {
            for (w, h) in [(1.0, 1.0), (12.0, 40.0), (900.0, 6.0)] {
                for t in [0.0f32, 0.001, 86_400.0] {
                    let mut pm = Pixmap::new(w as u32, h as u32).unwrap();
                    paint(&mut pm, &mut res, e, &scene(Some(t.min(1.0)), t, true), 1.0, (w, h));
                    paint(&mut pm, &mut res, e, &scene(None, t, true), 1.0, (w, h));
                }
            }
        }
    }
}
