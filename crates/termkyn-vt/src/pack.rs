//! The lines of the history, packed. Nearly all of them are plain text, which takes one byte per
//! character this way instead of the 16 of a cell.

use crate::cell::{Attr, Cell, Color, ColorKind};
use crate::grid::{Images, Row};

/// A line as a list of runs: cells in a row with the same style. Each run is a byte that says what
/// it carries (`FG`…), the colors and the rest of the style if it is not the default one, how many
/// cells there are and their characters.
#[derive(Default)]
pub(crate) struct Packed {
    pub seq: u64,
    pub prompt: u32,
    pub output: u32,
    pub images: Images,
    pub data: Box<[u8]>,
    /// How many cells it has, without the trailing empty ones.
    pub len: u32,
    pub wrapped: bool,
}

/// Bits of the first byte of a run. A color takes two: 0 is the default one, 1 one of the palette
/// (one byte) and 2 any other (three bytes).
const BG_SHIFT: u8 = 2;
const COLOR: u8 = 3;
const ATTR: u8 = 1 << 4;
const EXTRA: u8 = 1 << 5;
/// All the characters are ASCII: one byte each, as they are.
const PLAIN: u8 = 1 << 6;

/// First byte of a character that is not ASCII. Below `LONG`, its low six bits and the next byte
/// are the character; from there on, three more bytes, with the bits that belong to the cell (wide,
/// second half…) in the low part.
const TWO: u8 = 0x80;
const LONG: u8 = 0xc0;
const CLUSTER_BIT: u8 = 1 << 3;
/// The second half of a wide character, as they always are.
const HALF: u8 = 0xff;
/// Where the bits of `Attr::CELL` start.
const CELL_SHIFT: u32 = Attr::CELL.trailing_zeros();

impl Packed {
    /// `buf` is only to work with: it saves asking for memory for each line.
    pub fn new(r: &Row, images: Images, buf: &mut Vec<u8>) -> Packed {
        let cells = &r.cells[..r.occupied()];
        buf.clear();
        let mut rest = cells;
        while !rest.is_empty() {
            let (run, more) = rest.split_at(same_style(rest));
            put_run(run, buf);
            rest = more;
        }
        Packed {
            seq: r.seq,
            prompt: r.prompt,
            output: r.output,
            images,
            data: buf.as_slice().into(),
            len: cells.len() as u32,
            wrapped: r.wrapped,
        }
    }

    /// The same, for a line that is no longer needed.
    pub fn of(mut r: Row, buf: &mut Vec<u8>) -> Packed {
        let images = r.images.take();
        Packed::new(&r, images, buf)
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0 && self.images.is_none() && self.prompt == 0 && self.output == 0
    }

    pub fn cells(&self) -> Vec<Cell> {
        let mut out = Vec::with_capacity(self.len as usize);
        let mut r = Reader(&self.data);
        while !r.0.is_empty() {
            let head = r.byte();
            let (fg, bg) = (r.color(head & COLOR), r.color(head >> BG_SHIFT & COLOR));
            let attr = Attr(if head & ATTR != 0 { r.two() } else { 0 });
            let extra = if head & EXTRA != 0 { r.two() } else { 0 };
            let n = r.count();
            let style = Cell { ch: 0, fg, bg, attr, extra };
            if head & PLAIN != 0 {
                out.extend(r.take(n).iter().map(|b| Cell { ch: u32::from(*b), ..style }));
            } else {
                out.extend((0..n).map(|_| r.cell(style)));
            }
        }
        out
    }

    /// The line as it was. The images are shared, not copied.
    pub fn row(&self) -> Row {
        Row { images: self.images.clone(), ..self.bare() }
    }

    /// The line as it was, to take it out of here.
    pub fn into_row(mut self) -> Row {
        Row { images: self.images.take(), ..self.bare() }
    }

    fn bare(&self) -> Row {
        let Packed { seq, prompt, output, wrapped, .. } = *self;
        Row { cells: self.cells(), seq, prompt, output, wrapped, images: None }
    }
}

/// How many cells have the style of the first one. In blocks: the processor looks at each one all at
/// once.
fn same_style(cells: &[Cell]) -> usize {
    let Some(a) = cells.first() else { return 0 };
    // As a single number, which is how the processor reads them best.
    let both = |c: &Cell| u32::from(c.attr.0) | u32::from(c.extra) << 16;
    // What is different: zero if nothing is.
    let other =
        |b: &Cell| a.fg.bits() ^ b.fg.bits() | a.bg.bits() ^ b.bg.bits() | (both(a) ^ both(b)) & !u32::from(Attr::CELL);
    let whole = cells.as_chunks::<8>().0.iter().take_while(|c| c.iter().fold(0, |all, b| all | other(b)) == 0);
    let n = whole.count() * 8;
    n + cells[n..].iter().position(|b| other(b) != 0).unwrap_or(cells.len() - n)
}

fn put_run(run: &[Cell], buf: &mut Vec<u8>) {
    let Some(first) = run.first() else { return };
    let (ch, own) = run.iter().fold((0, 0), |(ch, own), c| (ch | c.ch, own | c.attr.0));
    let plain = ch < 0x80 && own & Attr::CELL == 0;
    let attr = first.attr.0 & !Attr::CELL;
    let kind = |c: Color| match c.kind() {
        ColorKind::Default => 0,
        ColorKind::Index(_) => 1,
        ColorKind::Rgb(..) => 2,
    };
    let mut head = kind(first.fg) | kind(first.bg) << BG_SHIFT;
    for (bit, on) in [(ATTR, attr != 0), (EXTRA, first.extra != 0), (PLAIN, plain)] {
        if on {
            head |= bit;
        }
    }
    buf.push(head);
    for c in [first.fg, first.bg] {
        match c.kind() {
            ColorKind::Default => {}
            ColorKind::Index(i) => buf.push(i),
            ColorKind::Rgb(r, g, b) => buf.extend([r, g, b]),
        }
    }
    for v in [attr, first.extra] {
        if v != 0 {
            buf.extend(v.to_le_bytes());
        }
    }
    let mut n = run.len();
    while n >= 0x80 {
        buf.push(n as u8 | 0x80);
        n >>= 7;
    }
    buf.push(n as u8);
    if plain {
        buf.extend(run.iter().map(|c| c.ch as u8));
        return;
    }
    for c in run {
        let own = c.attr.0 & Attr::CELL;
        match c.ch {
            0 if own == Attr::SPACER => buf.push(HALF),
            ch @ 0..0x80 if own == 0 => buf.push(ch as u8),
            ch @ 0x80..0x4000 if own == 0 => buf.extend([TWO | (ch >> 8) as u8, ch as u8]),
            ch => {
                let cluster = if c.is_cluster() { CLUSTER_BIT } else { 0 };
                let [a, b, d, _] = ch.to_le_bytes();
                buf.extend([LONG | cluster | (own >> CELL_SHIFT) as u8, a, b, d]);
            }
        }
    }
}

/// Reads what `put_run` wrote. If something were missing, it reads zeros.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn byte(&mut self) -> u8 {
        let Some((b, rest)) = self.0.split_first() else { return 0 };
        self.0 = rest;
        *b
    }

    fn take(&mut self, n: usize) -> &'a [u8] {
        let (a, rest) = self.0.split_at(n.min(self.0.len()));
        self.0 = rest;
        a
    }

    fn two(&mut self) -> u16 {
        u16::from_le_bytes([self.byte(), self.byte()])
    }

    fn color(&mut self, kind: u8) -> Color {
        match kind {
            0 => Color::DEFAULT,
            1 => Color::index(self.byte()),
            _ => Color::rgb(self.byte(), self.byte(), self.byte()),
        }
    }

    fn count(&mut self) -> usize {
        let (mut n, mut shift) = (0, 0);
        loop {
            let b = self.byte();
            n |= usize::from(b & 0x7f) << shift;
            shift += 7;
            if b < 0x80 || shift > 28 {
                return n;
            }
        }
    }

    fn cell(&mut self, style: Cell) -> Cell {
        let (ch, own) = match self.byte() {
            HALF => (0, Attr::SPACER),
            b @ 0..TWO => (u32::from(b), 0),
            b @ TWO..LONG => (u32::from(b & 0x3f) << 8 | u32::from(self.byte()), 0),
            b => {
                let ch = u32::from_le_bytes([self.byte(), self.byte(), self.byte(), 0]);
                let cluster = u32::from(b & CLUSTER_BIT != 0) * Cell::CLUSTER;
                (ch | cluster, u16::from(b & 7) << CELL_SHIFT)
            }
        };
        Cell { ch, attr: Attr(style.attr.0 | own), ..style }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn there_and_back(cells: &[Cell]) -> usize {
        let r = Row { cells: cells.to_vec(), seq: 7, prompt: 3, output: 4, wrapped: true, images: None };
        let p = Packed::new(&r, None, &mut Vec::new());
        let back = p.row();
        assert_eq!(back.cells, cells[..r.occupied()]);
        assert_eq!(p.len as usize, r.occupied());
        assert_eq!((back.seq, back.prompt, back.output, back.wrapped), (7, 3, 4, true));
        p.data.len()
    }

    fn text(s: &str) -> Vec<Cell> {
        s.chars().map(|c| Cell { ch: c.into(), ..Cell::default() }).collect()
    }

    /// Whatever the cells are, they come back just as they were.
    #[test]
    fn any_line_comes_back() {
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = |n: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 32) as u32 % n
        };
        let chars = [0, 32, 0x7f, 0x80, 0xff, 0x100, 0x3fff, 0x4000, 0xffff, 0x1_0000, 0x10_ffff];
        let colors = [Color::DEFAULT, Color::index(0), Color::index(255), Color::rgb(0, 0, 0), Color::rgb(1, 2, 255)];
        for _ in 0..4000 {
            let (mut cells, mut style) = (Vec::new(), Cell::default());
            for _ in 0..next(300) {
                // The style lasts for a while, as in real lines.
                match next(12) {
                    0 => style.fg = colors[next(5) as usize],
                    1 => style.bg = colors[next(5) as usize],
                    2 => style.attr = Attr(next(1 << 16) as u16 & !Attr::CELL),
                    3 => style.extra = [0, 1, 255, 256, u16::MAX][next(5) as usize],
                    _ => {}
                }
                let ch = match next(6) {
                    0 => chars[next(11) as usize],
                    1 => next(0x11_0000),
                    2 => Cell::CLUSTER | next(1 << 18),
                    _ => 33 + next(94),
                };
                let own = if next(4) == 0 { (next(8) as u16) << CELL_SHIFT } else { 0 };
                cells.push(Cell { ch, attr: Attr(style.attr.0 | own), ..style });
            }
            there_and_back(&cells);
        }
    }

    #[test]
    fn plain_text_takes_a_byte_per_letter() {
        assert_eq!(there_and_back(&text("total 48")), 2 + 8);
        assert_eq!(there_and_back(&text(&"x".repeat(200))), 3 + 200);
        assert_eq!(there_and_back(&[Cell::default(); 80]), 0, "the empty part is not stored");
        // Empty cells before something are not the same as spaces.
        let mut c = text("a  b");
        c[1] = Cell::default();
        assert_eq!(there_and_back(&c), 2 + 4);
        // A wide character: itself and its second half.
        let mut c = text("漢ñ─");
        c[0].attr = Attr(Attr::WIDE);
        c.insert(1, Cell { attr: Attr(Attr::SPACER), ..Cell::default() });
        assert_eq!(there_and_back(&c), 2 + 4 + 1 + 2 + 2);
        assert!(size_of::<Packed>() <= 56, "{}", size_of::<Packed>());
    }
}
