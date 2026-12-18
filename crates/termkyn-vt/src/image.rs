//! Imágenes adentro de la terminal: el formato Sixel y los datos que comparten los tres
//! protocolos (Sixel, Kitty e iTerm2).

use std::rc::Rc;

/// Una imagen ya decodificada: RGBA sin multiplicar.
#[derive(Debug, PartialEq)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

/// Una imagen puesta en la pantalla. Su esquina está en la línea que la guarda.
#[derive(Clone, Debug)]
pub struct Placement {
    pub image: Rc<Image>,
    /// Números que le puso el programa (Kitty), para borrarla después.
    pub id: u32,
    pub pid: u32,
    /// Identidad propia: para no volver a convertirla en cada cuadro.
    pub key: u64,
    pub col: u16,
    /// Tamaño en celdas.
    pub cols: u16,
    pub rows: u16,
    /// Corrimiento dentro de la primera celda, y tamaño en píxeles (0: el de las celdas).
    pub dx: u16,
    pub dy: u16,
    pub px: (u32, u32),
    /// Qué parte de la imagen se ve (x, y, ancho, alto).
    pub src: (u32, u32, u32, u32),
    /// Debajo del texto si es negativo.
    pub z: i32,
}

/// Lado máximo de una imagen.
pub const MAX_SIDE: u32 = 10_000;
const MAX_PIXELS: usize = 100_000_000;

fn percent(v: u16) -> u8 {
    (u32::from(v.min(100)) * 255 / 100) as u8
}

/// Matiz de Sixel (0 es azul), claridad y saturación.
fn hls(h: u16, l: u16, s: u16) -> [u8; 3] {
    let h = (f32::from(h) + 240.0) % 360.0;
    let (l, s) = (f32::from(l.min(100)) / 100.0, f32::from(s.min(100)) / 100.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [r, g, b].map(|v| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8)
}

/// Los 16 colores con que arranca Sixel.
const BASE: [[u8; 3]; 16] = [
    [0, 0, 0],
    [51, 51, 204],
    [204, 33, 33],
    [51, 204, 51],
    [204, 51, 204],
    [51, 204, 204],
    [204, 204, 51],
    [135, 135, 135],
    [66, 66, 66],
    [84, 84, 153],
    [153, 66, 66],
    [84, 153, 84],
    [153, 84, 153],
    [84, 153, 153],
    [153, 153, 84],
    [204, 204, 204],
];

/// Decodifica una imagen Sixel. `clear` deja transparente lo que no se pinta.
pub fn sixel(data: &[u8], clear: bool, bg: [u8; 3]) -> Option<Image> {
    let mut pal: Vec<[u8; 3]> = BASE.to_vec();
    pal.resize(256, [0, 0, 0]);
    let mut color = 0usize;
    // Primero se arma por columnas que crecen: el tamaño no siempre viene.
    let (mut x, mut band, mut w, mut h) = (0usize, 0usize, 0usize, 0usize);
    let mut rows: Vec<Vec<u32>> = Vec::new();
    let mut i = 0;
    let nums = |i: &mut usize| {
        let mut v: Vec<u16> = Vec::new();
        let mut cur: Option<u32> = None;
        while let Some(&b) = data.get(*i) {
            match b {
                b'0'..=b'9' => cur = Some((cur.unwrap_or(0) * 10 + u32::from(b - b'0')).min(65535)),
                b';' => v.push(cur.take().unwrap_or(0) as u16),
                _ => break,
            }
            *i += 1;
        }
        v.push(cur.unwrap_or(0) as u16);
        v
    };
    while let Some(&b) = data.get(i) {
        i += 1;
        let mut draw = |bits: u8, n: usize, x: &mut usize| {
            let n = n.min(MAX_SIDE as usize - (*x).min(MAX_SIDE as usize));
            if bits != 0 && band * 6 < MAX_SIDE as usize {
                let [r, g, b] = pal[color];
                let v = u32::from_be_bytes([255, r, g, b]);
                for k in 0..6 {
                    if bits & (1 << k) == 0 {
                        continue;
                    }
                    let y = band * 6 + k;
                    if rows.len() <= y {
                        rows.resize(y + 1, Vec::new());
                    }
                    let row = &mut rows[y];
                    if row.len() < *x + n {
                        row.resize(*x + n, 0);
                    }
                    row[*x..*x + n].fill(v);
                    h = h.max(y + 1);
                }
            }
            *x += n;
            w = w.max(*x);
        };
        match b {
            b'?'..=b'~' => draw(b - b'?', 1, &mut x),
            b'!' => {
                let n = usize::from(nums(&mut i)[0].max(1));
                if let Some(&s @ b'?'..=b'~') = data.get(i) {
                    i += 1;
                    draw(s - b'?', n, &mut x);
                }
            }
            b'#' => {
                let v = nums(&mut i);
                color = usize::from(v[0]) % pal.len();
                if let [_, kind, a, b, c, ..] = v[..] {
                    pal[color] = if kind == 1 { hls(a, b, c) } else { [percent(a), percent(b), percent(c)] };
                }
            }
            b'$' => x = 0,
            b'-' => {
                x = 0;
                band += 1;
            }
            b'"' => {
                let v = nums(&mut i);
                if let [_, _, pw, ph, ..] = v[..] {
                    w = w.max(usize::from(pw).min(MAX_SIDE as usize));
                    h = h.max(usize::from(ph).min(MAX_SIDE as usize));
                }
            }
            _ => {}
        }
        if w * h > MAX_PIXELS {
            return None;
        }
    }
    if w == 0 || h == 0 {
        return None;
    }
    let mut rgba = Vec::with_capacity(w * h * 4);
    let back = if clear { [0; 4] } else { [bg[0], bg[1], bg[2], 255] };
    for y in 0..h {
        let row = rows.get(y).map_or(&[][..], |r| r);
        for x in 0..w {
            match row.get(x) {
                Some(&v) if v != 0 => {
                    let [a, r, g, b] = v.to_be_bytes();
                    rgba.extend_from_slice(&[r, g, b, a]);
                }
                _ => rgba.extend_from_slice(&back),
            }
        }
    }
    Some(Image { w: w as u32, h: h as u32, rgba })
}

/// Base64, con o sin relleno, salteando lo que no corresponde.
pub fn base64(d: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(d.len() / 4 * 3);
    let (mut acc, mut n) = (0u32, 0);
    for &b in d {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        };
        acc = acc << 6 | u32::from(v);
        n += 1;
        if n == 4 {
            out.extend_from_slice(&acc.to_be_bytes()[1..]);
            (acc, n) = (0, 0);
        }
    }
    match n {
        2 => out.push((acc >> 4) as u8),
        3 => out.extend_from_slice(&((acc >> 2) as u16).to_be_bytes()),
        _ => {}
    }
    out
}

pub fn to_base64(d: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(d.len().div_ceil(3) * 4);
    for c in d.chunks(3) {
        let v = u32::from(c[0]) << 16
            | u32::from(c.get(1).copied().unwrap_or(0)) << 8
            | u32::from(c.get(2).copied().unwrap_or(0));
        for k in 0..4 {
            if k <= c.len() {
                s.push(T[(v >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_ida_y_vuelta() {
        for s in ["", "a", "ab", "abc", "abcd", "ñandú 😀"] {
            assert_eq!(base64(to_base64(s.as_bytes()).as_bytes()), s.as_bytes());
        }
        assert_eq!(to_base64(b"hola"), "aG9sYQ==");
        assert_eq!(base64(b"aG9s\nYQ"), b"hola");
    }

    #[test]
    fn sixel_simple() {
        // Dos columnas rojas enteras (6 px de alto) y una vacía.
        let im = sixel(b"#1;2;100;0;0#1!2~?", true, [0; 3]).unwrap();
        assert_eq!((im.w, im.h), (3, 6));
        assert_eq!(im.rgba[..4], [255, 0, 0, 255]);
        assert_eq!(im.rgba[8..12], [0, 0, 0, 0]);
        // El tamaño declarado y el salto de banda.
        let im = sixel(b"\"1;1;4;9#2~-~", false, [9, 8, 7]).unwrap();
        assert_eq!((im.w, im.h), (4, 12));
        assert_eq!(im.rgba[4..8], [9, 8, 7, 255]);
        assert!(sixel(b"", true, [0; 3]).is_none());
    }
}
