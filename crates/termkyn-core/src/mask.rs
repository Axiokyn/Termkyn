//! What covers a password while it is typed: one figure per key, each with its color. Nothing
//! of what is typed reaches this code, only how many characters there are.

use crate::anim::ease_out_back;
use crate::color::Rgba;
use crate::config::{Mask, MaskColor};
use crate::glyphs::render_svg;
use crate::termfont::TermFont;
use crate::view::plain_text;
use std::fmt::Write;
use tiny_skia::Pixmap;

/// How long each figure takes to appear.
pub const POP: f32 = 0.22;
/// How long one beat of “Pulse” lasts.
pub const BEAT: f32 = 0.9;
/// The space taken by the padlock, and by the pulse line, in cells.
const LOCK: f32 = 2.4;
const LINE: f32 = 9.0;

/// What has to be drawn.
pub struct Marks<'a> {
    pub kind: Mask,
    pub color: MaskColor,
    pub lock: bool,
    /// The text and accent colors, readable on the background, and whether the background is dark.
    pub ink: Rgba,
    pub accent: Rgba,
    pub dark: bool,
    /// Changes what comes up in “Mix” and in “Symbols”. It does not depend on what is typed.
    pub seed: u64,
    /// How long ago each character was typed.
    pub ages: &'a [f32],
    /// How long ago a key was pressed, and how long the padlock has been there.
    pub beat: f32,
    pub born: f32,
}

/// How many cells each figure takes: the more detailed ones, a bit more.
fn slot(kind: Mask) -> f32 {
    match kind {
        Mask::None | Mask::Pulse => 0.0,
        Mask::Tiny | Mask::Asterisks | Mask::Bars | Mask::Symbols => 1.0,
        Mask::Dots | Mask::Rings | Mask::Squares | Mask::Diamonds | Mask::Dashes => 1.25,
        _ => 1.7,
    }
}

/// The space taken by `n` characters, in cells.
pub fn width(kind: Mask, lock: bool, n: usize) -> f32 {
    let marks = if kind == Mask::Pulse { LINE } else { slot(kind) * n as f32 };
    marks + if lock { LOCK } else { 0.0 }
}

/// How many figures fit in `cells` cells: with more, the last ones are shown.
pub fn fits(kind: Mask, lock: bool, cells: usize) -> usize {
    let room = cells as f32 - if lock { LOCK } else { 0.0 };
    match kind {
        Mask::None | Mask::Pulse => 0,
        _ => (room / slot(kind)).max(0.0) as usize,
    }
}

/// The ones “Mix” can draw.
const MIXED: &[Mask] = &[
    Mask::Dots,
    Mask::Squares,
    Mask::Diamonds,
    Mask::Stars,
    Mask::Hearts,
    Mask::Moons,
    Mask::Flowers,
    Mask::Drops,
    Mask::Bolts,
    Mask::Paws,
    Mask::Cats,
];
/// The one for character `i`: jumping around, and none repeats until all have come up.
fn mix(seed: u64, i: usize) -> Mask {
    let (n, dice) = (MIXED.len(), mixed(seed) as usize);
    // (There are eleven, a prime: any step goes through all of them.)
    MIXED[(dice % n + i * (1 + dice / n % (n - 1))) % n]
}
const SYMBOLS: &[char] = &['#', '%', '&', '@', '$', '?', '!', '+', '=', '*', '§', '~'];

/// The figure, in 24×24. “C” is its color and “H” that of the inner details.
fn figure(kind: Mask) -> &'static str {
    match kind {
        Mask::None | Mask::Symbols | Mask::Mixed | Mask::Pulse => "",
        Mask::Dots => r#"<circle cx="12" cy="12" r="8.6" fill="C"/>"#,
        Mask::Tiny => r#"<circle cx="12" cy="12" r="4.6" fill="C"/>"#,
        Mask::Rings => r#"<circle cx="12" cy="12" r="7.4" fill="none" stroke="C" stroke-width="3.6"/>"#,
        Mask::Asterisks => {
            r#"<path d="M12 3.5v17M4.6 7.8l14.8 8.4M19.4 7.8L4.6 16.2" stroke="C" stroke-width="3.6" stroke-linecap="round"/>"#
        }
        Mask::Squares => r#"<rect x="4" y="4" width="16" height="16" rx="3" fill="C"/>"#,
        Mask::Diamonds => {
            r#"<path d="M12 3l8.6 9-8.6 9-8.6-9z" fill="C" stroke="C" stroke-width="1.6" stroke-linejoin="round"/>"#
        }
        Mask::Bars => r#"<rect x="8.6" y="-2" width="6.8" height="28" rx="3.4" fill="C"/>"#,
        Mask::Dashes => r#"<rect x="2.4" y="9.4" width="19.2" height="5.2" rx="2.6" fill="C"/>"#,
        Mask::Stars => {
            r#"<path d="M12 2.6l2.9 6 6.6.9-4.8 4.6 1.2 6.6-5.9-3.2-5.9 3.2 1.2-6.6-4.8-4.6 6.6-.9z" fill="C" stroke="C" stroke-width="1.2" stroke-linejoin="round"/>"#
        }
        Mask::Hearts => {
            r#"<path d="M12 21.2C5.2 16.4 2 12.9 2 8.8a5.3 5.3 0 0 1 10-2.5 5.3 5.3 0 0 1 10 2.5c0 4.1-3.2 7.6-10 12.4z" fill="C"/>"#
        }
        Mask::Moons => r#"<path d="M14.6 2.4A9.8 9.8 0 1 0 21.8 15 8.3 8.3 0 0 1 14.6 2.4z" fill="C"/>"#,
        Mask::Flowers => {
            r#"<g fill="C"><circle cx="12" cy="6" r="4.5"/><circle cx="17.7" cy="10.2" r="4.5"/><circle cx="15.5" cy="16.9" r="4.5"/><circle cx="8.5" cy="16.9" r="4.5"/><circle cx="6.3" cy="10.2" r="4.5"/></g><circle cx="12" cy="12" r="3.4" fill="H"/>"#
        }
        Mask::Drops => {
            r#"<path d="M12 1.8C7.6 7.6 5 11.2 5 15a7 7 0 0 0 14 0c0-3.8-2.6-7.4-7-13.2z" fill="C"/><path d="M8.6 15.2a3.5 3.5 0 0 0 2.6 3.3" fill="none" stroke="H" stroke-width="1.8" stroke-linecap="round"/>"#
        }
        Mask::Bolts => {
            r#"<path d="M14 1.8L4.6 13.8h5.8L9 22.2l9.6-12.4h-6.2z" fill="C" stroke="C" stroke-width="1.2" stroke-linejoin="round"/>"#
        }
        Mask::Paws => {
            r#"<g fill="C"><path d="M12 11.4c3.4 0 6.2 3.2 6.2 6.2 0 2.4-1.8 3.6-3.6 3.2-1.8-.4-3.4-.4-5.2 0-1.8.4-3.6-.8-3.6-3.2 0-3 2.8-6.2 6.2-6.2z"/><ellipse cx="3.8" cy="11.4" rx="2.4" ry="3.1"/><ellipse cx="8.7" cy="6" rx="2.5" ry="3.4"/><ellipse cx="15.3" cy="6" rx="2.5" ry="3.4"/><ellipse cx="20.2" cy="11.4" rx="2.4" ry="3.1"/></g>"#
        }
        Mask::Cats => {
            r#"<path d="M3 2.4l6 4.2h6l6-4.2v11.8a9 7.6 0 0 1-18 0z" fill="C" stroke="C" stroke-width="1" stroke-linejoin="round"/><g fill="H"><ellipse cx="8.4" cy="12.6" rx="1.7" ry="2.2"/><ellipse cx="15.6" cy="12.6" rx="1.7" ry="2.2"/><path d="M10.6 16.6h2.8L12 18.2z"/></g>"#
        }
    }
}

const PADLOCK: &str = r#"<path d="M7.2 11.5V8a4.8 4.8 0 0 1 9.6 0v3.5" fill="none" stroke="C" stroke-width="2.7"/><rect x="3.8" y="10.4" width="16.4" height="11.8" rx="2.8" fill="C"/><circle cx="12" cy="15.4" r="2" fill="H"/><path d="M12 15.4v3" stroke="H" stroke-width="1.9" stroke-linecap="round"/>"#;

/// A number that doesn't resemble the previous one (the SplitMix64 mixer).
pub fn mixed(seed: u64) -> u64 {
    let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

impl Marks<'_> {
    /// The color of figure number `i`.
    fn tint(&self, i: usize) -> Rgba {
        let turn = |c: Rgba, by: f32| {
            let [h, s, l] = c.to_hsl();
            // A gray accent has nowhere to rotate to.
            Rgba::from_hsl((h + by).rem_euclid(360.0), s.max(0.55), l)
        };
        match self.color {
            MaskColor::Text => self.ink,
            MaskColor::Accent => self.accent,
            MaskColor::Blend => turn(self.accent, 110.0 * (i as f32 / 9.0).min(1.0)),
            MaskColor::Rainbow => Rgba::from_hsl((i as f32 * 33.0) % 360.0, 0.85, if self.dark { 0.68 } else { 0.42 }),
        }
    }

    /// The whole drawing, with the last character ending at `width`. `first`: which one is the
    /// first visible.
    pub fn draw(&self, font: &mut TermFont, (w, h): (u32, u32), first: usize) -> Option<Pixmap> {
        let cw = font.m.w as f32;
        let mid = h as f32 * 0.5;
        let mut svg =
            format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}">"#);
        let mut put = |body: &str, c: Rgba, x: f32, size: f32, age: f32| {
            let k = size / 24.0 * ease_out_back((age / POP).clamp(0.0, 1.0)).max(0.0);
            let inner = if c.luminance() > 0.3 { "#16171c" } else { "#ffffff" };
            let body = body
                .replace("\"C\"", &format!("\"{}\"", c.with_alpha(1.0).to_hex()))
                .replace("\"H\"", &format!("\"{inner}\""));
            let _ =
                write!(svg, r#"<g transform="translate({x:.2} {mid:.2}) scale({k:.4}) translate(-12 -12)">{body}</g>"#);
        };
        let mut x = 0.0;
        if self.lock {
            put(PADLOCK, self.tint(0), cw * (LOCK - 0.55) * 0.5, (cw * 1.75).min(h as f32 * 0.86), self.born);
            x += LOCK * cw;
        }
        let step = slot(self.kind) * cw;
        let size = (step * 0.94).min(h as f32 * 0.8);
        let mut letters = Vec::new();
        for (i, age) in self.ages.iter().enumerate().skip(first) {
            let at = x + ((i - first) as f32 + 0.5) * step;
            let dice = mixed(self.seed.wrapping_add(i as u64)) as usize;
            match self.kind {
                Mask::Symbols => letters.push((SYMBOLS[dice % SYMBOLS.len()], at - cw * 0.5, self.tint(i))),
                Mask::Mixed => put(figure(mix(self.seed, i)), self.tint(i), at, size, *age),
                k => put(figure(k), self.tint(i), at, size, *age),
            }
        }
        if self.kind == Mask::Pulse {
            self.pulse(&mut svg, x, cw, h as f32);
        }
        svg.push_str("</svg>");
        let mut pm = render_svg(svg.as_bytes(), w, h)?;
        for (c, x, ink) in letters {
            plain_text(&mut pm, font, c.encode_utf8(&mut [0; 4]), (x.round() as i32, 0), ink);
        }
        Some(pm)
    }

    /// A line that beats with each key: it shows that you are typing, and not how many characters.
    fn pulse(&self, svg: &mut String, x: f32, cw: f32, h: f32) {
        let (long, mid) = ((LINE - 0.8) * cw, h * 0.5);
        let t = (self.beat / BEAT).clamp(0.0, 1.0);
        // The beat runs along the line and fades out.
        let (at, high) = (long * (0.12 + 0.76 * t), h * 0.4 * (1.0 - t * t));
        let mut d = format!("M{x:.1} {mid:.1}");
        for (dx, dy) in [(-1.3, 0.0), (-0.75, -0.25), (-0.35, 0.3), (0.0, -1.0), (0.4, 0.8), (0.75, 0.0)] {
            let px = (at + dx * cw).clamp(0.0, long);
            let _ = write!(d, "L{:.1} {:.1}", x + px, mid + dy * high);
        }
        let _ = write!(d, "L{:.1} {mid:.1}", x + long);
        let stops = |i: usize| self.tint(i).with_alpha(1.0).to_hex();
        let _ = write!(
            svg,
            r#"<defs><linearGradient id="g" gradientUnits="userSpaceOnUse" x1="{x:.1}" y1="0" x2="{:.1}" y2="0"><stop offset="0" stop-color="{}"/><stop offset=".5" stop-color="{}"/><stop offset="1" stop-color="{}"/></linearGradient></defs><path d="{d}" fill="none" stroke="url(#g)" stroke-width="{:.2}" stroke-linejoin="round" stroke-linecap="round"/>"#,
            x + long,
            stops(0),
            stops(5),
            stops(9),
            (cw * 0.2).max(1.2),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Text;

    fn draw(kind: Mask, color: MaskColor, n: usize, seed: u64) -> Pixmap {
        let mut font = TermFont::new(&Text::default(), 12.0, 1.0, None);
        let ages = vec![9.0; n];
        let (ink, accent) = (Rgba::WHITE, Rgba::rgb8(255, 177, 59));
        let m = Marks { kind, color, lock: false, ink, accent, dark: true, seed, ages: &ages, beat: 9.0, born: 9.0 };
        let size = (font.m.w as u32 * 20, font.m.h as u32);
        m.draw(&mut font, size, 0).unwrap()
    }

    /// All are visible, all differ, and each character adds its own without touching the others.
    #[test]
    fn each_one_shows_and_differs() {
        let mut seen: Vec<(Mask, Vec<u8>)> = Vec::new();
        for &k in Mask::ALL.iter().filter(|k| **k != Mask::None) {
            let four = draw(k, MaskColor::Text, 4, 1);
            let ink: u32 = four.pixels().iter().map(|p| u32::from(p.alpha())).sum::<u32>() / 255;
            assert!(ink > 25, "{k:?}: {ink}");
            for (o, d) in &seen {
                assert!(d != four.data(), "{k:?} is the same as {o:?}");
            }
            let five = draw(k, MaskColor::Text, 5, 1);
            assert_eq!(five.data() == four.data(), k == Mask::Pulse, "{k:?}");
            // The fifth starts after the first four.
            let edge = (slot(k) * 4.0 * four.width() as f32 / 20.0) as usize;
            let same = four.data().chunks_exact(4).zip(five.data().chunks_exact(4)).enumerate();
            let near = same.filter(|(i, (a, b))| a != b && i % four.width() as usize + 1 < edge).count();
            assert_eq!(near, 0, "{k:?}");
            seen.push((k, four.data().to_vec()));
        }
    }

    #[test]
    fn colors_and_chance() {
        let all: Vec<_> = MaskColor::ALL.iter().map(|c| draw(Mask::Dots, *c, 6, 1)).collect();
        for i in 0..all.len() {
            for j in 0..i {
                assert!(all[i].data() != all[j].data(), "{i} and {j}");
            }
        }
        // With another random seed others come up; the rest doesn't change.
        for (k, moves) in [(Mask::Symbols, true), (Mask::Mixed, true), (Mask::Hearts, false)] {
            let (a, b) = (draw(k, MaskColor::Text, 6, 1), draw(k, MaskColor::Text, 6, 2));
            assert_eq!(a.data() != b.data(), moves, "{k:?}");
        }
    }

    #[test]
    fn mix_without_repeats() {
        for seed in 0..300 {
            let mut all: Vec<_> = (40..40 + MIXED.len()).map(|i| mix(seed, i) as u8).collect();
            all.sort_unstable();
            all.dedup();
            assert_eq!(all.len(), MIXED.len(), "{seed}");
        }
    }

    #[test]
    fn the_ones_that_fit() {
        for &k in Mask::ALL.iter().filter(|k| !matches!(k, Mask::None | Mask::Pulse)) {
            for room in [0, 1, 5, 12, 80] {
                let n = fits(k, true, room);
                assert!(n == 0 || width(k, true, n) <= room as f32 + 0.01, "{k:?} in {room}");
                assert!(width(k, true, n + 1) > room as f32, "{k:?} in {room}");
            }
        }
    }
}
