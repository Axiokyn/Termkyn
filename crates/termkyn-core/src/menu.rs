//! The right-click menu: items, checkboxes and separators.

use crate::actions::{Action, Keymap};
use crate::anim::ease_out_cubic;
use crate::color::Rgba;
use crate::geom::Rect;
use crate::gfx::{HAlign, Painter};
use crate::text::{Fonts, Weight};
use crate::theme::Palette;
use crate::ui::{Input, Key, note_control};

/// What a row does.
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Do(Action),
    OpenLink(termkyn_vt::select::Link),
    CopyText(String),
    /// Repeat, copy what was typed or what came out of a command.
    Again(u32),
    CopyCommand(u32),
    CopyResult(u32),
    CloseOthers,
    Shut,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Item { label: String, glyph: &'static str, hint: String, pick: Pick, on: bool, danger: bool, enabled: bool },
    Separator,
}

impl Entry {
    pub fn new(label: impl Into<String>, glyph: &'static str, pick: Pick) -> Entry {
        Entry::Item { label: label.into(), glyph, hint: String::new(), pick, on: false, danger: false, enabled: true }
    }

    /// The row of an action, with its shortcut.
    pub fn action(a: Action, keys: &Keymap) -> Entry {
        Entry::Item {
            label: a.label().into(),
            glyph: a.glyph(),
            hint: keys.of(a).map(|c| c.label()).unwrap_or_default(),
            pick: Pick::Do(a),
            on: false,
            danger: false,
            enabled: true,
        }
    }

    pub fn checked(mut self, v: bool) -> Entry {
        if let Entry::Item { on, .. } = &mut self {
            *on = v;
        }
        self
    }

    pub fn red(mut self) -> Entry {
        if let Entry::Item { danger, .. } = &mut self {
            *danger = true;
        }
        self
    }

    pub fn only_if(mut self, v: bool) -> Entry {
        if let Entry::Item { enabled, .. } = &mut self {
            *enabled = v;
        }
        self
    }

    fn height(&self) -> f32 {
        if matches!(self, Entry::Separator) { SEP_H } else { ROW_H }
    }

    fn live(&self) -> bool {
        matches!(self, Entry::Item { enabled: true, .. })
    }
}

/// The space taken by the shadow around the panel.
pub const MARGIN: f32 = 22.0;
pub const RADIUS: f32 = 12.0;
const ROW_H: f32 = 32.0;
const SEP_H: f32 = 9.0;
const PAD: f32 = 6.0;

pub struct Menu {
    entries: Vec<Entry>,
    selected: Option<usize>,
    /// Top left of the panel.
    at: (f32, f32),
    width: f32,
    open_t0: f64,
}

/// The panel that holds everything that floats: shadow, background and edge.
pub fn panel(p: &mut Painter, pal: &Palette, r: Rect, radius: f32) {
    let dark = pal.dark;
    p.shadow(r, radius, 12.0, Rgba::BLACK.with_alpha(if dark { 0.5 } else { 0.2 }), 4.0);
    let base = if dark { Rgba::rgb8(0x27, 0x28, 0x2e) } else { Rgba::rgb8(0xfb, 0xfb, 0xfd) };
    p.fill_rrect(r, radius, base.with_alpha(0.98));
    // Dark border outside and a light edge inside (gives depth over any background).
    p.stroke_rrect(r, radius, 1.0, pal.panel_border);
    p.stroke_rrect(r.inset(1.0), radius - 1.0, 1.0, Rgba::WHITE.with_alpha(if dark { 0.06 } else { 0.5 }));
}

impl Menu {
    /// `at`: where the click was; `area`: the window, so it does not stick out.
    pub fn new(entries: Vec<Entry>, at: (f32, f32), area: Rect, fonts: &Fonts, now: f64) -> Menu {
        let mut w: f32 = 210.0;
        for e in &entries {
            if let Entry::Item { label, hint, .. } = e {
                let h = if hint.is_empty() { 0.0 } else { fonts.measure(hint, 11.5, Weight::Regular) + 22.0 };
                w = w.max(fonts.measure(label, 13.0, Weight::Regular) + h + 62.0);
            }
        }
        let w = w.min(440.0).min(area.w - 8.0);
        let h = entries.iter().map(Entry::height).sum::<f32>() + 2.0 * PAD;
        // Toward the other side if it does not fit.
        let x = if at.0 + w > area.right() - 4.0 { (at.0 - w).max(area.x + 4.0) } else { at.0 };
        let y = if at.1 + h > area.bottom() - 4.0 { (area.bottom() - 4.0 - h).max(area.y + 4.0) } else { at.1 };
        Menu { entries, selected: None, at: (x.round(), y.round()), width: w.ceil(), open_t0: now }
    }

    pub fn rect(&self) -> Rect {
        let h = self.entries.iter().map(Entry::height).sum::<f32>() + 2.0 * PAD;
        Rect::new(self.at.0, self.at.1, self.width, h)
    }

    pub fn animating(&self, now: f64) -> bool {
        now - self.open_t0 < 0.18
    }

    fn step(&mut self, by: isize) {
        let n = self.entries.len() as isize;
        let mut i = self.selected.map_or(if by > 0 { -1 } else { n }, |s| s as isize);
        for _ in 0..n {
            i = (i + by).rem_euclid(n.max(1));
            if self.entries[i as usize].live() {
                self.selected = Some(i as usize);
                return;
            }
        }
    }

    /// Draws and handles the input. `Pick::Shut`: closes without doing anything.
    pub fn frame(&mut self, p: &mut Painter, pal: &Palette, input: &Input, now: f64, anim: bool) -> Option<Pick> {
        let mut out = None;
        for k in &input.keys {
            match k {
                Key::Escape => out = Some(Pick::Shut),
                Key::Down | Key::Tab => self.step(1),
                Key::Up | Key::BackTab => self.step(-1),
                Key::Enter => {
                    if let Some(Entry::Item { pick, .. }) = self.selected.and_then(|s| self.entries.get(s)) {
                        out = Some(pick.clone());
                    }
                }
                _ => {}
            }
        }
        let t = if anim { ease_out_cubic(((now - self.open_t0) as f32 / 0.14).clamp(0.0, 1.0)) } else { 1.0 };
        p.alpha = t;
        let r = self.rect().translate(0.0, (1.0 - t) * 6.0);
        panel(p, pal, r, RADIUS);
        let mut y = r.y + PAD;
        let rows = self.entries.iter().map(|e| {
            y += e.height();
            Rect::new(r.x + PAD, y - e.height(), r.w - 2.0 * PAD, e.height())
        });
        let rows: Vec<Rect> = rows.collect();
        // Before drawing: otherwise, the one that was selected further up stays painted too.
        if input.motion || input.just_released {
            let over = (0..rows.len()).find(|&i| self.entries[i].live() && input.hover(&rows[i]));
            self.selected = over.or(self.selected);
        }
        for (i, (e, &row)) in self.entries.iter().zip(&rows).enumerate() {
            let Entry::Item { label, glyph, hint, pick, on, danger, enabled } = e else {
                p.fill_rect(Rect::new(r.x + 12.0, row.cy().round(), r.w - 24.0, 1.0), pal.separator);
                continue;
            };
            if *enabled && self.selected == Some(i) {
                p.fill_rrect(row.inset_xy(0.0, 1.0), 7.0, if input.holding(&row) { pal.pressed } else { pal.hover });
            }
            let k = if *enabled { 1.0 } else { 0.4 };
            let ink = if *danger { pal.bad } else { pal.fg };
            p.glyph(glyph, Rect::new(row.x + 10.0, row.cy() - 8.0, 16.0, 16.0), ink.with_alpha(0.8 * k));
            let hw = if hint.is_empty() { 0.0 } else { p.measure(hint, 11.5, Weight::Regular) + 14.0 };
            let text = Rect::new(row.x + 36.0, row.y, row.w - 36.0 - hw - 8.0 - if *on { 22.0 } else { 0.0 }, row.h);
            p.text_in(label, text, 13.0, Weight::Regular, ink.with_alpha(k), HAlign::Left);
            if *on {
                p.glyph("check", Rect::new(row.right() - 24.0, row.cy() - 8.0, 16.0, 16.0), pal.accent);
            } else if hw > 0.0 {
                let r = Rect::new(row.right() - hw - 8.0, row.y, hw + 0.5, row.h);
                p.text_in(hint, r, 11.5, Weight::Regular, pal.fg_dim.fade(0.85 * k), HAlign::Right);
            }
            note_control("menu", label, row, false);
            if *enabled && input.clicked(&row) {
                out = Some(pick.clone());
            }
        }
        if (input.just_pressed || input.right_pressed) && !input.hover(&r) {
            out = Some(Pick::Shut);
        }
        p.alpha = 1.0;
        out
    }
}
