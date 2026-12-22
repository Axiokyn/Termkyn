//! A row to type in: in the search, the palette and the names.

use crate::geom::Rect;
use crate::gfx::{HAlign, Painter};
use crate::text::Weight;
use crate::theme::Palette;
use crate::ui::{Key, Typed, note_control};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    pub text: String,
    /// Where the cursor is, in bytes.
    at: usize,
    /// Everything selected: the first thing typed replaces it.
    all: bool,
}

impl Field {
    pub fn new(text: &str) -> Field {
        Field { text: text.into(), at: text.len(), all: !text.is_empty() }
    }

    /// Applies what was typed. Returns whether the text changed.
    pub fn edit(&mut self, typed: &[Typed]) -> bool {
        let before = self.text.clone();
        for t in typed {
            match t {
                Typed::Char(c) if c.is_control() => {}
                Typed::Char(c) => {
                    self.clear_chosen();
                    self.text.insert(self.at, *c);
                    self.at += c.len_utf8();
                }
                Typed::Key(k) => self.key(*k),
            }
        }
        self.text != before
    }

    fn clear_chosen(&mut self) -> bool {
        let was = std::mem::take(&mut self.all);
        if was {
            self.text.clear();
            self.at = 0;
        }
        was
    }

    fn prev(&self) -> usize {
        self.text[..self.at].char_indices().next_back().map_or(0, |(i, _)| i)
    }

    fn next(&self) -> usize {
        self.text[self.at..].chars().next().map_or(self.at, |c| self.at + c.len_utf8())
    }

    fn key(&mut self, k: Key) {
        match k {
            Key::Backspace => {
                if !self.clear_chosen() && self.at > 0 {
                    let p = self.prev();
                    self.text.remove(p);
                    self.at = p;
                }
            }
            Key::WordBackspace => {
                if !self.clear_chosen() {
                    let head = self.text[..self.at].trim_end();
                    let cut = head.rfind(char::is_whitespace).map_or(0, |i| i + 1);
                    self.text.replace_range(cut..self.at, "");
                    self.at = cut;
                }
            }
            Key::Delete => {
                if !self.clear_chosen() && self.at < self.text.len() {
                    self.text.remove(self.at);
                }
            }
            Key::Left => self.at = if std::mem::take(&mut self.all) { 0 } else { self.prev() },
            Key::Right => self.at = if std::mem::take(&mut self.all) { self.text.len() } else { self.next() },
            Key::Home => (self.at, self.all) = (0, false),
            Key::End => (self.at, self.all) = (self.text.len(), false),
            _ => {}
        }
    }

    /// Draws the text (or `hint` if it is empty) with its cursor, shifted so it is always in view.
    pub fn draw(&self, p: &mut Painter, pal: &Palette, r: Rect, size: f32, hint: &str, caret: bool) {
        note_control("field", hint, r, true);
        let clip = p.clip();
        p.set_clip(Some(clip.and_then(|c| c.intersect(&r)).unwrap_or(r)));
        let head = p.measure(&self.text[..self.at], size, Weight::Regular);
        let shift = (head - r.w + 4.0).max(0.0);
        if self.text.is_empty() {
            p.set_clip(clip);
            p.text_in(hint, r, size, Weight::Regular, pal.fg_dim, HAlign::Left);
        } else {
            let h = p.line_h(size);
            let w = p.measure(&self.text, size, Weight::Regular);
            if self.all {
                p.fill_rrect(
                    Rect::new(r.x - 2.0, r.cy() - h * 0.5 - 1.0, w + 4.0, h + 2.0),
                    4.0,
                    pal.accent.with_alpha(0.35),
                );
            }
            p.text(&self.text, r.x - shift, r.cy() - h * 0.5, size, Weight::Regular, pal.fg);
            p.set_clip(clip);
        }
        if caret && !self.all {
            p.fill_rect(Rect::new((r.x + head - shift).round(), r.cy() - size * 0.65, 1.5, size * 1.3), pal.accent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_and_delete() {
        let keys = |s: &str| s.chars().map(Typed::Char).collect::<Vec<_>>();
        let k = |k| [Typed::Key(k)];
        let mut f = Field::new("old");
        assert!(f.edit(&keys("née Smith")));
        assert_eq!(f.text, "née Smith");
        f.edit(&k(Key::WordBackspace));
        f.edit(&k(Key::Backspace));
        f.edit(&k(Key::Backspace));
        assert_eq!(f.text, "né");
        f.edit(&k(Key::Left));
        f.edit(&keys("x"));
        f.edit(&k(Key::Delete));
        assert_eq!(f.text, "nx");
        f.edit(&k(Key::Home));
        assert!(!f.edit(&k(Key::Backspace)));
    }
}
