//! RGBA colors, not premultiplied, stored in the configuration as "#rrggbbaa".

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const WHITE: Rgba = Rgba::rgb(1.0, 1.0, 1.0);
    pub const BLACK: Rgba = Rgba::rgb(0.0, 0.0, 0.0);
    pub const TRANSPARENT: Rgba = Rgba::new(0.0, 0.0, 0.0, 0.0);

    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Self { r, g, b, a: 1.0 }
    }

    pub fn rgb8(r: u8, g: u8, b: u8) -> Self {
        Self::rgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
    }

    pub fn with_alpha(self, a: f32) -> Self {
        Self { a: a.clamp(0.0, 1.0), ..self }
    }

    /// Multiplies the alpha (for fades).
    pub fn fade(self, k: f32) -> Self {
        Self { a: (self.a * k).clamp(0.0, 1.0), ..self }
    }

    pub fn mix(self, o: Rgba, t: f32) -> Rgba {
        let t = t.clamp(0.0, 1.0);
        Rgba::new(
            self.r + (o.r - self.r) * t,
            self.g + (o.g - self.g) * t,
            self.b + (o.b - self.b) * t,
            self.a + (o.a - self.a) * t,
        )
    }

    /// Relative luminance (WCAG).
    pub fn luminance(&self) -> f32 {
        fn lin(c: f32) -> f32 {
            if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        }
        0.2126 * lin(self.r) + 0.7152 * lin(self.g) + 0.0722 * lin(self.b)
    }

    /// Contrast between two opaque colors (WCAG, from 1 to 21).
    pub fn contrast(&self, o: &Rgba) -> f32 {
        let (a, b) = (self.luminance(), o.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    pub fn is_dark(&self) -> bool {
        self.luminance() < 0.25
    }

    pub fn lighten(self, k: f32) -> Rgba {
        self.mix(Rgba::WHITE.with_alpha(self.a), k)
    }

    pub fn darken(self, k: f32) -> Rgba {
        self.mix(Rgba::BLACK.with_alpha(self.a), k)
    }

    /// To paint with it: in the order of the pixels (see `gfx`), blue first.
    pub fn to_skia(self) -> tiny_skia::Color {
        tiny_skia::Color::from_rgba(
            self.b.clamp(0.0, 1.0),
            self.g.clamp(0.0, 1.0),
            self.r.clamp(0.0, 1.0),
            self.a.clamp(0.0, 1.0),
        )
        .unwrap_or(tiny_skia::Color::TRANSPARENT)
    }

    /// Red, green and blue in 0..=255, without the opacity.
    pub fn bytes(self) -> [u8; 3] {
        [self.r, self.g, self.b].map(|c| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
    }

    /// As a pixel (see `gfx`): blue, green, red and opacity, already multiplied by it.
    pub fn premul8(self) -> [u8; 4] {
        let a = self.a.clamp(0.0, 1.0);
        let q = |c: f32| (c.clamp(0.0, 1.0) * a * 255.0 + 0.5) as u8;
        [q(self.b), q(self.g), q(self.r), (a * 255.0 + 0.5) as u8]
    }

    pub fn to_hex(&self) -> String {
        let q = |c: f32| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        if q(self.a) == 255 {
            format!("#{:02x}{:02x}{:02x}", q(self.r), q(self.g), q(self.b))
        } else {
            format!("#{:02x}{:02x}{:02x}{:02x}", q(self.r), q(self.g), q(self.b), q(self.a))
        }
    }

    pub fn parse(s: &str) -> Option<Rgba> {
        let h = s.trim().strip_prefix('#')?;
        if !h.is_ascii() {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
        match h.len() {
            6 => Some(Rgba::rgb8(byte(0)?, byte(2)?, byte(4)?)),
            8 => Some(Rgba::rgb8(byte(0)?, byte(2)?, byte(4)?).with_alpha(byte(6)? as f32 / 255.0)),
            _ => None,
        }
    }

    /// Reads "r,g,b" as in kdeglobals.
    pub fn parse_kde(s: &str) -> Option<Rgba> {
        let mut it = s.split(',').map(|p| p.trim().parse::<u8>().ok());
        let r = it.next()??;
        let g = it.next()??;
        let b = it.next()??;
        Some(Rgba::rgb8(r, g, b))
    }

    /// Hue (0..360), saturation and lightness (0..1). A gray has no hue: it gives 0.
    pub fn to_hsl(&self) -> [f32; 3] {
        let (max, min) = (self.r.max(self.g).max(self.b), self.r.min(self.g).min(self.b));
        let l = (max + min) * 0.5;
        let d = max - min;
        if d < 1.0e-5 {
            return [0.0, 0.0, l];
        }
        let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1.0e-5);
        let h = if max == self.r {
            ((self.g - self.b) / d).rem_euclid(6.0)
        } else if max == self.g {
            (self.b - self.r) / d + 2.0
        } else {
            (self.r - self.g) / d + 4.0
        };
        [h * 60.0, s.clamp(0.0, 1.0), l]
    }

    /// Color from hue (0..360), saturation and lightness (0..1).
    pub fn from_hsl(h: f32, s: f32, l: f32) -> Rgba {
        let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
        let hp = (h.rem_euclid(360.0)) / 60.0;
        let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
        let (r, g, b) = match hp as i32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = l - c / 2.0;
        Rgba::rgb(r + m, g + m, b + m)
    }
}

impl TryFrom<String> for Rgba {
    type Error = String;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        Rgba::parse(&s).ok_or_else(|| format!("invalid color: {s}"))
    }
}

impl From<Rgba> for String {
    fn from(c: Rgba) -> String {
        c.to_hex()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip() {
        let c = Rgba::parse("#3d8bfd80").unwrap_or(Rgba::BLACK);
        assert_eq!(c.to_hex(), "#3d8bfd80");
        assert_eq!(Rgba::parse("#ffffff").map(|c| c.to_hex()), Some("#ffffff".into()));
        assert!(Rgba::parse("#ff").is_none());
        assert!(Rgba::parse("#ññññññ").is_none());
    }

    #[test]
    fn hsl_round_trip() {
        for hex in ["#3d8bfd", "#e5484d", "#3cb371", "#000000", "#ffffff", "#808080", "#1e1e24", "#ff00ff", "#e8b31a"] {
            let c = Rgba::parse(hex).unwrap_or(Rgba::BLACK);
            let [h, s, l] = c.to_hsl();
            assert_eq!(Rgba::from_hsl(h, s, l).to_hex(), hex);
        }
    }

    #[test]
    fn kde() {
        assert_eq!(Rgba::parse_kde("61,174,233"), Some(Rgba::rgb8(61, 174, 233)));
        assert_eq!(Rgba::parse_kde("1,2"), None);
    }
}
