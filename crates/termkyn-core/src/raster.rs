//! Formas con bordes suaves: contornos que se convierten en cobertura (0–255) por píxel.

use ab_glyph_rasterizer::{Rasterizer, point};

#[derive(Clone, Copy, Debug)]
enum Seg {
    Move(f32, f32),
    Line(f32, f32),
    Quad(f32, f32, f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
    Close,
}

/// Un contorno, en píxeles con `y` para abajo.
#[derive(Clone, Debug, Default)]
pub struct Shape {
    segs: Vec<Seg>,
}

/// Cuánto se alejan los puntos de control de un cuarto de círculo.
const K: f32 = 0.552_284_8;

impl Shape {
    pub fn is_empty(&self) -> bool {
        self.segs.is_empty()
    }

    pub fn move_to(&mut self, x: f32, y: f32) {
        self.segs.push(Seg::Move(x, y));
    }

    pub fn line_to(&mut self, x: f32, y: f32) {
        self.segs.push(Seg::Line(x, y));
    }

    pub fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.segs.push(Seg::Quad(x1, y1, x, y));
    }

    pub fn cubic_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.segs.push(Seg::Cubic(x1, y1, x2, y2, x, y));
    }

    pub fn close(&mut self) {
        self.segs.push(Seg::Close);
    }

    pub fn poly(&mut self, pts: &[(f32, f32)]) {
        for (i, &(x, y)) in pts.iter().enumerate() {
            if i == 0 { self.move_to(x, y) } else { self.line_to(x, y) }
        }
        self.close();
    }

    /// Una línea recta de grosor `g`.
    pub fn line(&mut self, (x0, y0): (f32, f32), (x1, y1): (f32, f32), g: f32) {
        let (dx, dy) = (x1 - x0, y1 - y0);
        let n = (dx * dx + dy * dy).sqrt().max(0.001);
        let (nx, ny) = (-dy / n * g / 2.0, dx / n * g / 2.0);
        self.poly(&[(x0 + nx, y0 + ny), (x1 + nx, y1 + ny), (x1 - nx, y1 - ny), (x0 - nx, y0 - ny)]);
    }

    pub fn circle(&mut self, (x, y): (f32, f32), r: f32) {
        let k = K * r;
        self.move_to(x + r, y);
        self.cubic_to(x + r, y + k, x + k, y + r, x, y + r);
        self.cubic_to(x - k, y + r, x - r, y + k, x - r, y);
        self.cubic_to(x - r, y - k, x - k, y - r, x, y - r);
        self.cubic_to(x + k, y - r, x + r, y - k, x + r, y);
        self.close();
    }

    /// La mitad derecha (o izquierda) de una elipse con centro en `c`.
    pub fn ellipse_half(&mut self, (x, y): (f32, f32), (rx, ry): (f32, f32), right: bool) {
        let s = if right { rx } else { -rx };
        self.move_to(x, y - ry);
        self.cubic_to(x + s * K, y - ry, x + s, y - ry * K, x + s, y);
        self.cubic_to(x + s, y + ry * K, x + s * K, y + ry, x, y + ry);
        self.close();
    }

    /// Un cuarto de aro de radio medio `r` y grosor `g`, en el cuadrante `dir`.
    pub fn arc_band(&mut self, (x, y): (f32, f32), r: f32, g: f32, (sx, sy): (f32, f32)) {
        let (a, b) = (r + g / 2.0, (r - g / 2.0).max(0.0));
        self.move_to(x + sx * a, y);
        self.cubic_to(x + sx * a, y + sy * a * K, x + sx * a * K, y + sy * a, x, y + sy * a);
        self.line_to(x, y + sy * b);
        self.cubic_to(x + sx * b * K, y + sy * b, x + sx * b, y + sy * b * K, x + sx * b, y);
        self.close();
    }

    /// La misma forma con cada punto cambiado por `f`.
    pub fn map(&self, f: impl Fn(f32, f32) -> (f32, f32)) -> Shape {
        let segs = self
            .segs
            .iter()
            .map(|s| match *s {
                Seg::Move(x, y) => {
                    let (x, y) = f(x, y);
                    Seg::Move(x, y)
                }
                Seg::Line(x, y) => {
                    let (x, y) = f(x, y);
                    Seg::Line(x, y)
                }
                Seg::Quad(a, b, x, y) => {
                    let ((a, b), (x, y)) = (f(a, b), f(x, y));
                    Seg::Quad(a, b, x, y)
                }
                Seg::Cubic(a, b, c, d, x, y) => {
                    let ((a, b), (c, d), (x, y)) = (f(a, b), f(c, d), f(x, y));
                    Seg::Cubic(a, b, c, d, x, y)
                }
                Seg::Close => Seg::Close,
            })
            .collect();
        Shape { segs }
    }

    /// El rectángulo que la contiene (x0, y0, x1, y1).
    pub fn bounds(&self) -> Option<(f32, f32, f32, f32)> {
        let mut b: Option<(f32, f32, f32, f32)> = None;
        let mut add = |x: f32, y: f32| {
            b = Some(b.map_or((x, y, x, y), |(a, c, d, e)| (a.min(x), c.min(y), d.max(x), e.max(y))));
        };
        for s in &self.segs {
            match *s {
                Seg::Move(x, y) | Seg::Line(x, y) => add(x, y),
                Seg::Quad(a, c, x, y) => {
                    add(a, c);
                    add(x, y);
                }
                Seg::Cubic(a, c, d, e, x, y) => {
                    add(a, c);
                    add(d, e);
                    add(x, y);
                }
                Seg::Close => {}
            }
        }
        b.filter(|b| [b.0, b.1, b.2, b.3].iter().all(|v| v.is_finite()))
    }

    /// Cobertura en un cuadro de `w`×`h` con origen en (0, 0).
    pub fn coverage(&self, w: usize, h: usize) -> Vec<u8> {
        let mut r = Rasterizer::new(w, h);
        // El trazador no admite salirse por la izquierda ni por arriba: se recorta al cuadro.
        let (fw, fh) = (w as f32, h as f32);
        let mut line = |a: (f32, f32), b: (f32, f32)| {
            clip_line(a, b, fw, fh, |a, b| {
                r.draw_line(point(a.0, a.1), point(b.0, b.1));
            })
        };
        let (mut start, mut at) = ((0.0, 0.0), (0.0, 0.0));
        for s in &self.segs {
            match *s {
                Seg::Move(x, y) => {
                    if at != start {
                        line(at, start);
                    }
                    (start, at) = ((x, y), (x, y));
                }
                Seg::Line(x, y) => {
                    line(at, (x, y));
                    at = (x, y);
                }
                Seg::Quad(a, b, x, y) => {
                    let n = steps((at.0 - 2.0 * a + x).abs().max((at.1 - 2.0 * b + y).abs()));
                    let p0 = at;
                    for i in 1..=n {
                        let t = i as f32 / n as f32;
                        let u = 1.0 - t;
                        let f = |p: f32, c: f32, q: f32| u * u * p + 2.0 * u * t * c + t * t * q;
                        let p = if i == n { (x, y) } else { (f(p0.0, a, x), f(p0.1, b, y)) };
                        line(at, p);
                        at = p;
                    }
                }
                Seg::Cubic(a, b, c, d, x, y) => {
                    let dd = (at.0 - 2.0 * a + c).abs().max((a - 2.0 * c + x).abs());
                    let de = (at.1 - 2.0 * b + d).abs().max((b - 2.0 * d + y).abs());
                    let n = steps(dd.max(de) * 3.0);
                    let p0 = at;
                    for i in 1..=n {
                        let t = i as f32 / n as f32;
                        let u = 1.0 - t;
                        let f = |p: f32, c1: f32, c2: f32, q: f32| {
                            u * u * u * p + 3.0 * u * u * t * c1 + 3.0 * u * t * t * c2 + t * t * t * q
                        };
                        let p = if i == n { (x, y) } else { (f(p0.0, a, c, x), f(p0.1, b, d, y)) };
                        line(at, p);
                        at = p;
                    }
                }
                Seg::Close => {
                    if at != start {
                        line(at, start);
                    }
                    at = start;
                }
            }
        }
        if at != start {
            line(at, start);
        }
        let mut out = vec![0u8; w * h];
        r.for_each_pixel(|i, a| {
            if let Some(v) = out.get_mut(i) {
                *v = (a.min(1.0) * 255.0 + 0.5) as u8;
            }
        });
        out
    }
}

/// En cuántos tramos rectos se parte una curva.
fn steps(bend: f32) -> usize {
    ((bend * 5.0).sqrt().ceil() as usize).clamp(1, 24)
}

/// Deja una línea adentro del cuadro sin cambiar el área que encierra: lo que se sale por un costado
/// corre por el borde.
fn clip_line(a: (f32, f32), b: (f32, f32), w: f32, h: f32, mut f: impl FnMut((f32, f32), (f32, f32))) {
    if a.1 == b.1 || !(a.0 + a.1 + b.0 + b.1).is_finite() {
        return;
    }
    // Los cortes con los cuatro bordes.
    let mut t = [0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
    let mut n = 2;
    for (p, q, edge) in [(a.1, b.1, 0.0), (a.1, b.1, h), (a.0, b.0, 0.0), (a.0, b.0, w)] {
        if (p - edge) * (q - edge) < 0.0 {
            t[n] = (edge - p) / (q - p);
            n += 1;
        }
    }
    t[..n].sort_by(f32::total_cmp);
    let at = |t: f32| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
    for k in t[..n].windows(2) {
        let (p, q) = (at(k[0]), at(k[1]));
        let my = (p.1 + q.1) / 2.0;
        if !(0.0..=h).contains(&my) {
            continue;
        }
        let fit = |p: (f32, f32)| (p.0.clamp(0.0, w), p.1.clamp(0.0, h));
        f(fit(p), fit(q));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn areas() {
        let sum = |s: &Shape, w, h| s.coverage(w, h).iter().map(|v| f32::from(*v) / 255.0).sum::<f32>();
        let mut s = Shape::default();
        s.circle((10.0, 10.0), 6.0);
        assert!((sum(&s, 20, 20) - 113.1).abs() < 1.2);
        // Lo que se sale no molesta.
        let mut s = Shape::default();
        s.poly(&[(-5.0, -5.0), (30.0, -5.0), (30.0, 4.5), (-5.0, 4.5)]);
        assert!((sum(&s, 10, 10) - 45.0).abs() < 0.2);
        let mut s = Shape::default();
        s.circle((0.0, 0.0), 8.0);
        assert!((sum(&s, 10, 10) - 50.3).abs() < 0.5);
        assert_eq!(s.bounds(), Some((-8.0, -8.0, 8.0, 8.0)));
    }
}
