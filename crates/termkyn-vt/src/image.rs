//! Images inside the terminal: the Sixel format and the data shared by the three
//! protocols (Sixel, Kitty and iTerm2).

use std::rc::Rc;

/// An already decoded image: non-premultiplied RGBA.
#[derive(Debug, PartialEq)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    /// It is as the window has its own points: premultiplied BGRA.
    pub ready: bool,
    data: Data,
}

#[derive(Debug, PartialEq)]
enum Data {
    Whole(Box<[u8]>),
    /// When most of it is transparent, only the rest: for each row (`rows` says where it starts), how
    /// many points to skip, how many come next and those.
    Bits {
        rows: Box<[u32]>,
        data: Box<[u8]>,
    },
}

/// Fewer transparent points than these in a row are not worth skipping.
const GAP: usize = 4;

impl Image {
    pub fn new(w: u32, h: u32, rgba: Vec<u8>) -> Image {
        let points = rgba.as_chunks::<4>().0;
        let solid = points.iter().filter(|p| p[3] != 0).count();
        let packs = solid * 3 < points.len() && w > 0 && w <= u32::from(u16::MAX);
        let data = if packs { pack(points, w as usize) } else { Data::Whole(rgba.into_boxed_slice()) };
        Image { w, h, ready: false, data }
    }

    /// One that the app draws itself, with nothing left to convert.
    pub fn ready(w: u32, h: u32, bgra: Vec<u8>) -> Image {
        Image { ready: true, ..Image::new(w, h, bgra) }
    }

    /// The memory it takes up.
    pub fn bytes(&self) -> usize {
        match &self.data {
            Data::Whole(d) => d.len(),
            Data::Bits { rows, data } => rows.len() * 4 + data.len(),
        }
    }

    /// The points of a row, all of them (none if it is outside). `buf` is where they are put together if
    /// they were not.
    pub fn row<'a>(&'a self, y: u32, buf: &'a mut Vec<u8>) -> &'a [u8] {
        let (y, n) = (y as usize, self.w as usize * 4);
        match &self.data {
            Data::Whole(d) => d.get(y * n..(y + 1) * n).unwrap_or_default(),
            Data::Bits { rows, data } => {
                let (Some(from), Some(to)) = (rows.get(y), rows.get(y + 1)) else { return &[] };
                buf.clear();
                buf.resize(n, 0);
                let mut d = &data[*from as usize..*to as usize];
                let mut x = 0;
                while let Some(([a, b, c, e], rest)) = d.split_first_chunk::<4>() {
                    x += usize::from(u16::from_le_bytes([*a, *b])) * 4;
                    let (now, rest) = rest.split_at(usize::from(u16::from_le_bytes([*c, *e])) * 4);
                    buf[x..x + now.len()].copy_from_slice(now);
                    (x, d) = (x + now.len(), rest);
                }
                buf
            }
        }
    }
}

fn pack(points: &[[u8; 4]], w: usize) -> Data {
    let (mut rows, mut data) = (vec![0], Vec::new());
    for r in points.chunks_exact(w) {
        let mut x = 0;
        while let Some(skip) = r[x..].iter().position(|p| p[3] != 0) {
            let from = x + skip;
            let mut to = from;
            // Up to the next gap that is worth it.
            while let Some(n) = r[to..].iter().take(GAP).position(|p| p[3] != 0) {
                to += n + 1;
            }
            data.extend_from_slice(&(skip as u16).to_le_bytes());
            data.extend_from_slice(&((to - from) as u16).to_le_bytes());
            data.extend_from_slice(r[from..to].as_flattened());
            x = to;
        }
        rows.push(data.len() as u32);
    }
    Data::Bits { rows: rows.into_boxed_slice(), data: data.into_boxed_slice() }
}

/// An image placed on the screen. Its corner is on the line that stores it.
#[derive(Clone, Debug)]
pub struct Placement {
    pub image: Rc<Image>,
    /// Numbers the program gave it (Kitty), to delete it later.
    pub id: u32,
    pub pid: u32,
    /// Its own identity: to avoid converting it again on every frame.
    pub key: u64,
    pub col: u16,
    /// Size in cells.
    pub cols: u16,
    pub rows: u16,
    /// Offset within the first cell, and size in pixels (0: that of the cells).
    pub dx: u16,
    pub dy: u16,
    pub px: (u32, u32),
    /// Which part of the image is visible (x, y, width, height).
    pub src: (u32, u32, u32, u32),
    /// Below the text if negative.
    pub z: i32,
}

/// Maximum side of an image.
pub const MAX_SIDE: u32 = 10_000;
const MAX_PIXELS: usize = 100_000_000;

fn percent(v: u16) -> u8 {
    (u32::from(v.min(100)) * 255 / 100) as u8
}

/// Sixel hue (0 is blue), lightness and saturation.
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

/// The 16 colors Sixel starts with.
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

/// Decodes a Sixel image. `clear` leaves whatever is not painted transparent.
pub fn sixel(data: &[u8], clear: bool, bg: [u8; 3]) -> Option<Image> {
    let mut pal: Vec<[u8; 3]> = BASE.to_vec();
    pal.resize(256, [0, 0, 0]);
    let mut color = 0usize;
    // First it is built from columns that grow: the size is not always given.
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
    Some(Image::new(w as u32, h as u32, rgba))
}

/// Base64, with or without padding, skipping whatever does not belong.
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
    fn base64_round_trip() {
        for s in ["", "a", "ab", "abc", "abcd", "naïve 😀"] {
            assert_eq!(base64(to_base64(s.as_bytes()).as_bytes()), s.as_bytes());
        }
        assert_eq!(to_base64(b"text"), "dGV4dA==");
        assert_eq!(base64(b"dGV4\ndA"), b"text");
    }

    /// With holes or without, it is the same image; and one that is nearly empty takes up little.
    #[test]
    fn transparent_ones_take_up_less() {
        let mut n = 1u32;
        let mut dice = |max: u32| {
            n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (n >> 8) % max
        };
        let mut packed = 0;
        for _ in 0..300 {
            let (w, h, rare) = (1 + dice(40), 1 + dice(12), 1 + dice(12));
            let mut on = false;
            let rgba: Vec<[u8; 4]> = (0..w * h)
                .map(|_| {
                    on = if dice(4) == 0 { dice(rare) == 0 } else { on };
                    if on { [dice(256) as u8, 7, 9, 1 + dice(255) as u8] } else { [0; 4] }
                })
                .collect();
            let im = Image::new(w, h, rgba.as_flattened().to_vec());
            packed += usize::from(matches!(im.data, Data::Bits { .. }));
            let mut buf = Vec::new();
            for (y, r) in rgba.chunks(w as usize).enumerate() {
                assert_eq!(im.row(y as u32, &mut buf), r.as_flattened());
            }
            assert!(im.row(h, &mut buf).is_empty());
        }
        assert!((50..290).contains(&packed), "{packed}");
        let mut one = vec![0; 400 * 300 * 4];
        one[4 * 5000 + 3] = 255;
        assert!(Image::new(400, 300, one).bytes() < 1300);
    }

    #[test]
    fn simple_sixel() {
        // Two full red columns (6 px high) and an empty one.
        let im = sixel(b"#1;2;100;0;0#1!2~?", true, [0; 3]).unwrap();
        assert_eq!((im.w, im.h), (3, 6));
        let row = |im: &Image| im.row(0, &mut Vec::new()).to_vec();
        assert_eq!(row(&im)[..4], [255, 0, 0, 255]);
        assert_eq!(row(&im)[8..12], [0, 0, 0, 0]);
        // The declared size and the band break.
        let im = sixel(b"\"1;1;4;9#2~-~", false, [9, 8, 7]).unwrap();
        assert_eq!((im.w, im.h), (4, 12));
        assert_eq!(row(&im)[4..8], [9, 8, 7, 255]);
        assert!(sixel(b"", true, [0; 3]).is_none());
    }
}
