//! Los caracteres que tienen que encajar justo con los de al lado (líneas, bloques, puntos braille
//! y las puntas de los avisos), dibujados a mano al tamaño exacto de la celda.

use crate::raster::Shape;

/// La cobertura de `c` en una celda de `w`×`h`, con líneas de `t` píxeles.
pub fn draw(c: char, w: usize, h: usize, t: f32) -> Option<Vec<u8>> {
    let u = c as u32;
    let mut k = Grid { w, h, cov: vec![0; w * h] };
    let (fw, fh) = (w as f32, h as f32);
    match u {
        0x2500..=0x257f => lines(&mut k, u, t)?,
        0x2580 => k.rect(0.0, 0.0, fw, (fh / 2.0).round(), 255),
        0x2581..=0x2588 => k.rect(0.0, (fh * (1.0 - (u - 0x2580) as f32 / 8.0)).round(), fw, fh, 255),
        0x2589..=0x258f => k.rect(0.0, 0.0, (fw * (0x2590 - u) as f32 / 8.0).round().max(1.0), fh, 255),
        0x2590 => k.rect((fw / 2.0).round(), 0.0, fw, fh, 255),
        0x2591..=0x2593 => k.rect(0.0, 0.0, fw, fh, [64, 128, 191][(u - 0x2591) as usize]),
        0x2594 => k.rect(0.0, 0.0, fw, (fh / 8.0).round().max(1.0), 255),
        0x2595 => k.rect((fw * 7.0 / 8.0).round(), 0.0, fw, fh, 255),
        0x2596..=0x259f => {
            // Arriba a la izquierda, arriba a la derecha, abajo a la izquierda, abajo a la derecha.
            let m = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14][(u - 0x2596) as usize];
            k.mosaic(m, 2);
        }
        0x1fb00..=0x1fb3b => {
            // Los seis pedazos, salteando los que ya existen como bloques.
            let mut m = u - 0x1fb00 + 1;
            m += u32::from(m >= 21) + u32::from(m + 1 >= 42);
            k.mosaic(m, 3);
        }
        0x2800..=0x28ff => braille(&mut k, u - 0x2800),
        0xe0b0..=0xe0bf => powerline(&mut k, u, t),
        _ => return None,
    }
    Some(k.cov)
}

/// ¿Lo dibuja este módulo?
pub fn covers(c: char) -> bool {
    matches!(c as u32, 0x2500..=0x259f | 0x2800..=0x28ff | 0x1fb00..=0x1fb3b | 0xe0b0..=0xe0bf)
}

struct Grid {
    w: usize,
    h: usize,
    cov: Vec<u8>,
}

impl Grid {
    /// Un rectángulo en píxeles enteros.
    fn rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, a: u8) {
        let fit = |v: f32, max: usize| (v.round().max(0.0) as usize).min(max);
        let (x0, x1) = (fit(x0, self.w), fit(x1, self.w));
        for y in fit(y0, self.h)..fit(y1, self.h) {
            for v in &mut self.cov[y * self.w + x0.min(x1)..y * self.w + x1] {
                *v = (*v).max(a);
            }
        }
    }

    /// Pedazos de 2 columnas por `rows` filas: un bit cada uno, de a pares desde arriba.
    fn mosaic(&mut self, bits: u32, rows: u32) {
        let (mx, fw) = ((self.w as f32 / 2.0).round(), self.w as f32);
        let h = self.h as f32;
        let edge = |i: u32| (h * i as f32 / rows as f32).round();
        for i in 0..rows * 2 {
            if bits & (1 << i) != 0 {
                let (y0, y1) = (edge(i / 2), edge(i / 2 + 1));
                if i % 2 == 0 { self.rect(0.0, y0, mx, y1, 255) } else { self.rect(mx, y0, fw, y1, 255) }
            }
        }
    }

    fn shape(&mut self, s: &Shape) {
        for (v, c) in self.cov.iter_mut().zip(s.coverage(self.w, self.h)) {
            *v = (*v).max(c);
        }
    }
}

/// Grosor de cada brazo (izquierda, derecha, arriba, abajo): 1 fino, 2 grueso, 3 doble.
fn arms(u: u32) -> Option<[u8; 4]> {
    let i = (u - 0x2500) as usize;
    let t = |s: &[u8]| Some([s[0] - b'0', s[1] - b'0', s[2] - b'0', s[3] - b'0']);
    let one = |l: &str| t(l.as_bytes());
    let pick = |list: &str, k: usize| t(list.as_bytes().get(k * 4..k * 4 + 4)?);
    match i {
        0x00 => one("1100"),
        0x01 => one("2200"),
        0x02 => one("0011"),
        0x03 => one("0022"),
        0x0c..=0x1b => pick("0101020101020202100120011002200201100210012002201010201010202020", i - 0x0c),
        0x1c..=0x23 => pick("01110211012101120122022102120222", i - 0x1c),
        0x24..=0x2b => pick("10112011102110121022202120122022", i - 0x24),
        0x2c..=0x33 => pick("11012101120122011102210212022202", i - 0x2c),
        0x34..=0x3b => pick("11102110121022101120212012202220", i - 0x34),
        0x3c..=0x4b => pick("1111211112112211112111121122212112212112121222212212212212222222", i - 0x3c),
        0x50..=0x5b => pick("330000330301010303033001100330030310013003303010", i - 0x50),
        0x5c..=0x67 => pick("103030300311013303333011103330333301110333033310", i - 0x5c),
        0x68..=0x6c => pick("11303330331111333333", i - 0x68),
        0x74..=0x7f => pick("100000100100000120000020020000021200001221000021", i - 0x74),
        _ => None,
    }
}

fn lines(k: &mut Grid, u: u32, t: f32) -> Option<()> {
    let (w, h) = (k.w as f32, k.h as f32);
    let thin = t.round().max(1.0);
    let thick = (thin * 2.0).max(thin + 1.0);
    let (cx, cy) = ((w / 2.0).floor(), (h / 2.0).floor());
    // El borde de una línea de grosor `g` centrada en `c`.
    let span = |c: f32, g: f32| {
        let a = (c - (g / 2.0).floor()).max(0.0);
        (a, a + g)
    };
    let dashes = match u {
        0x2504..=0x2507 => 3,
        0x2508..=0x250b => 4,
        0x254c..=0x254f => 2,
        _ => 0,
    };
    if dashes > 0 {
        let (heavy, vertical) = (u % 2 == 1, u % 4 >= 2);
        let g = if heavy { thick } else { thin };
        let len = if vertical { h } else { w };
        let gap = (len / dashes as f32 * 0.32).max(1.0);
        for i in 0..dashes {
            let a = len * i as f32 / dashes as f32 + gap / 2.0;
            let b = len * (i + 1) as f32 / dashes as f32 - gap / 2.0;
            if vertical {
                let (x0, x1) = span(cx, g);
                k.rect(x0, a, x1, b, 255);
            } else {
                let (y0, y1) = span(cy, g);
                k.rect(a, y0, b, y1, 255);
            }
        }
        return Some(());
    }
    match u {
        // Esquinas redondeadas.
        0x256d..=0x2570 => {
            let (right, down) = (matches!(u, 0x256d | 0x2570), matches!(u, 0x256d | 0x256e));
            let (x0, x1) = span(cx, thin);
            let (y0, y1) = span(cy, thin);
            let (mx, my) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            // Termina en un píxel entero, uno antes del borde: ahí ya es una línea recta.
            let r = (if right { w - 1.0 - mx } else { mx - 1.0 }).min((h / 2.0).floor() - 1.0).max(1.0);
            let (sx, sy) = (if right { 1.0 } else { -1.0 }, if down { 1.0 } else { -1.0 });
            let mut s = Shape::default();
            s.arc_band((mx + sx * r, my + sy * r), r, thin, (-sx, -sy));
            k.shape(&s);
            if down {
                k.rect(x0, my + r, x1, h, 255)
            } else {
                k.rect(x0, 0.0, x1, my - r, 255)
            }
            if right {
                k.rect(mx + r, y0, w, y1, 255)
            } else {
                k.rect(0.0, y0, mx - r, y1, 255)
            }
            return Some(());
        }
        0x2571..=0x2573 => {
            let mut s = Shape::default();
            if u != 0x2572 {
                s.line((0.0, h), (w, 0.0), thin * 1.2);
            }
            let mut z = Shape::default();
            if u != 0x2571 {
                z.line((0.0, 0.0), (w, h), thin * 1.2);
            }
            k.shape(&s);
            k.shape(&z);
            return Some(());
        }
        _ => {}
    }
    let [l, r, up, dn] = arms(u)?;
    let g = |a: u8| if a == 2 { thick } else { thin };
    // Separación de las dos líneas de una doble.
    let d = thin.max((w / 8.0).round()).max(thin + 1.0);
    // Por cada brazo: hacia dónde va, los de los costados y el de enfrente.
    let mut arm = |a: u8, back: bool, flat: bool, side0: u8, side1: u8, front: u8| {
        if a == 0 {
            return;
        }
        let (c, len, across) = if flat { (cx, w, cy) } else { (cy, h, cx) };
        // Hasta qué distancia del centro llega (positivo: pasa de largo).
        let reach = |near: u8, far: u8| -> f32 {
            if near == 3 {
                -d
            } else if near != 0 || front != 0 {
                0.0
            } else if far == 3 {
                d
            } else {
                0.0
            }
        };
        let wide = g(side0.max(side1).min(2));
        let mut one = |off: f32, end: f32, g: f32| {
            let (a0, a1) = span(across + off, g);
            let pad = if side0 != 0 || side1 != 0 { wide } else { g };
            let (c0, c1) = span(c + if back { end } else { -end }, pad);
            let (b0, b1) = if back { (0.0, c1) } else { (c0, len) };
            if flat { k.rect(b0, a0, b1, a1, 255) } else { k.rect(a0, b0, a1, b1, 255) }
        };
        if a == 3 {
            one(-d, reach(side0, side1), thin);
            one(d, reach(side1, side0), thin);
        } else {
            let end = match (side0, side1) {
                (3, 3) if front == 0 => -d,
                (3, 0) | (0, 3) if front == 0 => d,
                _ => 0.0,
            };
            one(0.0, end, g(a));
        }
    };
    arm(l, true, true, up, dn, r);
    arm(r, false, true, up, dn, l);
    arm(up, true, false, l, r, dn);
    arm(dn, false, false, l, r, up);
    Some(())
}

fn braille(k: &mut Grid, bits: u32) {
    let (w, h) = (k.w as f32, k.h as f32);
    let r = (w / 4.6).min(h / 9.0).max(0.8);
    for (bit, col, row) in [(0, 0, 0), (1, 0, 1), (2, 0, 2), (3, 1, 0), (4, 1, 1), (5, 1, 2), (6, 0, 3), (7, 1, 3)] {
        if bits & (1 << bit) != 0 {
            let mut s = Shape::default();
            s.circle((w * (0.25 + 0.5 * col as f32), h * (0.125 + 0.25 * row as f32)), r);
            k.shape(&s);
        }
    }
}

fn powerline(k: &mut Grid, u: u32, t: f32) {
    let (w, h) = (k.w as f32, k.h as f32);
    let mut s = Shape::default();
    let g = t.max(1.0) * 1.2;
    match u {
        0xe0b0 => s.poly(&[(0.0, 0.0), (w, h / 2.0), (0.0, h)]),
        0xe0b2 => s.poly(&[(w, 0.0), (0.0, h / 2.0), (w, h)]),
        0xe0b1 | 0xe0b3 => {
            let (a, b) = if u == 0xe0b1 { (0.0, w - g * 0.5) } else { (w, g * 0.5) };
            let mut z = Shape::default();
            z.line((a, 0.0), (b, h / 2.0), g);
            k.shape(&z);
            s.line((b, h / 2.0), (a, h), g);
        }
        0xe0b4 => s.ellipse_half((0.0, h / 2.0), (w, h / 2.0), true),
        0xe0b6 => s.ellipse_half((w, h / 2.0), (w, h / 2.0), false),
        0xe0b5 | 0xe0b7 => {
            let right = u == 0xe0b5;
            let c = (if right { 0.0 } else { w }, h / 2.0);
            let mut big = Shape::default();
            big.ellipse_half(c, (w, h / 2.0), right);
            let mut hole = Shape::default();
            hole.ellipse_half(c, (w - g, h / 2.0 - g), right);
            let (a, b) = (big.coverage(k.w, k.h), hole.coverage(k.w, k.h));
            for (v, (a, b)) in k.cov.iter_mut().zip(a.iter().zip(&b)) {
                *v = a.saturating_sub(*b);
            }
            return;
        }
        0xe0b8 => s.poly(&[(0.0, 0.0), (w, h), (0.0, h)]),
        0xe0ba => s.poly(&[(w, 0.0), (w, h), (0.0, h)]),
        0xe0bc => s.poly(&[(0.0, 0.0), (w, 0.0), (0.0, h)]),
        0xe0be => s.poly(&[(0.0, 0.0), (w, 0.0), (w, h)]),
        0xe0b9 | 0xe0bf => s.line((0.0, 0.0), (w, h), g),
        _ => s.line((0.0, h), (w, 0.0), g),
    }
    k.shape(&s);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Los que llegan a un borde lo tocan en el mismo lugar que el de al lado.
    #[test]
    fn las_lineas_encajan() {
        for (w, h, t) in [(9usize, 19usize, 1.0f32), (10, 20, 1.4), (15, 31, 2.0), (22, 47, 3.0)] {
            let cell = |c| draw(c, w, h, t).unwrap();
            let col = |v: &[u8], x: usize| (0..h).map(|y| v[y * w + x]).collect::<Vec<_>>();
            let row = |v: &[u8], y: usize| v[y * w..(y + 1) * w].to_vec();
            for (a, b) in [('─', "┐┘┤┬┴┼╮╯"), ('━', "┓┛┫┳┻╋"), ('═', "╗╝╣╦╩╬╪")]
            {
                let a = cell(a);
                for c in b.chars() {
                    assert_eq!(col(&a, w - 1), col(&cell(c), 0), "{c} {w}x{h}");
                }
            }
            for (a, b) in [('│', "└┘├┤┴┼╰╯"), ('┃', "┗┛┣┫┻╋"), ('║', "╚╝╠╣╩╬╫")]
            {
                let a = cell(a);
                for c in b.chars() {
                    assert_eq!(row(&a, h - 1), row(&cell(c), 0), "{c} {w}x{h}");
                }
            }
        }
    }

    #[test]
    fn todos_dibujan_algo_y_ninguno_igual_a_otro() {
        let mut seen: Vec<(char, Vec<u8>)> = Vec::new();
        let all = (0x2500..0x25a0).chain(0x2801..0x2900).chain(0x1fb00..0x1fb3c).chain(0xe0b0..0xe0c0);
        for c in all.filter_map(char::from_u32) {
            assert!(covers(c));
            let v = draw(c, 16, 33, 1.5).unwrap_or_else(|| panic!("falta {c} {:x}", c as u32));
            assert!(v.iter().any(|a| *a > 60), "{c} {:x} vacío", c as u32);
            if let Some((o, _)) = seen.iter().find(|(_, x)| *x == v) {
                // Las dos diagonales de las puntas son las mismas.
                assert!((c as u32) >= 0xe0bb, "{c} {:x} y {o} {:x} iguales", c as u32, *o as u32);
            }
            seen.push((c, v));
        }
        assert!(draw('a', 8, 16, 1.0).is_none() && !covers('a'));
    }
}
