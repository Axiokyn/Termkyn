//! Texto: fuentes del sistema con ab_glyph y caché de glifos ya rasterizados.

use crate::color::Rgba;
use crate::fontdb;
use ab_glyph::{Font, FontVec, GlyphId, PxScale, ScaleFont, point};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use tiny_skia::PixmapMut;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight {
    Regular,
    Bold,
}

/// Glifo rasterizado: cobertura (0–255) de `w`×`h` desplazada `left`, `top` desde el punto
/// de la línea base.
pub struct GlyphBitmap {
    pub left: i32,
    pub top: i32,
    pub w: u32,
    pub h: u32,
    pub cov: Vec<u8>,
}

pub struct Fonts {
    regular: Option<Rc<FontVec>>,
    bold: Option<Rc<FontVec>>,
    /// (peso, glifo, tamaño en cuartos de píxel) → mapa de cobertura.
    cache: HashMap<(Weight, u16, u32), Option<Rc<GlyphBitmap>>>,
}

fn load_font(path: Option<PathBuf>, weight: f32) -> Option<Rc<FontVec>> {
    use ab_glyph::VariableFont;
    let p = path?;
    let data = std::fs::read(&p).ok()?;
    let mut f = FontVec::try_from_vec(data).ok()?;
    // Fuentes variables (Noto Sans en Fedora): elegir el peso por el eje "wght".
    f.set_variation(b"wght", weight);
    Some(Rc::new(f))
}

/// Sin ninguna fuente en el sistema, la que trae la app.
fn own(weight: f32) -> Option<Rc<FontVec>> {
    use ab_glyph::VariableFont;
    let mut f = FontVec::try_from_vec(crate::termfont::ROMAN.to_vec()).ok()?;
    f.set_variation(b"wght", weight);
    Some(Rc::new(f))
}

/// Las mismas fuentes, sin volver a leerlas.
impl Clone for Fonts {
    fn clone(&self) -> Fonts {
        Fonts { regular: self.regular.clone(), bold: self.bold.clone(), cache: HashMap::new() }
    }
}

impl Fonts {
    /// Carga la fuente sans-serif del sistema (normal y negrita).
    pub fn load() -> Fonts {
        let regular = load_font(fontdb::sans(false), 400.0).or_else(|| own(400.0));
        let bold = load_font(fontdb::sans(true), 650.0).or_else(|| own(650.0));
        Fonts { regular, bold, cache: HashMap::new() }
    }

    pub fn empty() -> Fonts {
        Fonts { regular: None, bold: None, cache: HashMap::new() }
    }

    pub fn available(&self) -> bool {
        self.regular.is_some()
    }

    fn font(&self, w: Weight) -> Option<&FontVec> {
        match w {
            Weight::Bold => self.bold.as_deref().or(self.regular.as_deref()),
            Weight::Regular => self.regular.as_deref(),
        }
    }

    /// Convierte un tamaño "CSS" (em) a la escala de ab_glyph (alto ascendente-descendente).
    fn px_scale(font: &FontVec, size: f32) -> PxScale {
        let upem = font.units_per_em().unwrap_or(1000.0).max(1.0);
        PxScale::from(size * font.height_unscaled() / upem)
    }

    /// Ancho del texto en las mismas unidades que `size`.
    pub fn measure(&self, text: &str, size: f32, w: Weight) -> f32 {
        let Some(font) = self.font(w) else { return text.chars().count() as f32 * size * 0.5 };
        let sf = font.as_scaled(Self::px_scale(font, size));
        let mut x = 0.0;
        let mut prev: Option<GlyphId> = None;
        for c in text.chars() {
            let id = sf.glyph_id(c);
            if let Some(p) = prev {
                x += sf.kern(p, id);
            }
            x += sf.h_advance(id);
            prev = Some(id);
        }
        x
    }

    /// Ascendente (positivo) y descendente (negativo) para `size`.
    pub fn metrics(&self, size: f32, w: Weight) -> (f32, f32) {
        match self.font(w) {
            Some(font) => {
                let sf = font.as_scaled(Self::px_scale(font, size));
                (sf.ascent(), sf.descent())
            }
            None => (size * 0.8, -size * 0.2),
        }
    }

    /// Recorta con "…" para que entre en `max_w`.
    pub fn ellipsize(&self, text: &str, size: f32, w: Weight, max_w: f32) -> String {
        if self.measure(text, size, w) <= max_w {
            return text.to_string();
        }
        let ell = "…";
        let ew = self.measure(ell, size, w);
        let mut out = String::new();
        let mut width = 0.0;
        for c in text.chars() {
            let cw = self.measure(c.encode_utf8(&mut [0; 4]), size, w);
            if width + cw + ew > max_w {
                break;
            }
            width += cw;
            out.push(c);
        }
        let trimmed = out.trim_end().to_string();
        trimmed + ell
    }

    /// Parte el texto en líneas que entran en `max_w` (por palabras).
    pub fn wrap(&self, text: &str, size: f32, w: Weight, max_w: f32, max_lines: usize) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        let mut cur = String::new();
        // El espacio duro (el de « » y de antes de los dos puntos, en francés) no corta el renglón.
        for word in text.split(|c: char| c.is_whitespace() && c != '\u{a0}').filter(|w| !w.is_empty()) {
            let cand = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if self.measure(&cand, size, w) <= max_w || cur.is_empty() {
                cur = cand;
            } else {
                lines.push(std::mem::take(&mut cur));
                cur = word.to_string();
            }
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
        if lines.len() > max_lines && max_lines > 0 {
            let rest = lines[max_lines - 1..].join(" ");
            lines.truncate(max_lines - 1);
            lines.push(self.ellipsize(&rest, size, w, max_w));
        }
        lines
            .into_iter()
            .map(|l| if self.measure(&l, size, w) > max_w { self.ellipsize(&l, size, w, max_w) } else { l })
            .collect()
    }

    /// Dibuja en píxeles físicos: `x` es el borde izquierdo y `baseline` la línea base.
    /// `clip` (x0, y0, x1, y1) limita lo pintado.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        pm: &mut PixmapMut,
        text: &str,
        x: f32,
        baseline: f32,
        size: f32,
        w: Weight,
        color: Rgba,
        clip: Option<(i32, i32, i32, i32)>,
    ) -> f32 {
        if color.a <= 0.0 {
            return 0.0;
        }
        self.glyphs(text, x, baseline, size, w, |bm, gx, gy| blit_coverage(pm, bm, gx, gy, color, clip))
    }

    /// Recorre los glifos ya rasterizados con su esquina superior izquierda en píxeles
    /// enteros. Devuelve el ancho del texto.
    pub fn glyphs(
        &mut self,
        text: &str,
        x: f32,
        baseline: f32,
        size: f32,
        w: Weight,
        mut f: impl FnMut(&Rc<GlyphBitmap>, i32, i32),
    ) -> f32 {
        if size < 1.0 {
            return 0.0;
        }
        let Fonts { regular, bold, cache } = self;
        let font = match w {
            Weight::Bold => bold.as_ref().or(regular.as_ref()),
            Weight::Regular => regular.as_ref(),
        };
        let Some(font) = font else { return 0.0 };
        let scale = Self::px_scale(font, size);
        let sf = font.as_scaled(scale);
        let size_q = (size * 4.0).round() as u32;
        let mut glyphs: Vec<(GlyphId, f32)> = Vec::new();
        let mut pen = x;
        let mut prev: Option<GlyphId> = None;
        for c in text.chars() {
            if c.is_control() {
                continue;
            }
            let id = sf.glyph_id(c);
            if let Some(p) = prev {
                pen += sf.kern(p, id);
            }
            glyphs.push((id, pen));
            pen += sf.h_advance(id);
            prev = Some(id);
        }
        let width = pen - x;
        let by = baseline.round();
        for (id, gx) in glyphs {
            let key = (w, id.0, size_q);
            if !cache.contains_key(&key) {
                let bm = rasterize(font, id, scale).map(Rc::new);
                if cache.len() > 6000 {
                    cache.clear();
                }
                cache.insert(key, bm);
            }
            if let Some(Some(bm)) = cache.get(&key) {
                f(bm, gx.round() as i32 + bm.left, by as i32 + bm.top);
            }
        }
        width
    }
}

fn rasterize(font: &FontVec, id: GlyphId, scale: PxScale) -> Option<GlyphBitmap> {
    let glyph = id.with_scale_and_position(scale, point(0.0, 0.0));
    let og = font.outline_glyph(glyph)?;
    let b = og.px_bounds();
    let w = (b.max.x - b.min.x).ceil().max(0.0) as u32;
    let h = (b.max.y - b.min.y).ceil().max(0.0) as u32;
    if w == 0 || h == 0 || w > 2048 || h > 2048 {
        return None;
    }
    let mut cov = vec![0u8; (w * h) as usize];
    og.draw(|x, y, c| {
        if x < w && y < h {
            cov[(y * w + x) as usize] = (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    });
    Some(GlyphBitmap { left: b.min.x.floor() as i32, top: b.min.y.floor() as i32, w, h, cov })
}

fn blit_coverage(
    pm: &mut PixmapMut,
    bm: &GlyphBitmap,
    x0: i32,
    y0: i32,
    color: Rgba,
    clip: Option<(i32, i32, i32, i32)>,
) {
    let pw = pm.width() as i32;
    let ph = pm.height() as i32;
    let (cx0, cy0, cx1, cy1) = clip.unwrap_or((0, 0, pw, ph));
    let (cx0, cy0, cx1, cy1) = (cx0.max(0), cy0.max(0), cx1.min(pw), cy1.min(ph));
    let [sr, sg, sb, sa] = color.premul8();
    let data = pm.data_mut();
    for gy in 0..bm.h as i32 {
        let y = y0 + gy;
        if y < cy0 || y >= cy1 {
            continue;
        }
        for gx in 0..bm.w as i32 {
            let x = x0 + gx;
            if x < cx0 || x >= cx1 {
                continue;
            }
            let c = bm.cov[(gy * bm.w as i32 + gx) as usize] as u32;
            if c == 0 {
                continue;
            }
            let i = ((y * pw + x) * 4) as usize;
            let Some(px) = data.get_mut(i..i + 4) else { continue };
            let a = (sa as u32 * c + 127) / 255;
            if a == 0 {
                continue;
            }
            let inv = 255 - a;
            let src = [sr as u32 * c / 255, sg as u32 * c / 255, sb as u32 * c / 255, a];
            for k in 0..4 {
                px[k] = (src[k] + (px[k] as u32 * inv + 127) / 255).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sin_fuentes_no_falla() {
        let f = Fonts::empty();
        assert!(f.measure("hola", 10.0, Weight::Regular) > 0.0);
        assert_eq!(f.ellipsize("hola", 10.0, Weight::Regular, 1000.0), "hola");
    }

    #[test]
    fn con_fuente_del_sistema_mide_y_recorta() {
        let f = Fonts::load();
        if !f.available() {
            return;
        }
        let w1 = f.measure("Hola", 14.0, Weight::Regular);
        let w2 = f.measure("Hola mundo", 14.0, Weight::Regular);
        assert!(w2 > w1 && w1 > 10.0);
        let e = f.ellipsize("Un nombre muy largo de aplicación", 14.0, Weight::Regular, 80.0);
        assert!(e.ends_with('…'));
        assert!(f.measure(&e, 14.0, Weight::Regular) <= 80.5);
        let lines = f.wrap("Visual Studio Code Insiders Edición", 12.0, Weight::Regular, 70.0, 2);
        assert!(lines.len() <= 2);
    }
}
