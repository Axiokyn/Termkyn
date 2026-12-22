//! The palette: a single place to search actions, tabs, commands already used and connections.

use crate::anim::ease_out_cubic;
use crate::field::Field;
use crate::geom::Rect;
use crate::gfx::{HAlign, Painter};
use crate::i18n::tr;
use crate::menu::{Pick, panel};
use crate::text::Weight;
use crate::theme::Palette;
use crate::ui::{Input, Key, note_control};

#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    Pick(Pick),
    Tab(u64),
    /// Type this command (without running it).
    Type(String),
    /// Open a tab with this program.
    Run(Vec<String>),
}

#[derive(Clone, Debug)]
pub struct Item {
    pub label: String,
    pub glyph: &'static str,
    pub hint: String,
    pub what: Choice,
    /// What can be typed to find it, besides the name.
    pub also: &'static str,
}

const ROW_H: f32 = 34.0;
const HEAD_H: f32 = 48.0;
const SHOWN: usize = 9;
const PAD: f32 = 6.0;

pub struct CommandPalette {
    pub field: Field,
    items: Vec<Item>,
    /// The ones that match, in order.
    list: Vec<usize>,
    selected: usize,
    scroll: usize,
    area: Rect,
    open_t0: f64,
}

/// Without accents or capitals, for searching.
fn plain(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

/// How similar it is: `None` if any of the words is missing.
fn score(text: &str, query: &str) -> Option<usize> {
    let mut total = 0;
    for w in query.split_whitespace() {
        let at = text.find(w)?;
        let starts = at == 0 || !text[..at].ends_with(char::is_alphanumeric);
        total += at + if starts { 0 } else { 100 };
    }
    Some(total)
}

impl CommandPalette {
    pub fn new(items: Vec<Item>, area: Rect, now: f64) -> CommandPalette {
        let mut p = CommandPalette {
            field: Field::default(),
            items,
            list: Vec::new(),
            selected: 0,
            scroll: 0,
            area,
            open_t0: now,
        };
        p.search();
        p
    }

    fn search(&mut self) {
        let q = plain(&self.field.text);
        let mut found: Vec<(usize, usize)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, it)| {
                let s = score(&plain(&it.label), &q);
                let s = s.or_else(|| score(&format!("{} {}", plain(&it.label), it.also), &q).map(|s| s + 200));
                s.map(|s| (s, i))
            })
            .collect();
        if !q.trim().is_empty() {
            found.sort_by_key(|(s, i)| (*s, *i));
        }
        self.list = found.into_iter().map(|(_, i)| i).collect();
        (self.selected, self.scroll) = (0, 0);
    }

    pub fn rect(&self) -> Rect {
        let w = 560.0_f32.min(self.area.w - 24.0);
        let rows = self.list.len().clamp(1, SHOWN).min((((self.area.h - HEAD_H - 60.0) / ROW_H) as usize).max(2));
        let h = HEAD_H + rows as f32 * ROW_H + 2.0 * PAD;
        Rect::new((self.area.cx() - w * 0.5).round(), self.area.y + 18.0, w.round(), h)
    }

    pub fn animating(&self, now: f64) -> bool {
        now - self.open_t0 < 0.18
    }

    /// `Err(())`: it was closed without choosing.
    pub fn frame(
        &mut self,
        p: &mut Painter,
        pal: &Palette,
        input: &Input,
        now: f64,
        anim: bool,
    ) -> Option<Result<Choice, ()>> {
        if self.field.edit(&input.typed) {
            self.search();
        }
        let n = self.list.len();
        let mut out = None;
        for k in &input.keys {
            match k {
                Key::Escape => out = Some(Err(())),
                Key::Down | Key::Tab if n > 0 => self.selected = (self.selected + 1) % n,
                Key::Up | Key::BackTab if n > 0 => self.selected = (self.selected + n - 1) % n,
                Key::PageDown => self.selected = (self.selected + SHOWN).min(n.saturating_sub(1)),
                Key::PageUp => self.selected = self.selected.saturating_sub(SHOWN),
                Key::Enter => out = self.list.get(self.selected).map(|i| Ok(self.items[*i].what.clone())),
                _ => {}
            }
        }
        let t = if anim { ease_out_cubic(((now - self.open_t0) as f32 / 0.14).clamp(0.0, 1.0)) } else { 1.0 };
        p.alpha = t;
        let r = self.rect().translate(0.0, (t - 1.0) * 8.0);
        panel(p, pal, r, 14.0);
        p.glyph("search", Rect::new(r.x + 16.0, r.y + 16.0, 17.0, 17.0), pal.fg_dim);
        let fr = Rect::new(r.x + 44.0, r.y + 6.0, r.w - 60.0, HEAD_H - 12.0);
        self.field.draw(p, pal, fr, 14.5, tr("What do you want to do"), true);
        p.fill_rect(Rect::new(r.x + 1.0, r.y + HEAD_H - 1.0, r.w - 2.0, 1.0), pal.separator);

        let rows = ((r.h - HEAD_H - 2.0 * PAD) / ROW_H).round() as usize;
        if input.scroll != 0.0 {
            let by = if input.scroll > 0.0 { -3 } else { 3 };
            self.scroll = self.scroll.saturating_add_signed(by).min(n.saturating_sub(rows));
        } else if !input.keys.is_empty() {
            self.scroll = self.scroll.clamp((self.selected + 1).saturating_sub(rows), self.selected);
        }
        if n == 0 {
            let row = Rect::new(r.x + 18.0, r.y + HEAD_H + PAD, r.w - 36.0, ROW_H);
            p.text_in(tr("Nothing with that name"), row, 13.0, Weight::Regular, pal.fg_dim, HAlign::Left);
        }
        let shown = rows.min(n.saturating_sub(self.scroll));
        let row_at = |k: usize| Rect::new(r.x + PAD, r.y + HEAD_H + PAD + k as f32 * ROW_H, r.w - 2.0 * PAD, ROW_H);
        // Before drawing: otherwise the one that was selected further up stays painted too.
        if input.moved() || input.just_released {
            let over = (0..shown).find(|&k| input.hover(&row_at(k)));
            self.selected = over.map_or(self.selected, |k| k + self.scroll);
        }
        for k in 0..shown {
            let i = k + self.scroll;
            let it = &self.items[self.list[i]];
            let row = row_at(k);
            if self.selected == i {
                p.fill_rrect(row.inset_xy(0.0, 1.0), 8.0, if input.holding(&row) { pal.pressed } else { pal.hover });
            }
            p.glyph(it.glyph, Rect::new(row.x + 11.0, row.cy() - 8.0, 16.0, 16.0), pal.fg.with_alpha(0.75));
            let hint = p.ellipsize(&it.hint, 11.5, Weight::Regular, row.w * 0.4);
            let hw = if hint.is_empty() { 0.0 } else { p.measure(&hint, 11.5, Weight::Regular) + 14.0 };
            let text = Rect::new(row.x + 38.0, row.y, row.w - 38.0 - hw - 10.0, row.h);
            let label = p.ellipsize(&it.label, 13.0, Weight::Regular, text.w);
            p.text_in(&label, text, 13.0, Weight::Regular, pal.fg, HAlign::Left);
            if hw > 0.0 {
                let hr = Rect::new(row.right() - hw - 10.0, row.y, hw + 0.5, row.h);
                p.text_in(&hint, hr, 11.5, Weight::Regular, pal.fg_dim, HAlign::Right);
            }
            note_control("option", &it.label, row, false);
            if input.clicked(&row) {
                out = Some(Ok(it.what.clone()));
            }
        }
        if n > rows {
            // How much is left, on the right.
            let track = Rect::new(r.right() - 5.0, r.y + HEAD_H + PAD, 3.0, rows as f32 * ROW_H);
            let h = (track.h * rows as f32 / n as f32).max(18.0);
            let y = track.y + (track.h - h) * self.scroll as f32 / (n - rows) as f32;
            p.fill_rrect(Rect::new(track.x, y, 3.0, h), 1.5, pal.fg.with_alpha(0.25));
        }
        if input.just_pressed && !input.hover(&r) {
            out = Some(Err(()));
        }
        p.alpha = 1.0;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searches_without_accents_and_by_words() {
        assert!(score(&plain("Résumé search"), "resume sea").is_some());
        assert!(score(&plain("Résumé search"), "search").is_some());
        assert!(score(&plain("Résumé search"), "window").is_none());
        assert!(score("copy", "cop") < score("photocopy", "cop"));
    }
}
