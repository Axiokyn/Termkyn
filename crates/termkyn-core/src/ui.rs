//! Immediate mode controls (settings, launcher and menus): each frame is built again and the
//! events are resolved against the positions as they are drawn.

use crate::color::Rgba;
use crate::geom::Rect;
use crate::gfx::{HAlign, Painter};
use crate::text::Weight;
use crate::theme::Palette;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Escape,
    Backspace,
    Delete,
    Tab,
    /// Shift+Tab.
    BackTab,
    Home,
    End,
    PageUp,
    PageDown,
    /// Ctrl+Backspace: delete the word.
    WordBackspace,
}

/// State of the pointer and keyboard for one frame.
#[derive(Clone, Debug, Default)]
pub struct Input {
    pub pos: Option<(f32, f32)>,
    pub down: bool,
    pub just_pressed: bool,
    pub just_released: bool,
    pub press_pos: Option<(f32, f32)>,
    /// Where it was released in this frame. The pointer may have gone on, or left the window: a
    /// mouse sends several events per frame.
    pub release_pos: Option<(f32, f32)>,
    pub right_pressed: bool,
    pub scroll: f32,
    /// The pointer moved in this frame (a still one does not override choosing with the arrows).
    pub motion: bool,
    pub keys: Vec<Key>,
    pub text: String,
    /// Letters and keys in the order they arrived (to edit text: “ab”, ⌫, “c” = “ac”).
    pub typed: Vec<Typed>,
}

/// Something typed: a letter or a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    Char(char),
    Key(Key),
}

impl Input {
    /// Text arrived from the keyboard.
    pub fn type_str(&mut self, t: &str) {
        self.text.push_str(t);
        self.typed.extend(t.chars().map(Typed::Char));
    }

    /// A key arrived.
    pub fn press(&mut self, k: Key) {
        self.keys.push(k);
        self.typed.push(Typed::Key(k));
    }

    pub fn moved(&self) -> bool {
        self.motion
    }

    pub fn hover(&self, r: &Rect) -> bool {
        self.pos.is_some_and(|(x, y)| r.contains(x, y))
    }

    /// Full click (pressed and released inside `r`).
    pub fn clicked(&self, r: &Rect) -> bool {
        let inside = |p: Option<(f32, f32)>| p.is_some_and(|(x, y)| r.contains(x, y));
        self.just_released && inside(self.dragged_to()) && inside(self.press_pos)
    }

    /// The pointer for what is dragged: on release, where it was released.
    pub fn dragged_to(&self) -> Option<(f32, f32)> {
        self.release_pos.or(self.pos)
    }

    /// The button was released at `at`.
    pub fn release(&mut self, at: (f32, f32)) {
        self.just_released = self.down;
        self.down = false;
        self.release_pos = self.just_released.then_some(at);
    }

    /// It was pressed inside `r`, even if in this same frame the pointer has already moved away.
    pub fn pressed_in(&self, r: &Rect) -> bool {
        self.just_pressed && self.press_pos.or(self.pos).is_some_and(|(x, y)| r.contains(x, y))
    }

    pub fn right_clicked(&self, r: &Rect) -> bool {
        self.right_pressed && self.hover(r)
    }

    pub fn holding(&self, r: &Rect) -> bool {
        self.down && self.hover(r) && self.press_pos.is_some_and(|(x, y)| r.contains(x, y))
    }

    /// Clears what is only valid for one frame.
    pub fn end_frame(&mut self) {
        self.just_pressed = false;
        self.just_released = false;
        self.release_pos = None;
        self.right_pressed = false;
        self.scroll = 0.0;
        self.motion = false;
        self.keys.clear();
        self.text.clear();
        self.typed.clear();
        if !self.down {
            self.press_pos = None;
        }
    }
}

/// The track of a slider, filled up to `t` (0 to 1), with its knob of radius `kr`.
pub fn paint_slider(p: &mut Painter, pal: &Palette, track: Rect, t: f32, kr: f32) {
    p.fill_rrect(track, 2.0, pal.fg.with_alpha(0.18));
    p.fill_rrect(Rect::new(track.x, track.y, track.w * t, track.h), 2.0, pal.accent);
    let (kx, ky) = (track.x + track.w * t, track.cy());
    p.fill_circle(kx, ky + 0.8, kr, Rgba::BLACK.with_alpha(0.22));
    // A thin border: with the light theme, the white knob over the white row could not be seen.
    p.fill_circle(kx, ky, kr, Rgba::BLACK.with_alpha(if pal.dark { 0.25 } else { 0.18 }));
    p.fill_circle(kx, ky, kr - 0.75, Rgba::WHITE);
    p.fill_circle(kx, ky, 3.0, pal.accent);
}

/// A vertical scrollbar that can be grabbed with the pointer. Keeps where it was grabbed.
#[derive(Clone, Copy, Debug, Default)]
pub struct ScrollBar {
    /// Distance from the pointer to the top edge of the thumb.
    grab: Option<f32>,
}

impl ScrollBar {
    pub fn dragging(&self) -> bool {
        self.grab.is_some()
    }

    /// The thumb along the height of `lane` (the bar's strip): where it starts and how tall it is.
    fn thumb(lane: Rect, view_h: f32, content: f32, at: f32) -> (f32, f32) {
        let h = (view_h / content * lane.h).max(30.0).min(lane.h);
        (lane.y + (at / (content - view_h).max(1.0)).clamp(0.0, 1.0) * (lane.h - h), h)
    }

    /// Handles the pointer. `lane` is the strip where it can be grabbed, wider than the bar; `at`,
    /// where the page is. Returns where it has to be taken while it is dragged. A click outside the
    /// thumb brings it under the pointer.
    pub fn drag(&mut self, input: &Input, lane: Rect, view_h: f32, content: f32, at: f32) -> Option<f32> {
        // A tap may be pressed and released in the same frame, and the last stretch may come with the
        // release: they count all the same.
        if !(input.down || input.just_pressed || input.just_released) || content <= view_h {
            self.grab = None;
            return None;
        }
        let y = input.dragged_to()?.1;
        let (top, h) = Self::thumb(lane, view_h, content, at);
        if input.pressed_in(&lane) {
            let from = input.press_pos.map_or(y, |p| p.1);
            self.grab = Some(if (top..top + h).contains(&from) { from - top } else { h * 0.5 });
        }
        let k = (y - self.grab? - lane.y) / (lane.h - h).max(1.0);
        if !input.down {
            self.grab = None;
        }
        Some(k.clamp(0.0, 1.0) * (content - view_h))
    }

    /// Draws it against the right of `lane`, thicker with the pointer over it or when grabbed.
    pub fn paint(&self, p: &mut Painter, pal: &Palette, input: &Input, lane: Rect, view_h: f32, content: f32, at: f32) {
        if content <= view_h {
            return;
        }
        let hot = self.dragging() || !input.down && input.hover(&lane);
        let (top, h) = Self::thumb(lane, view_h, content, at);
        let w = if hot { 8.0 } else { 4.0 };
        let a = if self.dragging() { 0.55 } else { 0.25 + if hot { 0.15 } else { 0.0 } };
        // The center does not shift when it gets thicker.
        let r = Rect::new(lane.right() - BAR_INSET - w * 0.5, top, w, h);
        p.fill_rrect(r, w * 0.5, pal.fg.with_alpha(a));
    }
}

/// From the right edge of the strip to the center of the bar.
const BAR_INSET: f32 = 7.0;

/// Stable id from a text (FNV-1a).
pub fn id(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// A control that can be clicked, just as it was drawn in the frame. The controls record it
/// only if it was asked for with `record_controls`, for the tests that click on everything.
#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    /// button, toggle, slider, option, color, section…
    pub kind: &'static str,
    /// The label of the row and the control's own text.
    pub name: String,
    pub rect: Rect,
    /// It is already chosen: clicking it changes nothing (a chosen option or color).
    pub current: bool,
}

thread_local! {
    static CONTROLS: std::cell::RefCell<Option<(String, Vec<Control>)>> = const { std::cell::RefCell::new(None) };
}

/// Starts recording the controls that are drawn.
pub fn record_controls() {
    CONTROLS.with(|c| *c.borrow_mut() = Some((String::new(), Vec::new())));
}

/// Runs `f` without recording the controls or the cut-off texts it draws: those of a thumbnail
/// are neither clicked nor read.
pub fn unrecorded<T>(f: impl FnOnce() -> T) -> T {
    let kept = CONTROLS.with(|c| c.borrow_mut().take());
    let out = crate::gfx::without_truncated(f);
    CONTROLS.with(|c| *c.borrow_mut() = kept);
    out
}

/// The controls recorded since the last call.
pub fn take_controls() -> Vec<Control> {
    CONTROLS.with(|c| c.borrow_mut().as_mut().map(|(_, v)| std::mem::take(v)).unwrap_or_default())
}

/// The label of the row being drawn (it goes before the name of its controls).
pub fn control_context(label: &str) {
    CONTROLS.with(|c| {
        if let Some((ctx, _)) = c.borrow_mut().as_mut() {
            label.clone_into(ctx);
        }
    });
}

/// Records a control (does nothing if not recording).
pub fn note_control(kind: &'static str, own: &str, rect: Rect, current: bool) {
    CONTROLS.with(|c| {
        if let Some((ctx, v)) = c.borrow_mut().as_mut() {
            let name = match (ctx.is_empty(), own.is_empty()) {
                (false, false) => format!("{ctx} › {own}"),
                (false, true) => ctx.clone(),
                _ => own.to_string(),
            };
            v.push(Control { kind, name, rect, current });
        }
    });
}

pub struct Ui<'p, 'a> {
    pub p: &'p mut Painter<'a>,
    pub pal: &'p Palette,
    pub input: &'p Input,
    /// Control being dragged (persists between frames).
    pub active: &'p mut Option<u64>,
    /// Some value changed in this frame.
    pub changed: bool,
}

impl<'p, 'a> Ui<'p, 'a> {
    pub fn new(p: &'p mut Painter<'a>, pal: &'p Palette, input: &'p Input, active: &'p mut Option<u64>) -> Self {
        Ui { p, pal, input, active, changed: false }
    }

    /// Is this control being dragged?
    pub fn is_active(&self, wid: u64) -> bool {
        *self.active == Some(wid)
    }

    pub fn label(&mut self, text: &str, r: Rect, size: f32, w: Weight, c: Rgba) {
        self.p.text_in(text, r, size, w, c, HAlign::Left);
    }

    /// Flat button with a background on hover. Returns true when clicked.
    pub fn button(&mut self, r: Rect, text: &str, primary: bool) -> bool {
        let hover = self.input.hover(&r);
        let held = self.input.holding(&r);
        let bg = if primary {
            let a = self.pal.accent;
            if held {
                a.darken(0.15)
            } else if hover {
                a.lighten(0.08)
            } else {
                a
            }
        } else if held {
            self.pal.pressed
        } else if hover {
            self.pal.hover.mix(self.pal.pressed, 0.4)
        } else {
            self.pal.hover
        };
        self.p.fill_rrect(r, 7.0, bg);
        let fg = if primary { self.pal.on_accent } else { self.pal.fg };
        self.p.text_in(text, r.inset_xy(10.0, 0.0), 13.0, Weight::Regular, fg, HAlign::Center);
        note_control("button", text, r, false);
        self.input.clicked(&r)
    }

    /// Button with a glyph, round.
    pub fn icon_button(&mut self, r: Rect, glyph: &str, tint: Option<Rgba>) -> bool {
        let hover = self.input.hover(&r);
        let held = self.input.holding(&r);
        if held {
            self.p.fill_rrect(r, r.h * 0.5, self.pal.pressed);
        } else if hover {
            self.p.fill_rrect(r, r.h * 0.5, self.pal.hover);
        }
        let g = r.h * 0.55;
        self.p.glyph(glyph, Rect::centered(r.cx(), r.cy(), g, g), tint.unwrap_or(self.pal.fg));
        note_control("button", glyph, r, false);
        self.input.clicked(&r)
    }

    /// iOS/Plasma style toggle. `r` is the click area; it is drawn on the right.
    pub fn toggle(&mut self, r: Rect, value: &mut bool) -> bool {
        let tw = 40.0;
        let th = 22.0;
        let tr = Rect::new(r.right() - tw, r.cy() - th * 0.5, tw, th);
        let hover = self.input.hover(&r);
        let on = *value;
        let bg = if on { self.pal.accent } else { self.pal.fg.with_alpha(if hover { 0.28 } else { 0.2 }) };
        self.p.fill_rrect(tr, th * 0.5, bg);
        let kx = if on { tr.right() - th * 0.5 } else { tr.x + th * 0.5 };
        self.p.fill_circle(kx, tr.cy() + 0.6, th * 0.5 - 2.0, Rgba::BLACK.with_alpha(0.18));
        self.p.fill_circle(kx, tr.cy(), th * 0.5 - 2.5, Rgba::WHITE);
        note_control("toggle", "", r, false);
        if self.input.clicked(&r) {
            *value = !*value;
            self.changed = true;
            return true;
        }
        false
    }

    /// Horizontal slider. Returns true if the value changed.
    pub fn slider(&mut self, wid: u64, r: Rect, value: &mut f32, min: f32, max: f32, step: f32) -> bool {
        let track = Rect::new(r.x + 8.0, r.cy() - 2.0, r.w - 16.0, 4.0);
        note_control("slider", "", r, false);
        let span = (max - min).max(f32::EPSILON);
        let t = ((*value - min) / span).clamp(0.0, 1.0);
        let hover = self.input.hover(&r);
        if self.input.pressed_in(&r) {
            *self.active = Some(wid);
        }
        let dragging = *self.active == Some(wid);
        let mut changed = false;
        if dragging {
            if let Some((x, _)) = self.input.dragged_to() {
                let nt = ((x - track.x) / track.w).clamp(0.0, 1.0);
                let mut v = min + nt * span;
                if step > 0.0 {
                    v = (v / step).round() * step;
                }
                let v = v.clamp(min, max);
                if (v - *value).abs() > f32::EPSILON {
                    *value = v;
                    changed = true;
                }
            }
            if !self.input.down {
                *self.active = None;
            }
        }
        // The wheel does not change the value: when scrolling the page, each slider that passed under
        // the pointer moved by itself. For fine adjustment there are the arrow keys.
        let t = if changed { ((*value - min) / span).clamp(0.0, 1.0) } else { t };
        paint_slider(self.p, self.pal, track, t, if dragging || hover { 9.0 } else { 8.0 });
        if changed {
            self.changed = true;
        }
        changed
    }

    /// Segmented control. If not all the options fit, it is spread over rows.
    /// Returns the height used.
    pub fn segmented(&mut self, r: Rect, options: &[&str], selected: &mut usize) -> f32 {
        if options.is_empty() {
            return 0.0;
        }
        let pad = 3.0;
        let h = 30.0;
        // Natural width of each option.
        let widths: Vec<f32> = options.iter().map(|o| self.p.measure(o, 12.5, Weight::Regular) + 22.0).collect();
        let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
        let mut acc = 0.0;
        for (i, w) in widths.iter().enumerate() {
            if acc + w > r.w - 2.0 * pad
                && let Some(last) = rows.last()
                && !last.is_empty()
            {
                rows.push(Vec::new());
                acc = 0.0;
            }
            acc += w;
            if let Some(last) = rows.last_mut() {
                last.push(i);
            }
        }
        let total_h = rows.len() as f32 * h + 2.0 * pad;
        let bg = Rect::new(r.x, r.y, r.w, total_h);
        self.p.fill_rrect(bg, 9.0, self.pal.fg.with_alpha(0.07));
        for (ri, row) in rows.iter().enumerate() {
            let natural: f32 = row.iter().map(|&i| widths[i]).sum();
            let extra = ((r.w - 2.0 * pad) - natural).max(0.0) / row.len() as f32;
            let mut x = r.x + pad;
            for &i in row {
                let w = widths[i] + extra;
                let cell = Rect::new(x, r.y + pad + ri as f32 * h, w, h);
                let sel = *selected == i;
                note_control("option", options[i], cell, sel);
                if sel {
                    self.p.shadow(cell.inset(1.0), 7.0, 3.0, Rgba::BLACK.with_alpha(0.18), 1.0);
                    let c = if self.pal.dark { Rgba::rgb8(0x4a, 0x4b, 0x55) } else { Rgba::WHITE };
                    self.p.fill_rrect(cell.inset(1.0), 7.0, c);
                } else if self.input.hover(&cell) {
                    self.p.fill_rrect(cell.inset(1.0), 7.0, self.pal.hover);
                }
                let fg = if sel { self.pal.fg } else { self.pal.fg.with_alpha(0.8) };
                self.p.text_in(options[i], cell.inset_xy(6.0, 0.0), 12.5, Weight::Regular, fg, HAlign::Center);
                if self.input.clicked(&cell) && !sel {
                    *selected = i;
                    self.changed = true;
                }
                x += w;
            }
        }
        total_h
    }

    /// The circle of the custom color: shows the chosen one if it is not one of `colors`, or a “+”.
    /// Returns true on a click.
    pub fn own_color(&mut self, r: Rect, colors: &[Rgba], value: Rgba) -> bool {
        let rad = r.w * 0.5;
        let own = !colors.iter().any(|c| c.to_hex() == value.to_hex());
        let hover = self.input.hover(&r.inset(-2.0));
        note_control("own color", "", r, false);
        if own {
            self.p.fill_circle(r.cx(), r.cy(), rad + 3.0, self.pal.fg.with_alpha(0.7));
            self.p.fill_circle(r.cx(), r.cy(), rad, self.pal.fg.with_alpha(0.28));
            self.p.fill_circle(r.cx(), r.cy(), rad - 1.0, value);
        } else {
            self.p.fill_circle(r.cx(), r.cy(), rad, if hover { self.pal.pressed } else { self.pal.hover });
            self.p.glyph("plus", r.inset(5.0), self.pal.fg.with_alpha(0.8));
        }
        self.input.clicked(&r.inset(-2.0))
    }

    /// Row of color swatches. Returns true if one was chosen.
    pub fn swatches(&mut self, r: Rect, colors: &[Rgba], value: &mut Rgba) -> bool {
        let d = 22.0;
        let gap = 8.0;
        let mut x = r.right() - (colors.len() as f32) * (d + gap) + gap;
        let mut changed = false;
        for c in colors {
            let cell = Rect::new(x, r.cy() - d * 0.5, d, d);
            let sel = c.to_hex() == value.to_hex();
            note_control("color", &c.to_hex(), cell, sel);
            if sel {
                self.p.fill_circle(cell.cx(), cell.cy(), d * 0.5 + 3.0, self.pal.fg.with_alpha(0.7));
            }
            // A thin ring: a color similar to the row's (white on white, almost black on dark) got lost.
            self.p.fill_circle(cell.cx(), cell.cy(), d * 0.5, self.pal.fg.with_alpha(0.28));
            self.p.fill_circle(cell.cx(), cell.cy(), d * 0.5 - 1.0, *c);
            if self.input.clicked(&cell.inset(-2.0)) {
                *value = *c;
                changed = true;
                self.changed = true;
            }
            x += d + gap;
        }
        changed
    }
}
