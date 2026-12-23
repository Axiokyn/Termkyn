//! A screen cell: the character, the colors and the attributes, in 16 bytes.

use std::collections::HashMap;

/// A color: the default one, one of the 256 in the palette or any other.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub struct Color(u32);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColorKind {
    Default,
    Index(u8),
    Rgb(u8, u8, u8),
}

impl Color {
    /// A different number for each color, to compare them.
    pub fn bits(self) -> u32 {
        self.0
    }

    pub const DEFAULT: Color = Color(0);

    pub const fn index(i: u8) -> Color {
        Color(1 << 24 | i as u32)
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color(2 << 24 | (r as u32) << 16 | (g as u32) << 8 | b as u32)
    }

    pub fn kind(self) -> ColorKind {
        let [_, r, g, b] = self.0.to_be_bytes();
        match self.0 >> 24 {
            0 => ColorKind::Default,
            1 => ColorKind::Index(b),
            _ => ColorKind::Rgb(r, g, b),
        }
    }
}

/// Attributes of a cell (bits).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub struct Attr(pub u16);

impl Attr {
    pub const BOLD: u16 = 1;
    pub const DIM: u16 = 1 << 1;
    pub const ITALIC: u16 = 1 << 2;
    pub const BLINK: u16 = 1 << 3;
    pub const REVERSE: u16 = 1 << 4;
    pub const HIDDEN: u16 = 1 << 5;
    pub const STRIKE: u16 = 1 << 6;
    pub const OVERLINE: u16 = 1 << 7;
    /// The character takes this cell and the next one.
    pub const WIDE: u16 = 1 << 8;
    /// The second half of a wide character.
    pub const SPACER: u16 = 1 << 9;
    /// The last column, left empty because the wide one did not fit.
    pub const SKIP: u16 = 1 << 10;
    const UNDER_SHIFT: u16 = 11;
    const UNDER: u16 = 7 << Self::UNDER_SHIFT;
    /// What belongs to the cell and not to the style it is written with.
    pub const CELL: u16 = Self::WIDE | Self::SPACER | Self::SKIP;

    pub fn has(self, bit: u16) -> bool {
        self.0 & bit != 0
    }

    pub fn set(&mut self, bit: u16, on: bool) {
        if on { self.0 |= bit } else { self.0 &= !bit }
    }

    pub fn underline(self) -> Underline {
        match (self.0 & Self::UNDER) >> Self::UNDER_SHIFT {
            0 => Underline::None,
            1 => Underline::Single,
            2 => Underline::Double,
            3 => Underline::Curly,
            4 => Underline::Dotted,
            _ => Underline::Dashed,
        }
    }

    pub fn set_underline(&mut self, u: Underline) {
        self.0 = self.0 & !Self::UNDER | (u as u16) << Self::UNDER_SHIFT;
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Underline {
    None = 0,
    Single = 1,
    Double = 2,
    Curly = 3,
    Dotted = 4,
    Dashed = 5,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Cell {
    /// The character (0: empty) or, with `Cell::CLUSTER`, a composed one from the table.
    pub(crate) ch: u32,
    pub fg: Color,
    pub bg: Color,
    pub attr: Attr,
    /// Link and underline color (0: nothing), in the `Extras` table.
    pub extra: u16,
}

impl Cell {
    /// Mark of composed characters: the rest of the number is their place in the table.
    pub(crate) const CLUSTER: u32 = 1 << 31;

    pub fn set_char(&mut self, c: char) {
        self.ch = c as u32;
    }

    pub fn is_blank(&self) -> bool {
        self.ch == 0 || self.ch == 32
    }

    pub fn is_cluster(&self) -> bool {
        self.ch & Self::CLUSTER != 0
    }

    /// The character, if it is a single one (a space if empty).
    pub fn char(&self) -> Option<char> {
        if self.ch == 0 { Some(' ') } else { char::from_u32(self.ch) }
    }

    /// What identifies the drawing of the cell.
    pub fn raw(&self) -> u32 {
        self.ch
    }
}

/// Composed characters (a letter with its separate accents, an emoji with its variant…). Each
/// one is stored once.
#[derive(Default)]
pub struct Clusters {
    list: Vec<Box<str>>,
    index: HashMap<Box<str>, u32>,
}

/// Limit of distinct composed characters: more than that is a binary file, not text.
const MAX_CLUSTERS: usize = 1 << 18;
/// How many bytes one can take.
const MAX_CLUSTER_LEN: usize = 64;

impl Clusters {
    pub fn get(&self, cell: &Cell) -> &str {
        self.list.get((cell.ch & !Cell::CLUSTER) as usize).map_or(" ", |s| s)
    }

    /// Adds `c` to the character of the cell.
    pub fn append(&mut self, cell: &mut Cell, c: char) {
        let mut s = String::new();
        self.push_to(cell, &mut s);
        if s.len() + c.len_utf8() > MAX_CLUSTER_LEN {
            return;
        }
        s.push(c);
        let id = match self.index.get(s.as_str()) {
            Some(&id) => id,
            None if self.list.len() < MAX_CLUSTERS => {
                let id = self.list.len() as u32;
                let s: Box<str> = s.into();
                self.list.push(s.clone());
                self.index.insert(s, id);
                id
            }
            None => return,
        };
        cell.ch = Cell::CLUSTER | id;
    }

    /// Appends the text of the cell to `out` (a space if empty).
    pub fn push_to(&self, cell: &Cell, out: &mut String) {
        if cell.is_cluster() {
            out.push_str(self.get(cell));
        } else {
            out.push(cell.char().unwrap_or('\u{fffd}'));
        }
    }
}

/// What very few cells have: a link, or an underline of another color.
#[derive(Clone, PartialEq, Eq, Hash, Default, Debug)]
pub struct Extra {
    pub underline: Color,
    /// The address, and the mark the program uses to group the parts of one link.
    pub link: Option<(std::rc::Rc<str>, std::rc::Rc<str>)>,
}

#[derive(Default)]
pub struct Extras {
    list: Vec<Option<Extra>>,
    index: HashMap<Extra, u16>,
    free: Vec<u16>,
}

impl Extras {
    pub fn get(&self, id: u16) -> Option<&Extra> {
        self.list.get(usize::from(id).checked_sub(1)?)?.as_ref()
    }

    /// The number of `e`; `None` if there is no more room (`keep_only` has to be called).
    pub fn intern(&mut self, e: &Extra) -> Option<u16> {
        if *e == Extra::default() {
            return Some(0);
        }
        if let Some(&id) = self.index.get(e) {
            return Some(id);
        }
        let id = match self.free.pop() {
            Some(id) => id,
            None if self.list.len() < usize::from(u16::MAX) => {
                self.list.push(None);
                self.list.len() as u16
            }
            None => return None,
        };
        self.list[usize::from(id) - 1] = Some(e.clone());
        self.index.insert(e.clone(), id);
        Some(id)
    }

    /// Drops the ones not in use.
    pub fn keep_only(&mut self, used: impl Iterator<Item = u16>) {
        let mut mark = vec![false; self.list.len() + 1];
        for id in used {
            if let Some(m) = mark.get_mut(usize::from(id)) {
                *m = true;
            }
        }
        for (i, slot) in self.list.iter_mut().enumerate() {
            if !mark[i + 1]
                && let Some(e) = slot.take()
            {
                self.index.remove(&e);
                self.free.push((i + 1) as u16);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_and_colors() {
        assert_eq!(size_of::<Cell>(), 16);
        assert_eq!(Color::index(200).kind(), ColorKind::Index(200));
        assert_eq!(Color::rgb(1, 2, 3).kind(), ColorKind::Rgb(1, 2, 3));
        assert_eq!(Color::DEFAULT.kind(), ColorKind::Default);
        let mut a = Attr(Attr::BOLD | Attr::WIDE);
        a.set_underline(Underline::Curly);
        assert_eq!((a.underline(), a.has(Attr::BOLD), a.has(Attr::SKIP)), (Underline::Curly, true, false));
        a.set_underline(Underline::None);
        assert_eq!(a.0, Attr::BOLD | Attr::WIDE);
    }

    #[test]
    fn extras_are_recycled() {
        let mut x = Extras::default();
        let mk = |i: u8| Extra { underline: Color::index(i), link: None };
        let ids: Vec<u16> = (0..5).filter_map(|i| x.intern(&mk(i))).collect();
        assert_eq!(ids, [1, 2, 3, 4, 5]);
        assert_eq!(x.intern(&mk(2)), Some(3));
        x.keep_only([2, 4].into_iter());
        assert!(x.get(1).is_none() && x.get(2).is_some());
        assert!([1, 3, 5].contains(&x.intern(&mk(9)).unwrap()));
        assert_eq!(x.intern(&Extra::default()), Some(0));
    }
}
