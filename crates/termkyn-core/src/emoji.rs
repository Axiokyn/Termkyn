//! Color glyphs (emoji): those drawn with layers and gradients, and those that are a picture.

use crate::raster::Shape;
use skrifa::bitmap::BitmapData;
use skrifa::color::{Brush, ColorPainter, ColorStop, CompositeMode, Extend, Transform as T};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::types::BoundingBox;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use tiny_skia::{
    BlendMode, Color, FillRule, FilterQuality, GradientStop, LinearGradient, Mask, Paint, Path, PathBuilder, Pattern,
    Pixmap, PixmapPaint, Point, RadialGradient, Rect, Shader, SpreadMode, Transform,
};

/// Draws glyph `g` so that it fits in `w`×`h`, centered.
pub fn render(font: &FontRef, g: GlyphId, w: u32, h: u32) -> Option<Pixmap> {
    if let Some(p) = layers(font, g, w, h) {
        return Some(p);
    }
    picture(font, g, w, h)
}

/// How to take box `b` (in font units, with `y` up) to the center of `w`×`h`.
fn fit(b: (f32, f32, f32, f32), w: u32, h: u32) -> Option<Transform> {
    let (bw, bh) = (b.2 - b.0, b.3 - b.1);
    if bw <= 0.0 || bh <= 0.0 || w == 0 || h == 0 {
        return None;
    }
    let k = (w as f32 / bw).min(h as f32 / bh);
    let (tx, ty) = ((w as f32 - bw * k) / 2.0 - b.0 * k, (h as f32 - bh * k) / 2.0 + b.3 * k);
    Some(Transform::from_row(k, 0.0, 0.0, -k, tx, ty))
}

fn layers(font: &FontRef, g: GlyphId, w: u32, h: u32) -> Option<Pixmap> {
    let glyph = font.color_glyphs().get(g)?;
    let loc = LocationRef::default();
    let upem = f32::from(font.metrics(Size::unscaled(), loc).units_per_em);
    // All the emoji of a font at the same size: the box is that of the whole glyph.
    let adv = font.glyph_metrics(Size::unscaled(), loc).advance_width(g).unwrap_or(upem).max(1.0);
    let b = match glyph.bounding_box(loc, Size::unscaled()) {
        Some(b) if b.x_max > b.x_min && b.y_max > b.y_min => {
            let side = adv.max(b.y_max - b.y_min);
            let (cx, cy) = ((b.x_min + b.x_max) / 2.0, (b.y_min + b.y_max) / 2.0);
            (cx - side / 2.0, cy - side / 2.0, cx + side / 2.0, cy + side / 2.0)
        }
        _ => (0.0, upem * 0.35 - adv / 2.0, adv, upem * 0.35 + adv / 2.0),
    };
    let palettes = font.color_palettes();
    let pal = palettes.get(0)?;
    // With the order of the pixels: blue first.
    let colors = pal.colors().iter().map(|c| Color::from_rgba8(c.blue, c.green, c.red, c.alpha)).collect();
    let mut c = Canvas {
        font,
        layers: vec![(Pixmap::new(w, h)?, BlendMode::SourceOver)],
        at: vec![fit(b, w, h)?],
        clips: vec![None],
        colors,
        w,
        h,
    };
    glyph.paint(loc, &mut c).ok()?;
    while c.layers.len() > 1 {
        c.pop_layer();
    }
    c.layers.pop().map(|(p, _)| p)
}

fn picture(font: &FontRef, g: GlyphId, w: u32, h: u32) -> Option<Pixmap> {
    let strikes = font.bitmap_strikes();
    let b = strikes.glyph_for_size(Size::new(h as f32), g)?;
    let src = match &b.data {
        BitmapData::Png(d) => {
            let mut p = Pixmap::decode_png(d).ok()?;
            crate::gfx::swap_red_blue(p.data_mut());
            p
        }
        BitmapData::Bgra(d) => {
            let mut p = Pixmap::new(b.width, b.height)?;
            let n = d.len().min(p.data().len());
            p.data_mut()[..n].copy_from_slice(&d[..n]);
            p
        }
        BitmapData::Mask(_) => return None,
    };
    Some(scaled(&src, w, h))
}

/// `src` whole and centered in `w`×`h`, without distorting it.
pub fn scaled(src: &Pixmap, w: u32, h: u32) -> Pixmap {
    let k = (w as f32 / src.width() as f32).min(h as f32 / src.height() as f32);
    let Some(mut out) = Pixmap::new(w.max(1), h.max(1)) else { return src.clone() };
    let paint = PixmapPaint { quality: FilterQuality::Bilinear, ..PixmapPaint::default() };
    // Shrinking by halves avoids jagged edges.
    let (mut cur, mut k) = (src.clone(), k);
    while k < 0.5 {
        let Some(mut half) = Pixmap::new((cur.width() / 2).max(1), (cur.height() / 2).max(1)) else { break };
        half.draw_pixmap(0, 0, cur.as_ref(), &paint, Transform::from_scale(0.5, 0.5), None);
        (cur, k) = (half, k * 2.0);
    }
    let (tx, ty) = ((w as f32 - cur.width() as f32 * k) / 2.0, (h as f32 - cur.height() as f32 * k) / 2.0);
    out.draw_pixmap(0, 0, cur.as_ref(), &paint, Transform::from_row(k, 0.0, 0.0, k, tx, ty), None);
    out
}

struct Canvas<'a> {
    font: &'a FontRef<'a>,
    layers: Vec<(Pixmap, BlendMode)>,
    at: Vec<Transform>,
    clips: Vec<Option<Mask>>,
    colors: Vec<Color>,
    w: u32,
    h: u32,
}

struct Pen(PathBuilder);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.quad_to(cx, cy, x, y);
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.0.cubic_to(a, b, c, d, x, y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

impl Canvas<'_> {
    fn now(&self) -> Transform {
        self.at.last().copied().unwrap_or_default()
    }

    fn outline(&self, g: GlyphId) -> Option<Path> {
        let mut pen = Pen(PathBuilder::new());
        let o = self.font.outline_glyphs().get(g)?;
        o.draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::default()), &mut pen).ok()?;
        pen.0.finish()
    }

    fn clip(&mut self, path: Option<Path>) {
        let t = self.now();
        let next = match (self.clips.last().and_then(Option::as_ref), path) {
            (_, None) => Mask::new(self.w, self.h),
            (Some(m), Some(p)) => {
                let mut m = m.clone();
                m.intersect_path(&p, FillRule::Winding, true, t);
                Some(m)
            }
            (None, Some(p)) => Mask::new(self.w, self.h).map(|mut m| {
                m.fill_path(&p, FillRule::Winding, true, t);
                m
            }),
        };
        self.clips.push(next);
    }

    fn color(&self, index: u16, alpha: f32) -> Color {
        // 0xffff: the text color; a lone emoji uses it black or white depending on the background, and
        // here gray.
        let mut c = self.colors.get(usize::from(index)).copied().unwrap_or(Color::from_rgba8(128, 128, 128, 255));
        c.apply_opacity(alpha.clamp(0.0, 1.0));
        c
    }

    fn stops(&self, s: &[ColorStop]) -> Vec<GradientStop> {
        s.iter().map(|s| GradientStop::new(s.offset, self.color(s.palette_index, s.alpha))).collect()
    }

    fn paint(&mut self, path: &Path, path_at: Transform, brush: Brush, brush_at: Transform) {
        // The fill is in the coordinates of the path.
        let Some(back) = path_at.invert() else { return };
        let local = back.pre_concat(brush_at);
        let sweep;
        let shader = match &brush {
            Brush::Solid { palette_index, alpha } => Some(Shader::SolidColor(self.color(*palette_index, *alpha))),
            Brush::LinearGradient { p0, p1, color_stops, extend } => LinearGradient::new(
                Point::from_xy(p0.x, p0.y),
                Point::from_xy(p1.x, p1.y),
                self.stops(color_stops),
                spread(*extend),
                local,
            ),
            Brush::RadialGradient { c0, r0, c1, r1, color_stops, extend } => {
                // The two circles, reduced to a single one: the inner one pushes the colors outward.
                let (big, small) = (r1.max(*r0).max(0.001), r0.min(*r1).max(0.0));
                let flip = r0 > r1;
                let mut s: Vec<(f32, Color)> = color_stops
                    .iter()
                    .map(|s| {
                        let o = if flip { 1.0 - s.offset } else { s.offset };
                        ((small + o * (big - small)) / big, self.color(s.palette_index, s.alpha))
                    })
                    .collect();
                s.sort_by(|a, b| a.0.total_cmp(&b.0));
                let (inner, outer) = if flip { (c1, c0) } else { (c0, c1) };
                RadialGradient::new(
                    Point::from_xy(inner.x, inner.y),
                    Point::from_xy(outer.x, outer.y),
                    big,
                    s.into_iter().map(|(o, c)| GradientStop::new(o, c)).collect(),
                    spread(*extend),
                    local,
                )
            }
            Brush::SweepGradient { c0, start_angle, end_angle, color_stops, extend } => {
                sweep = self.sweep((c0.x, c0.y), *start_angle, *end_angle, color_stops, *extend, brush_at);
                sweep.as_ref().map(|p| Pattern::new(p.as_ref(), SpreadMode::Pad, FilterQuality::Nearest, 1.0, back))
            }
        };
        let Some(shader) = shader else { return };
        let paint = Paint { shader, anti_alias: true, ..Paint::default() };
        let mask = self.clips.last().and_then(Option::as_ref);
        if let Some((p, _)) = self.layers.last_mut() {
            p.fill_path(path, &paint, FillRule::Winding, path_at, mask);
        }
    }

    /// A gradient that sweeps around, pixel by pixel.
    fn sweep(
        &self,
        c: (f32, f32),
        a0: f32,
        a1: f32,
        stops: &[ColorStop],
        extend: Extend,
        at: Transform,
    ) -> Option<Pixmap> {
        let inv = at.invert()?;
        let mut p = Pixmap::new(self.w, self.h)?;
        let cols: Vec<(f32, Color)> = stops.iter().map(|s| (s.offset, self.color(s.palette_index, s.alpha))).collect();
        let (first, last) = (cols.first()?.1, cols.last()?.1);
        for (i, px) in p.pixels_mut().iter_mut().enumerate() {
            let mut q = Point::from_xy((i as u32 % self.w) as f32 + 0.5, (i as u32 / self.w) as f32 + 0.5);
            inv.map_point(&mut q);
            let deg = (q.y - c.1).atan2(q.x - c.0).to_degrees().rem_euclid(360.0);
            let mut t = (deg - a0) / (a1 - a0).abs().max(0.001) * (a1 - a0).signum();
            t = match extend {
                Extend::Repeat => t.rem_euclid(1.0),
                Extend::Reflect => 1.0 - (t.rem_euclid(2.0) - 1.0).abs(),
                _ => t.clamp(0.0, 1.0),
            };
            let k = cols.windows(2).find(|w| t >= w[0].0 && t <= w[1].0);
            let col = match k {
                Some(w) => {
                    let f = ((t - w[0].0) / (w[1].0 - w[0].0).max(1e-6)).clamp(0.0, 1.0);
                    let m = |a: f32, b: f32| a + (b - a) * f;
                    let (a, b) = (w[0].1, w[1].1);
                    Color::from_rgba(
                        m(a.red(), b.red()),
                        m(a.green(), b.green()),
                        m(a.blue(), b.blue()),
                        m(a.alpha(), b.alpha()),
                    )?
                }
                None if t < cols[0].0 => first,
                None => last,
            };
            *px = col.premultiply().to_color_u8();
        }
        Some(p)
    }

    fn everything(&self) -> Option<Path> {
        Some(PathBuilder::from_rect(Rect::from_xywh(0.0, 0.0, self.w as f32, self.h as f32)?))
    }
}

impl ColorPainter for Canvas<'_> {
    fn push_transform(&mut self, t: T) {
        let t = Transform::from_row(t.xx, t.yx, t.xy, t.yy, t.dx, t.dy);
        self.at.push(self.now().pre_concat(t));
    }

    fn pop_transform(&mut self) {
        if self.at.len() > 1 {
            self.at.pop();
        }
    }

    fn push_clip_glyph(&mut self, g: GlyphId) {
        let p = self.outline(g);
        self.clip(p);
    }

    fn push_clip_box(&mut self, b: BoundingBox<f32>) {
        let p = Rect::from_ltrb(b.x_min, b.y_min, b.x_max, b.y_max).map(PathBuilder::from_rect);
        self.clip(p);
    }

    fn pop_clip(&mut self) {
        if self.clips.len() > 1 {
            self.clips.pop();
        }
    }

    fn fill(&mut self, brush: Brush<'_>) {
        if let Some(p) = self.everything() {
            let t = self.now();
            self.paint(&p, Transform::identity(), brush, t);
        }
    }

    fn fill_glyph(&mut self, g: GlyphId, brush_transform: Option<T>, brush: Brush<'_>) {
        if let Some(p) = self.outline(g) {
            let t = self.now();
            let b =
                brush_transform.map_or(t, |b| t.pre_concat(Transform::from_row(b.xx, b.yx, b.xy, b.yy, b.dx, b.dy)));
            self.paint(&p, t, brush, b);
        }
    }

    fn push_layer(&mut self, mode: CompositeMode) {
        if let Some(p) = Pixmap::new(self.w, self.h) {
            self.layers.push((p, blend(mode)));
        }
    }

    fn pop_layer(&mut self) {
        if self.layers.len() < 2 {
            return;
        }
        let Some((top, blend_mode)) = self.layers.pop() else { return };
        if let Some((p, _)) = self.layers.last_mut() {
            let paint = PixmapPaint { blend_mode, ..PixmapPaint::default() };
            p.draw_pixmap(0, 0, top.as_ref(), &paint, Transform::identity(), None);
        }
    }
}

fn spread(e: Extend) -> SpreadMode {
    match e {
        Extend::Repeat => SpreadMode::Repeat,
        Extend::Reflect => SpreadMode::Reflect,
        _ => SpreadMode::Pad,
    }
}

fn blend(m: CompositeMode) -> BlendMode {
    match m {
        CompositeMode::Clear => BlendMode::Clear,
        CompositeMode::Src => BlendMode::Source,
        CompositeMode::Dest => BlendMode::Destination,
        CompositeMode::DestOver => BlendMode::DestinationOver,
        CompositeMode::SrcIn => BlendMode::SourceIn,
        CompositeMode::DestIn => BlendMode::DestinationIn,
        CompositeMode::SrcOut => BlendMode::SourceOut,
        CompositeMode::DestOut => BlendMode::DestinationOut,
        CompositeMode::SrcAtop => BlendMode::SourceAtop,
        CompositeMode::DestAtop => BlendMode::DestinationAtop,
        CompositeMode::Xor => BlendMode::Xor,
        CompositeMode::Plus => BlendMode::Plus,
        CompositeMode::Screen => BlendMode::Screen,
        CompositeMode::Overlay => BlendMode::Overlay,
        CompositeMode::Darken => BlendMode::Darken,
        CompositeMode::Lighten => BlendMode::Lighten,
        CompositeMode::ColorDodge => BlendMode::ColorDodge,
        CompositeMode::ColorBurn => BlendMode::ColorBurn,
        CompositeMode::HardLight => BlendMode::HardLight,
        CompositeMode::SoftLight => BlendMode::SoftLight,
        CompositeMode::Difference => BlendMode::Difference,
        CompositeMode::Exclusion => BlendMode::Exclusion,
        CompositeMode::Multiply => BlendMode::Multiply,
        CompositeMode::HslHue => BlendMode::Hue,
        CompositeMode::HslSaturation => BlendMode::Saturation,
        CompositeMode::HslColor => BlendMode::Color,
        CompositeMode::HslLuminosity => BlendMode::Luminosity,
        _ => BlendMode::SourceOver,
    }
}

/// The outline of a glyph, in pixels with `y` down and the origin at (0, 0).
#[derive(Default)]
pub struct ShapePen(pub Shape);

impl OutlinePen for ShapePen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, -y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, -y);
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.quad_to(cx, -cy, x, -y);
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.0.cubic_to(a, -b, c, -d, x, -y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}
