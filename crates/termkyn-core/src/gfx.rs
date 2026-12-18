//! Dibujo en coordenadas lógicas con escala `s` a píxeles físicos, con el procesador, sobre un
//! `PixmapMut` de tiny-skia. Es el de Dokyn, sin la parte de OpenGL.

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

/// Color premultiplicado.
type Premul = [f32; 4];
/// Rectángulo `[x, y, ancho, alto]` en píxeles físicos.
type Quad = [f32; 4];

/// Las sombras de hasta tantos píxeles se guardan armadas (256 KiB cada una como mucho).
const SHADOW_IMG_MAX: f32 = 65_536.0;

/// Recursos compartidos por todas las ventanas.
pub struct Res {
    pub fonts: Fonts,
    pub glyphs: GlyphCache,
    shadows: HashMap<(u32, u32), Rc<Pixmap>>,
    /// Sombras chicas ya armadas enteras, por (radio, desenfoque, ancho, alto) físicos.
    shadow_imgs: HashMap<(u32, u32, u32, u32), Rc<Pixmap>>,
}

impl Res {
    pub fn new(fonts: Fonts) -> Res {
        Res { fonts, glyphs: GlyphCache::default(), shadows: HashMap::new(), shadow_imgs: HashMap::new() }
    }

    /// Suelta lo que se puede volver a armar (sombras y trazados), para liberar memoria cuando
    /// se cierra un menú grande.
    pub fn trim(&mut self) {
        self.shadows.clear();
        self.shadow_imgs.clear();
    }

    /// Sombra entera de `w`×`h` píxeles armada con la base de `(rad, blur)`, guardada para
    /// copiarla tal cual: todas las celdas de una grilla tienen la misma.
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

    /// Sombra base (9 partes) para un radio y desenfoque en píxeles físicos.
    fn shadow_tile(&mut self, rad: u32, blur: u32) -> Option<Rc<Pixmap>> {
        let key = (rad, blur);
        if let Some(p) = self.shadows.get(&key) {
            return Some(p.clone());
        }
        let edge = rad + 2 * blur;
        let size = 2 * edge + 4;
        let mut alpha = vec![0u8; (size * size) as usize];
        // Rectángulo redondeado opaco dentro del margen de desenfoque.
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

/// Pasa píxeles RGBA (como los guarda tiny-skia) a BGRA (ARGB8888 de Wayland), en el lugar.
/// Por palabras de 32 bits, que el compilador puede hacer de a varios píxeles juntos.
pub fn rgba_to_bgra(bytes: &mut [u8]) {
    let (px, _) = bytes.as_chunks_mut::<4>();
    for p in px {
        let v = u32::from_le_bytes(*p);
        *p = ((v & 0xff00_ff00) | ((v >> 16) & 0xff) | ((v & 0xff) << 16)).to_le_bytes();
    }
}

/// Desenfoque de caja en 3 pasadas (aproxima un gaussiano), solo canal alfa.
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

/// Rectángulo redondeado (radio limitado a la mitad del lado menor).
pub fn rrect_path(r: Rect, rad: f32) -> Option<Path> {
    if r.w <= 0.0 || r.h <= 0.0 {
        return None;
    }
    let rad = rad.max(0.0).min(r.w * 0.5).min(r.h * 0.5);
    if rad < 0.01 && r.w >= 2.0 && r.h >= 2.0 {
        return Some(PathBuilder::from_rect(tiny_skia::Rect::from_xywh(r.x, r.y, r.w, r.h)?));
    }
    let rad = rad.max(0.01);
    // Constante de Bézier para un cuarto de círculo.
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

/// "Squircle" (superelipse) como las placas de los íconos.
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

/// Arco de circunferencia en curvas de Bézier (de a 90° como mucho). Ángulos en radianes,
/// 0 = arriba, sentido de las agujas del reloj.
pub fn arc_path(cx: f32, cy: f32, r: f32, start: f32, sweep: f32) -> Option<Path> {
    let sweep = sweep.clamp(-std::f32::consts::TAU, std::f32::consts::TAU);
    let n = (sweep.abs() / std::f32::consts::FRAC_PI_2).ceil().max(1.0) as usize;
    let step = sweep / n as f32;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    // Punto del círculo para un ángulo medido desde arriba en sentido horario.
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

/// Degradado lineal en coordenadas lógicas (los colores ya llevan la opacidad global).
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

    /// Color premultiplicado en `t` (0 = primer color, 1 = último).
    fn at(&self, t: f32) -> Premul {
        let t = t.clamp(0.0, 1.0);
        let i = self.stops.iter().position(|(p, _)| *p >= t).unwrap_or(self.stops.len().saturating_sub(1));
        let Some(&(p1, b)) = self.stops.get(i) else { return [0.0; 4] };
        let (p0, a) = if i > 0 { self.stops[i - 1] } else { (p1, b) };
        let k = if p1 > p0 { (t - p0) / (p1 - p0) } else { 1.0 };
        let mix = |x: f32, y: f32| (x + (y - x) * k).clamp(0.0, 1.0);
        let al = mix(a.a, b.a);
        [mix(a.r, b.r) * al, mix(a.g, b.g) * al, mix(a.b, b.b) * al, al]
    }
}

pub struct Painter<'a> {
    pm: PixmapMut<'a>,
    /// Tamaño físico del destino.
    pw: u32,
    ph: u32,
    /// Escala de lógico a físico.
    pub s: f32,
    /// Opacidad global (para fundidos).
    pub alpha: f32,
    pub res: &'a mut Res,
    /// Recorte (lógico) para texto e imágenes; se cambia con `set_clip`.
    clip: Option<Rect>,
    /// Máscara del recorte, para lo que dibuja tiny-skia. Es del tamaño de la superficie y hace
    /// todo más lento: se arma recién cuando algo queda cortado por el borde (`clip_to`).
    clip_mask: Option<Mask>,
    /// Lo que se está por dibujar necesita la máscara.
    masked: bool,
    /// `clear()` en la CPU espera al primer dibujo: si es un rectángulo que tapa todo, se
    /// pinta directo en vez de borrar y después mezclar.
    pending_clear: bool,
}

impl Drop for Painter<'_> {
    fn drop(&mut self) {
        self.flush_clear();
    }
}

impl<'a> Painter<'a> {
    /// Pinta con la CPU sobre `pm`.
    pub fn new(pm: PixmapMut<'a>, s: f32, res: &'a mut Res) -> Painter<'a> {
        let (pw, ph) = (pm.width(), pm.height());
        Painter { pm, pw, ph, s, alpha: 1.0, res, clip: None, clip_mask: None, masked: false, pending_clear: false }
    }

    /// Hace el borrado pendiente antes de pintar con la CPU.
    fn flush_clear(&mut self) {
        if self.pending_clear {
            self.pending_clear = false;
            let pm = &mut self.pm;
            pm.fill(tiny_skia::Color::TRANSPARENT);
        }
    }

    /// Limita lo que se dibuja a `c` (lógico).
    pub fn set_clip(&mut self, c: Option<Rect>) {
        if self.clip == c {
            return;
        }
        self.clip = c;
        self.clip_mask = None;
    }

    /// Antes de dibujar algo que ocupa `b` (lógico) con tiny-skia: ¿se ve algo? Prende la máscara
    /// solo si el recorte lo corta.
    fn clip_to(&mut self, b: Rect) -> bool {
        self.masked = false;
        let Some(c) = self.clip else { return true };
        // Un píxel de más por el suavizado.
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

    /// Lo que se puede tocar, en píxeles físicos: la superficie menos el recorte.
    fn bounds_phys(&self) -> (i32, i32, i32, i32) {
        let (w, h) = (self.pw as i32, self.ph as i32);
        match self.clip_phys() {
            Some((x0, y0, x1, y1)) => (x0.max(0), y0.max(0), x1.min(w), y1.min(h)),
            None => (0, 0, w, h),
        }
    }

    /// Rectángulo redondeado con la CPU (`q` en píxeles físicos), sin pasar por tiny-skia.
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
        [r * c.a, g * c.a, b * c.a, c.a]
    }

    pub fn width(&self) -> f32 {
        self.pw as f32 / self.s
    }

    pub fn height(&self) -> f32 {
        self.ph as f32 / self.s
    }

    /// Borra todo a transparente.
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
        // Líneas finas: alinearlas a píxeles enteros y sin suavizado (más nítidas, y
        // tiny-skia tiene casos borde con rectángulos de menos de 2 px).
        let thin = pw < 2.0 || ph < 2.0;
        let q = if thin {
            [(r.x * s).round(), (r.y * s).round(), pw.round().max(1.0), ph.round().max(1.0)]
        } else {
            [r.x * s, r.y * s, pw, ph]
        };
        // Con medio píxel de margen: con escala fraccionaria, el ancho lógico por la escala da
        // 2560,9998 en vez de 2561 (y mezclar la pantalla entera cuesta 40 veces más).
        let (fw, fh) = (self.pw as f32 - 0.5, self.ph as f32 - 0.5);
        let covers = q[0] <= 0.5 && q[1] <= 0.5 && q[0] + q[2] >= fw && q[1] + q[3] >= fh;
        if self.pending_clear && covers {
            // Sobre un buffer vacío, pintar un color que tapa todo es copiarlo, sin mezclar.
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

    /// Trazo con puntas redondeadas (agujas del reloj, anillos de los medidores).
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

    /// Degradado vertical (en coordenadas lógicas).
    pub fn vgrad(&self, y0: f32, y1: f32, stops: &[(f32, Rgba)]) -> Option<Gradient> {
        self.grad((0.0, y0), (0.0, y1), stops)
    }

    pub fn hgrad(&self, x0: f32, x1: f32, stops: &[(f32, Rgba)]) -> Option<Gradient> {
        self.grad((x0, 0.0), (x1, 0.0), stops)
    }

    pub fn fill_rrect_vgrad(&mut self, r: Rect, rad: f32, top: Rgba, bottom: Rgba) {
        self.fill_rrect_stops(r, rad, &[(0.0, top), (1.0, bottom)]);
    }

    /// Rectángulo redondeado con un degradado vertical de varios colores (de arriba a abajo).
    pub fn fill_rrect_stops(&mut self, r: Rect, rad: f32, stops: &[(f32, Rgba)]) {
        let Some(g) = self.vgrad(r.y, r.bottom(), stops) else { return };
        // Cada fila es de un solo color.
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

    /// Resplandor radial (centro opaco que se desvanece).
    pub fn glow(&mut self, cx: f32, cy: f32, rad: f32, c: Rgba) {
        if rad <= 0.5 || c.a <= 0.0 {
            return;
        }
        if !self.clip_to(Rect::new(cx - rad, cy - rad, 2.0 * rad, 2.0 * rad)) {
            return;
        }
        self.flush_clear();
        let stops = vec![
            GradientStop::new(0.0, c.fade(self.alpha).to_skia()),
            GradientStop::new(1.0, c.with_alpha(0.0).to_skia()),
        ];
        if let (Some(shader), Some(path)) = (
            RadialGradient::new(
                Point::from_xy(cx, cy),
                Point::from_xy(cx, cy),
                rad,
                stops,
                SpreadMode::Pad,
                Transform::identity(),
            ),
            PathBuilder::from_circle(cx, cy, rad),
        ) {
            let p = Paint { shader, anti_alias: true, ..Paint::default() };
            let t = self.t();
            let pm = &mut self.pm;
            pm.fill_path(&path, &p, FillRule::Winding, t, self.clip_mask.as_ref().filter(|_| self.masked));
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

    /// Línea con puntas redondeadas.
    pub fn line_round(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, c: Rgba) {
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y0);
        pb.line_to(x1, y1);
        if let Some(path) = pb.finish() {
            self.stroke_path_round(&path, width, c);
        }
    }

    /// Arco de circunferencia con puntas redondeadas. Ángulos en radianes, 0 = arriba y en el
    /// sentido de las agujas del reloj (como un medidor).
    pub fn arc(&mut self, cx: f32, cy: f32, r: f32, start: f32, sweep: f32, width: f32, c: Rgba) {
        if sweep.abs() < 1e-3 || r <= 0.0 {
            return;
        }
        if let Some(path) = arc_path(cx, cy, r, start, sweep) {
            self.stroke_path_round(&path, width, c);
        }
    }

    /// Sombra suave de un rectángulo redondeado (9 partes, barato aunque cambie el tamaño).
    pub fn shadow(&mut self, r: Rect, rad: f32, blur: f32, c: Rgba, dy: f32) {
        self.shadow_with(r, rad, blur, c, dy, true);
    }

    /// Sombra de algo opaco, que la va a tapar: sin el medio (en una ventana grande, pintarlo
    /// cuesta más que todo lo demás).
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
        // Rectángulo físico de la sombra (el original + 2*blur alrededor).
        let x0 = (r.x * s) - 2.0 * blurp as f32;
        let y0 = ((r.y + dy) * s) - 2.0 * blurp as f32;
        let x1 = (r.right() * s) + 2.0 * blurp as f32;
        let y1 = ((r.bottom() + dy) * s) + 2.0 * blurp as f32;
        let e = edge.min((x1 - x0) * 0.5).min((y1 - y0) * 0.5);
        if !self.clip_to(Rect::new(x0 / s, y0 / s, (x1 - x0) / s, (y1 - y0) / s)) {
            return;
        }
        self.flush_clear();
        // Las sombras chicas (la de cada ícono de una grilla) se arman una vez por tamaño y
        // después se copian a píxel entero: armarlas en cada cuadro era casi la mitad del
        // trabajo de pasar de página en la constelación.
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
        // Con desenfoque grande, correr la sombra menos de medio píxel no se nota.
        if e >= edge && blurp >= 12 {
            shadow_fast(pm, &tile, a, (x0, y0, x1, y1), edge, bounds, center);
        } else {
            shadow_nine(pm, &tile, a, (x0, y0, x1, y1), e, mask);
        }
    }
}

/// Sombra en 9 partes con filtrado bilineal (sirve para cualquier tamaño).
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
        // Columnas y filas: [x0, x0+e] [x0+e, x1-e] [x1-e, x1] en destino; en la fuente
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

/// Sombra cuando entra entera la base (el caso común): esquinas copiadas 1:1, bordes
/// estirando una sola fila o columna de la base y el centro como color liso (o nada, si lo va a
/// tapar algo opaco: `center`). Sin salir de `bounds`.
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
        // De la columna `sx` de la base a `px0..px1` del destino.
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

    /// Dónde va una imagen en píxeles físicos y si cae 1:1 (sin escalar).
    fn image_dest(&self, pix: &Pixmap, dest: Rect) -> (f32, f32, f32, f32, bool) {
        let s = self.s;
        let (pw, ph) = (pix.width() as f32, pix.height() as f32);
        let (kx, ky) = (dest.w * s / pw, dest.h * s / ph);
        let exact = (kx - 1.0).abs() < 0.001 && (ky - 1.0).abs() < 0.001;
        let (tx, ty) = (dest.x * s, dest.y * s);
        let (tx, ty) = if exact { (tx.round(), ty.round()) } else { (tx, ty) };
        (tx, ty, kx, ky, exact)
    }

    /// Imagen estirada a `dest` (lógico).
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
            // Sin escalar: mezclarla directo, sin el camino general de tiny-skia (que filtra
            // cada píxel aunque no haga falta y era lo más caro de pasar de página).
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

    fn rect_mask(&self, c: Rect) -> Option<Mask> {
        let mut m = Mask::new(self.pw, self.ph)?;
        let path =
            PathBuilder::from_rect(tiny_skia::Rect::from_xywh(c.x * self.s, c.y * self.s, c.w * self.s, c.h * self.s)?);
        m.fill_path(&path, FillRule::Winding, false, Transform::identity());
        Some(m)
    }

    /// Imagen recortada con una forma (p. ej. el avatar en un círculo).
    pub fn image_clipped(&mut self, pix: &Rc<Pixmap>, dest: Rect, clip: &Path, opacity: f32) {
        let (pw, ph) = (pix.width() as f32, pix.height() as f32);
        if !self.clip_to(path_rect(clip)) {
            return;
        }
        self.flush_clear();
        // En coordenadas lógicas: `fill_path` le aplica la escala al trazado y también al relleno.
        let t = Transform::from_row(dest.w / pw, 0.0, 0.0, dest.h / ph, dest.x, dest.y);
        let shader =
            Pattern::new(pix.as_ref().as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, opacity * self.alpha, t);
        let p = Paint { shader, anti_alias: true, ..Paint::default() };
        let tt = self.t();
        let pm = &mut self.pm;
        pm.fill_path(clip, &p, FillRule::Winding, tt, self.clip_mask.as_ref().filter(|_| self.masked));
    }

    /// Glifo propio de la interfaz, centrado en `dest`.
    pub fn glyph(&mut self, name: &str, dest: Rect, c: Rgba) {
        if c.a <= 0.0 {
            return;
        }
        let px = (dest.w.min(dest.h) * self.s).round().max(4.0) as u32;
        // La transparencia va como opacidad de la imagen: así un fundido no dibuja el SVG de
        // nuevo en cada cuadro (la caché es por color opaco).
        if let Some(pix) = self.res.glyphs.get(name, px, c.with_alpha(1.0)) {
            let size = px as f32 / self.s;
            let d = Rect::centered(dest.cx(), dest.cy(), size, size);
            // Alinear a píxel físico para que los trazos se vean nítidos.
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

    /// Alto de línea aproximado.
    pub fn line_h(&self, size: f32) -> f32 {
        size * 1.3
    }

    /// Texto con su borde superior en `y`. Devuelve el ancho lógico.
    pub fn text(&mut self, text: &str, x: f32, y: f32, size: f32, w: Weight, c: Rgba) -> f32 {
        let sp = size * self.s;
        let (asc, desc) = self.res.fonts.metrics(sp, w);
        // Centrar la caja asc-desc dentro de un alto de línea de 1.3 × size.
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

    /// Texto centrado verticalmente en `r`, alineado y recortado con "…".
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
    /// Textos acortados con «…» (solo si se pidió con `watch_truncated`, para revisar la
    /// interfaz sin mirar capturas).
    static TRUNCATED: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

/// Todos los textos que se dibujan y dónde quedan, para las pruebas.
#[cfg(test)]
pub mod drawn {
    use super::{Painter, Rect};
    use std::cell::RefCell;

    /// Un texto, dónde y en qué capa: lo que tiene sombra (un menú encima del panel) tapa lo de
    /// abajo, así que no se pisan.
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

    /// Solo lo que se ve: ni lo transparente ni lo que queda afuera del recorte.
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

/// Anota un texto que no entró donde iba (si alguien está mirando).
pub fn note_truncated(text: &str) {
    TRUNCATED.with(|v| {
        if let Some(v) = v.borrow_mut().as_mut() {
            v.push(text.to_string());
        }
    });
}

/// Empieza a anotar los textos que no entran en su lugar.
pub fn watch_truncated() {
    TRUNCATED.with(|v| *v.borrow_mut() = Some(Vec::new()));
}

/// Corre `f` sin anotar los textos que corte.
pub fn without_truncated<T>(f: impl FnOnce() -> T) -> T {
    let kept = TRUNCATED.with(|v| v.borrow_mut().take());
    let out = f();
    TRUNCATED.with(|v| *v.borrow_mut() = kept);
    out
}

/// Los textos acortados desde la última llamada.
pub fn take_truncated() -> Vec<String> {
    TRUNCATED.with(|v| v.borrow_mut().as_mut().map(std::mem::take).unwrap_or_default())
}

/// `fill_rect` recortado antes al buffer: sin suavizado, tiny-skia pinta una columna de más
/// a la derecha cuando el rectángulo empieza a la izquierda del buffer (se veía como una
/// línea oscura en las sombras que salen por el borde).
/// Mezcla `src` (RGBA premultiplicado) encima de `dst` con su esquina en (`x`, `y`) y la
/// opacidad dada. Lo que queda afuera de `dst` se recorta.
pub fn blit_over(dst: &mut PixmapMut, src: &Pixmap, x: i32, y: i32, opacity: f32) {
    let all = (0, 0, dst.width() as i32, dst.height() as i32);
    blit_clipped(dst, src, x, y, opacity, all);
}

/// `blit_over` sin salir de `bounds` (izquierda, arriba, derecha, abajo; adentro de `dst`).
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

/// Una fila de `blit_over`: fuente encima con opacidad `k` (0..=255).
fn blend_row(d: &mut [u8], s: &[u8], k: u32) {
    let (dp, _) = d.as_chunks_mut::<4>();
    let (sp, _) = s.as_chunks::<4>();
    for (d, s) in dp.iter_mut().zip(sp) {
        let sa = if k == 255 { u32::from(s[3]) } else { div255(u32::from(s[3]) * k) };
        if sa == 0 {
            continue;
        }
        if sa == 255 {
            *d = *s;
            continue;
        }
        let inv = 255 - sa;
        for c in 0..4 {
            let sc = if k == 255 { u32::from(s[c]) } else { div255(u32::from(s[c]) * k) };
            d[c] = (sc + div255(u32::from(d[c]) * inv)).min(255) as u8;
        }
    }
}

/// Lo que ocupa un trazado.
fn path_rect(p: &Path) -> Rect {
    let b = p.bounds();
    Rect::new(b.left(), b.top(), b.width(), b.height())
}

/// Mezcla un color premultiplicado sobre una fila entera de píxeles.
fn blend_span(row: &mut [u8], c: [u8; 4]) {
    if c[3] == 255 {
        row.as_chunks_mut::<4>().0.fill(c);
        return;
    }
    if c[3] == 0 {
        return;
    }
    let inv = u16::from(255 - c[3]);
    // En 16 bits entra justo (255 × 255 + 128 + 254). De a 4 píxeles, para que el compilador use
    // las instrucciones vectoriales.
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

/// Rectángulo redondeado relleno (`stroke` = 0) o solo su borde hacia adentro, en píxeles físicos
/// y sin salir de `bounds`. `color` da el color premultiplicado de cada fila (según la altura de
/// su centro). El suavizado sale de la distancia al borde, como en el shader de OpenGL: solo se
/// calcula en las esquinas y los bordes, el resto se pinta de corrido.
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
            // En punta: lo que cada píxel tiene tapado de ancho por lo que tiene de alto.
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
    // Desde `zone` px del costado para adentro, toda la fila tiene la misma cobertura. A la altura
    // de las esquinas la franja es del radio; en el resto alcanza con el borde.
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

/// `v / 255` redondeado, sin dividir (para `v` hasta 255 × 255).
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

    /// Imagen premultiplicada con alfas de 0 a 255 y colores variados.
    fn muestra(w: u32, h: u32, semilla: u32) -> Pixmap {
        let mut pm = Pixmap::new(w, h).expect("pixmap");
        for (i, px) in pm.data_mut().chunks_exact_mut(4).enumerate() {
            let v = (i as u32).wrapping_mul(2_654_435_761).wrapping_add(semilla);
            let a = (v >> 24) as u8;
            let c = |k: u32| ((v >> k) & 0xff) as u16 * u16::from(a) / 255;
            px.copy_from_slice(&[c(0) as u8, c(8) as u8, c(16) as u8, a]);
        }
        pm
    }

    #[test]
    fn copia_rapida_igual_que_tiny_skia() {
        let src = muestra(37, 23, 7);
        for (x, y, op) in [(5, 3, 1.0), (-9, -4, 1.0), (40, 30, 0.5), (12, 8, 0.33), (-20, 15, 0.8)] {
            let mut a = muestra(64, 48, 99);
            let mut b = a.clone();
            blit_over(&mut a.as_mut(), &src, x, y, op);
            let paint = PixmapPaint { opacity: op, quality: FilterQuality::Nearest, ..PixmapPaint::default() };
            // Como lo dibujaba la app: en (0, 0) con una traslación.
            let t = Transform::from_translate(x as f32, y as f32);
            b.draw_pixmap(0, 0, src.as_ref(), &paint, t, None);
            let peor = a.data().iter().zip(b.data()).map(|(p, q)| p.abs_diff(*q)).max().unwrap_or(0);
            assert!(peor <= 2, "en ({x}, {y}) con opacidad {op}: diferencia {peor}");
        }
    }

    /// Una sombra chica se arma una vez y se copia: igual que dibujarla en el lugar.
    #[test]
    fn sombra_guardada_igual_que_la_dibujada() {
        let mut r = res();
        let mut guardada = Pixmap::new(200, 160).unwrap();
        Painter::new(guardada.as_mut(), 1.0, &mut r).shadow(
            Rect::new(40.0, 30.0, 90.0, 80.0),
            18.0,
            6.0,
            Rgba::BLACK.with_alpha(0.5),
            3.0,
        );
        let tile = r.shadow_tile(18, 6).unwrap();
        let mut directa = Pixmap::new(200, 160).unwrap();
        // El mismo rectángulo físico que arma `shadow`: el original más 2 × desenfoque.
        let rect = (40.0 - 12.0, 33.0 - 12.0, 130.0 + 12.0, 113.0 + 12.0);
        shadow_nine(&mut directa.as_mut(), &tile, 0.5, rect, 18.0 + 12.0, None);
        let (d, at) = max_diff(&guardada, &directa);
        assert!(d <= 2, "diferencia {d} en {at:?}");
        assert!(!r.shadow_imgs.is_empty(), "no se guardó");
    }

    /// El rectángulo hecho a mano contra el de tiny-skia: con medios píxeles, radios grandes y
    /// chicos, bordes, transparencia y saliéndose por los costados.
    #[test]
    fn rectangulos_a_mano_igual_que_tiny_skia() {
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
                let mut mine = muestra(100, 80, 5);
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
                // Solo el suavizado de las esquinas puede variar un poco.
                assert!(worst <= 64 && big <= 160, "caso {i}, opacidad {a}: peor {worst}, {big} distintos");
            }
        }
    }

    /// Recortada o entera, la imagen cae en el mismo lugar con cualquier escala (con 1,5 la
    /// recortada salía ampliada: miniaturas cortadas y carátulas a rayas).
    #[test]
    fn imagen_recortada_igual_que_entera_con_escala() {
        // Suave, para que el filtrado no pese: rojo a lo ancho, verde a lo alto.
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
            assert!(worst <= 8, "escala {s}: difieren en {worst}");
        }
    }

    /// El recorte corta rectángulos, formas e imágenes por igual, y lo de afuera no se toca.
    #[test]
    fn el_recorte_corta_todo() {
        let clip = Rect::new(20.0, 16.0, 40.0, 30.0);
        let img = Rc::new(muestra(50, 50, 3));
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
                    assert_eq!(a, 0, "se pintó afuera, en ({x}, {y})");
                }
            }
        }
        assert_eq!(inside, 40 * 30, "quedó algo sin pintar adentro");
    }

    #[test]
    fn rgba_a_bgra() {
        let mut v = [1, 2, 3, 4, 10, 20, 30, 40];
        rgba_to_bgra(&mut v);
        assert_eq!(v, [3, 2, 1, 4, 30, 20, 10, 40]);
    }

    #[test]
    fn sombra_y_rrect_no_salen_del_buffer() {
        let mut r = res();
        let mut pm = Pixmap::new(200, 100).unwrap();
        {
            let mut p = Painter::new(pm.as_mut(), 1.5, &mut r);
            p.shadow(Rect::new(10.0, 10.0, 100.0, 40.0), 12.0, 10.0, Rgba::BLACK.with_alpha(0.5), 3.0);
            p.fill_rrect(Rect::new(10.0, 10.0, 100.0, 40.0), 12.0, Rgba::WHITE);
            // Casos borde: tamaños nulos y radios enormes.
            p.shadow(Rect::new(0.0, 0.0, 0.0, 0.0), 5.0, 5.0, Rgba::BLACK, 0.0);
            p.fill_rrect(Rect::new(0.0, 0.0, 3.0, 3.0), 999.0, Rgba::WHITE);
        }
        // Centro pintado de blanco; esquina lejana sin pintar.
        assert_eq!(pm.pixel(90, 45).map(|p| p.red()), Some(255));
        assert_eq!(pm.pixel(199, 99).map(|p| p.alpha()), Some(0));
        // La sombra se ve debajo del rectángulo.
        assert!(pm.pixel(90, 80).map(|p| p.alpha()).unwrap_or(0) > 0);
    }

    #[test]
    fn el_recorte_vale_para_todo_en_la_cpu() {
        let mut r = res();
        let mut pm = Pixmap::new(120, 120).unwrap();
        let clip = Rect::new(20.0, 20.0, 60.0, 60.0);
        {
            let mut p = Painter::new(pm.as_mut(), 1.0, &mut r);
            p.set_clip(Some(clip));
            // Todo lo que sigue se pasa del recorte por algún lado.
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
                assert!(inside || a == 0, "pintó fuera del recorte en ({x}, {y}): alfa {a}");
            }
        }
        // Y adentro sí pintó.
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
    fn sombra_rapida_igual_a_la_de_nueve_partes() {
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
        assert!(d <= 2, "diferencia {d} en {at:?}");
    }

    /// Una sombra que sale por la izquierda del buffer (como la de los menús) no deja una
    /// columna oscura donde empieza el centro.
    #[test]
    fn sombra_cortada_por_el_borde_sin_costura() {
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
                    // Ningún píxel más oscuro que sus dos vecinos por más del redondeo.
                    let bump = a(x, y) - a(x - 1, y).max(a(x + 1, y));
                    assert!(bump <= 1, "costura de {bump} en ({x}, {y}) con desenfoque {blur}");
                }
            }
        }
    }

    #[test]
    fn borrado_diferido_y_relleno_que_tapa_todo() {
        let mut r = res();
        let mut a = Pixmap::new(64, 48).unwrap();
        let mut b = Pixmap::new(64, 48).unwrap();
        // Buffers sucios, como los que se reciclan entre cuadros.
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
        assert!(d <= 1, "diferencia {d} en {at:?}");
        // Sin dibujar nada después de borrar, el buffer queda transparente igual.
        a.fill(tiny_skia::Color::WHITE);
        Painter::new(a.as_mut(), 1.0, &mut r).clear();
        assert_eq!(a.pixel(10, 10).map(|p| p.alpha()), Some(0));
    }

    #[test]
    fn degradado_que_se_sale_por_abajo_con_recorte() {
        // Como las vistas previas de los temas al final de la lista de ajustes.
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
        let px = |x, y| pm.pixel(x, y).map(|c| (c.red(), c.green(), c.blue(), c.alpha())).unwrap();
        assert_eq!(px(230, 110), (0, 0, 0, 0), "pintó fuera de la forma");
        for x in [60, 300] {
            let (rr, _, bb, aa) = px(x, 110);
            assert!(aa == 255 && bb > rr, "arriba del degradado tiene que ser azul en x {x}: {:?}", px(x, 110));
        }
    }

    #[test]
    fn blur_conserva_tamano() {
        let mut a = vec![0u8; 100];
        a[55] = 255;
        box_blur(&mut a, 10, 10, 4);
        assert!(a[55] < 255 && a[55] > 0);
        assert_eq!(a.len(), 100);
    }
}

/// Lo que comparten las pruebas que dibujan.
#[cfg(test)]
pub fn test_res() -> Res {
    Res::new(Fonts::load())
}
