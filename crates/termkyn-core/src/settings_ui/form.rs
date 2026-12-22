//! The rows of the settings: toggles, sliders, cards and colors, with their drawing, their
//! sentence and the keyboard. They are the ones from Dokyn.

use super::*;

pub(super) struct Form<'f, 'p, 'a> {
    pub(super) ui: &'f mut Ui<'p, 'a>,
    pub(super) x: f32,
    pub(super) w: f32,
    pub(super) y: f32,
    pub(super) view: Rect,
    /// Row with the keyboard focus and what was asked of it.
    pub(super) focus: Option<usize>,
    pub(super) keys: RowKeys,
    pub(super) rows: usize,
    pub(super) focus_rect: Option<Rect>,
    pub(super) picker: &'f mut Option<Picker>,
    pub(super) thumbs: &'f mut Thumbs,
    /// A control is being dragged: only that option's drawing is redone.
    pub(super) dragging: bool,
    /// The frame time, and which drawing has the pointer over it and since when (to move it).
    pub(super) now: Option<f64>,
    pub(super) playing: &'f mut Option<(u64, f64)>,
    pub(super) stage: &'f mut Option<(u64, f64)>,
    /// Something is moving, and there is a drawing that moves under the pointer.
    pub(super) play_seen: bool,
    pub(super) play_hot: bool,
    pub(super) keys_ui: &'f mut KeysUi,
    pub(super) sure: &'f mut bool,
}

/// The thumbnail at the left of a row, and from what column width there is room for it.
const TILE: (f32, f32) = (104.0, 60.0);
const TILE_MIN_W: f32 = 400.0;
/// With less width than this, the sliders and the colors go below the text.
const STACK_W: f32 = 600.0;
/// How long a drawing moves with the pointer over it.
const PLAY_S: f64 = 9.0;
/// Height of a row with its thumbnail.
const ROW_H: f32 = 76.0;
/// Height of a row with the control below the text, and how much of that is the control.
const STACK_H: f32 = 102.0;
const STACK_CONTROL_H: f32 = 36.0;
/// The cards of an option: minimum width, maximum width and how tall the drawing is.
const CARD: (f32, f32) = (92.0, 160.0);
const CARD_RATIO: f32 = 0.56;
const CARD_GAP: f32 = 8.0;

impl Form<'_, '_, '_> {
    pub(super) fn visible(&self, h: f32) -> bool {
        self.y + h >= self.view.y - 4.0 && self.y <= self.view.bottom() + 4.0
    }

    /// Records a row that can take focus and returns what the keyboard asked of it.
    pub(super) fn row_keys(&mut self, r: Rect) -> RowKeys {
        let i = self.rows;
        self.rows += 1;
        if self.focus != Some(i) {
            return RowKeys::default();
        }
        self.focus_rect = Some(r);
        self.ui.p.stroke_rrect(r.inset(1.0), 8.0, 2.0, self.ui.pal.accent);
        self.keys
    }

    pub(super) fn section(&mut self, title: &str) {
        self.y += 18.0;
        if self.visible(26.0) {
            let r = Rect::new(self.x + 4.0, self.y, self.w, 24.0);
            self.ui.p.text_in(tr(title), r, 12.5, Weight::Bold, self.ui.pal.fg_dim, HAlign::Left);
        }
        self.y += 28.0;
    }

    pub(super) fn row_bg(&mut self, h: f32) -> Rect {
        let r = Rect::new(self.x, self.y, self.w, h);
        if self.visible(h) {
            let c = raised(self.ui.pal, if self.ui.pal.dark { 0.045 } else { 0.75 });
            self.ui.p.fill_rrect(r, 9.0, c);
        }
        r
    }

    /// The label and what the option does, centered in `r`. If they do not fit in one row they go
    /// on below: in a narrow window everything has to be readable.
    pub(super) fn labels(&mut self, r: Rect, label: &str, desc: &str, right_w: f32) {
        let tw = r.w - right_w - 28.0;
        let (fg, dim) = (self.ui.pal.fg, self.ui.pal.fg_dim);
        let head = self.ui.p.wrap(label, 13.5, Weight::Regular, tw, if r.h >= 44.0 { 3 } else { 1 });
        let (lh, ld) = (if head.len() > 1 { 17.0 } else { 20.0 }, 15.0);
        let room = ((r.h - lh * head.len() as f32 - 2.0) / ld).floor().max(0.0) as usize;
        let more = if desc.is_empty() || room == 0 {
            Vec::new()
        } else {
            self.ui.p.wrap(desc, 11.5, Weight::Regular, tw, room)
        };
        if more.is_empty() && !desc.is_empty() {
            crate::gfx::note_truncated(desc);
        }
        let mut y = r.cy() - (lh * head.len() as f32 + ld * more.len() as f32) * 0.5;
        let lines = head.iter().map(|t| (t, 13.5, lh, fg)).chain(more.iter().map(|t| (t, 11.5, ld, dim)));
        for (text, size, h, c) in lines {
            self.ui.p.text_in(text, Rect::new(r.x + 16.0, y, tw, h), size, Weight::Regular, c, HAlign::Left);
            y += h;
        }
    }

    /// The height of a row: `h`, or whatever it takes for the text to be read whole (in another
    /// language, or with a wider font, it may take more rows). `right_w` is what the control takes
    /// and `art`, whether it has a thumbnail.
    pub(super) fn fit(&self, h: f32, label: &str, desc: &str, right_w: f32, art: bool) -> f32 {
        let tw = if art && self.tiles() { self.w - TILE.0 - 6.0 } else { self.w } - right_w - 28.0;
        let p = &self.ui.p;
        // Usually there is room to spare, and measuring is cheaper than wrapping: a text that measures
        // exactly `k` rows never takes more than `2k - 1`.
        let room = ((h - 22.0) / 15.0).floor();
        if p.measure(label, 13.5, Weight::Regular) <= tw
            && p.measure(desc, 11.5, Weight::Regular) <= tw * ((room + 1.0) / 2.0).floor()
        {
            return h;
        }
        let head = p.wrap(label, 13.5, Weight::Regular, tw, 3).len() as f32;
        let more = p.wrap(desc, 11.5, Weight::Regular, tw, 9).len() as f32;
        let need = head * if head > 1.0 { 17.0 } else { 20.0 } + 2.0 + more * 15.0;
        if need <= h { h } else { need + 6.0 }
    }

    /// Does the thumbnail fit in the rows?
    pub(super) fn tiles(&self) -> bool {
        self.w >= TILE_MIN_W
    }

    /// A row of height `h` with its thumbnail on the left: the background and what is left for the
    /// rest. With `on` off, the drawing is barely hinted (it is what it would do if turned on).
    /// `ctl` is the place of the control: while it is in use, the drawing shows what is chosen and
    /// does not move.
    pub(super) fn art_row(
        &mut self,
        label: &str,
        art: Art,
        h: f32,
        on: bool,
        ctl: Option<Rect>,
        set: impl FnOnce(&mut Config),
    ) -> (Rect, Rect) {
        let r = self.row_bg(h);
        if !self.tiles() {
            return (r, r);
        }
        let t = Rect::new(r.x + 8.0, r.cy() - TILE.1 * 0.5, TILE.0, TILE.1);
        let hot = self.ui.input.hover(&r) && !self.dragging && !ctl.is_some_and(|c| self.ui.input.hover(&c));
        self.thumb(label, 0, art, t, hot, if on { 1.0 } else { 0.72 }, set);
        (r, Rect::new(t.right() - 2.0, r.y, r.right() - t.right() + 2.0, r.h))
    }

    /// A large preview of how everything on the page looks. It moves by itself for `secs` seconds
    /// on entering and every time something changes, and again with the pointer over it.
    pub(super) fn stage(&mut self, label: &str, art: Art, h: f32, secs: f64) {
        self.y += 14.0;
        let r = Rect::new(self.x, self.y, self.w, h);
        self.y += h + 3.0;
        let seen = r.bottom() > self.view.y && r.y < self.view.bottom();
        if !seen {
            return;
        }
        let rev = self.thumbs.rev();
        let mut play = None;
        if let Some(now) = self.now.filter(|_| self.thumbs.on && !self.thumbs.still && !self.dragging) {
            let (_, mut t0) = self.stage.filter(|(v, _)| *v == rev).unwrap_or((rev, now));
            if now - t0 >= secs && self.ui.input.hover(&r) && self.ui.input.motion {
                t0 = now;
            }
            *self.stage = Some((rev, t0));
            if now - t0 < secs {
                self.play_seen = true;
                play = Some((now - t0) as f32);
            }
        }
        let ask = Ask { label, option: crate::sketch::STAGE, art, size: (r.w, r.h), play, urgent: true };
        if let Some(pix) = self.thumbs.get(self.ui.p.res, &ask, |_| {}) {
            let k = self.ui.p.s;
            let d = Rect::new(
                (r.x * k).round() / k,
                (r.y * k).round() / k,
                pix.width() as f32 / k,
                pix.height() as f32 / k,
            );
            self.ui.p.image(&pix, d, 1.0);
        }
    }

    /// The drawing of an option at `t`. With the pointer over it (`hot`), the ones that move do
    /// move.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn thumb(
        &mut self,
        label: &str,
        option: usize,
        art: Art,
        t: Rect,
        hot: bool,
        alpha: f32,
        set: impl FnOnce(&mut Config),
    ) {
        // The ones about to come into view are made ahead if there is time to spare.
        let near = t.bottom() > self.view.y - 260.0 && t.y < self.view.bottom() + 420.0;
        let seen = t.bottom() > self.view.y && t.y < self.view.bottom();
        if !near || !seen && (self.dragging || self.thumbs.busy()) {
            return;
        }
        let me = id(label).wrapping_add(option as u64);
        let mut play = None;
        if hot
            && seen
            && self.thumbs.on
            && art.animated()
            && let Some(now) = self.now
        {
            let t0 = match *self.playing {
                Some((k, t0)) if k == me => t0,
                _ => now,
            };
            *self.playing = Some((me, t0));
            self.play_hot = true;
            // Just for a while: with the pointer resting there, there is no need to keep drawing.
            if now - t0 < PLAY_S {
                self.play_seen = true;
                play = Some((now - t0) as f32);
            }
        }
        // When a slider is dragged, its drawing follows it; the others wait until it is released.
        let urgent = self.dragging && self.ui.is_active(id(label));
        let ask = Ask { label, option, art, size: (t.w, t.h), play, urgent };
        let pix = self.thumbs.get(self.ui.p.res, &ask, set);
        if !seen {
            return;
        }
        match pix {
            Some(pix) => {
                // In whole pixels and at its exact size, to copy it without filtering (with many in view, with
                // decimals, it was more than half of each frame).
                let k = self.ui.p.s;
                let (w, h) = (pix.width() as f32 / k, pix.height() as f32 / k);
                let d = Rect::new((t.x * k).round() / k, (t.y * k).round() / k, w, h);
                self.ui.p.image(&pix, d, alpha);
            }
            None => self.ui.p.fill_rrect(t, sketch::THUMB_RADIUS, self.ui.pal.fg.with_alpha(0.07)),
        }
    }

    /// The control of a narrow row goes below: the height of the row, where the text goes and where
    /// the control goes (what `w` takes, on the right). The text (`text`) does not get `right_w`.
    pub(super) fn split(
        &self,
        h: f32,
        w: f32,
        (label, desc): (&str, &str),
        right_w: f32,
        art: bool,
    ) -> (f32, f32, Rect) {
        if self.w >= STACK_W {
            let h = self.fit(h, label, desc, right_w, art);
            return (h, 0.0, Rect::new(self.x + self.w - w, self.y, w, h));
        }
        let h = self.fit(STACK_H - STACK_CONTROL_H, label, desc, right_w, art) + STACK_CONTROL_H;
        let left = if self.tiles() { TILE.0 + 14.0 } else { 6.0 };
        let y = self.y + h - STACK_CONTROL_H - 4.0;
        (h, STACK_CONTROL_H, Rect::new(self.x + left, y, self.w - left, STACK_CONTROL_H))
    }

    /// A toggle. The drawing shows what happens when on; `on` leaves the configuration that way.
    pub(super) fn toggle(&mut self, label: &str, desc: &str, v: &mut bool, art: Art, on: fn(&mut Config)) -> bool {
        ui::control_context(label);
        let h = self.fit(ROW_H, tr(label), tr(desc), 60.0, true);
        let (r, rest) = self.art_row(label, art, h, *v, None, on);
        let mut changed = false;
        if self.visible(h) {
            self.labels(rest, tr(label), tr(desc), 60.0);
            changed = self.ui.toggle(r.inset_xy(16.0, 0.0), v);
        }
        let k = self.row_keys(r);
        let want = if k.press { !*v } else { (*v || k.adjust > 0) && k.adjust >= 0 };
        if want != *v {
            *v = want;
            self.ui.changed = true;
            changed = true;
        }
        self.y += h + 3.0;
        changed
    }

    /// A slider; `art` is its thumbnail (the ones for the custom color go without it).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn slider(
        &mut self,
        label: &str,
        desc: &str,
        v: &mut f32,
        min: f32,
        max: f32,
        step: f32,
        fmt: &dyn Fn(f32) -> String,
        art: Option<Art>,
    ) -> bool {
        ui::control_context(label);
        let sw = (self.w * 0.34).clamp(150.0, 260.0);
        // The value goes right next to the slider; if the slider goes below, at the top right.
        let val = fmt(*v);
        let val_w = self.ui.p.measure(&val, 12.5, Weight::Regular);
        // The text reaches up to 12 px before the value.
        let gap = if self.w < STACK_W { 14.0 } else { sw + 14.0 + 8.0 };
        let base = if art.is_some() { ROW_H } else { 56.0 };
        let (h, below, ctl) = self.split(base, sw + 14.0, (tr(label), tr(desc)), gap + val_w, art.is_some());
        let (r, rest) = match art {
            Some(art) => self.art_row(label, art, h, true, Some(ctl), |_| {}),
            None => {
                let r = self.row_bg(h);
                (r, r)
            }
        };
        let mut changed = false;
        if self.visible(h) {
            let text = Rect::new(rest.x, r.y, rest.w, h - below);
            self.labels(text, tr(label), tr(desc), gap + val_w);
            let vw = (val_w + 2.0).max(66.0);
            let vr = Rect::new(r.right() - gap - vw, text.y, vw, text.h);
            self.ui.p.text_in(&val, vr, 12.5, Weight::Regular, self.ui.pal.fg_dim, HAlign::Right);
            let sr = Rect::new(ctl.x, ctl.y, ctl.w - 14.0, ctl.h);
            changed = self.ui.slider(id(label), sr, v, min, max, step);
        }
        let k = self.row_keys(r);
        if k.adjust != 0 {
            let nv = (((*v / step).round() + k.adjust as f32) * step).clamp(min, max);
            if (nv - *v).abs() > f32::EPSILON {
                *v = nv;
                self.ui.changed = true;
                changed = true;
            }
        }
        self.y += h + 3.0;
        changed
    }

    /// Cards with a drawing of each option; `set` puts it in the configuration of the drawing and
    /// `about` says what each one does (or the whole list, if it is the same for all).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn choice<T: Copy + PartialEq>(
        &mut self,
        label: &str,
        about: fn(T) -> &'static str,
        v: &mut T,
        all: &[T],
        name: fn(T) -> &'static str,
        art: Art,
        set: fn(&mut Config, T),
    ) -> bool {
        let names: Vec<&str> = all.iter().map(|&x| name(x)).collect();
        let mut idx = all.iter().position(|x| x == v).unwrap_or(0);
        let before = idx;
        // The explanation of each one, with its name in front.
        let same = all.iter().all(|&x| about(x) == about(all[0]));
        let one = |x: T| if same { tr(about(x)).into() } else { trf!("{}: {}.", name(x), tr(about(x))) };
        let abouts: Vec<String> = all.iter().map(|&x| one(x)).collect();
        self.cards(
            label,
            |i| abouts.get(i).map_or("", String::as_str),
            &names,
            &mut idx,
            |i| (art, move |c: &mut Config| all.get(i).copied().into_iter().for_each(|x| set(c, x))),
        );
        match all.get(idx) {
            Some(&nv) if idx != before => {
                *v = nv;
                true
            }
            _ => false,
        }
    }

    /// The cards. Above, or beside them if there are few, the label and `about` of the chosen one
    /// (or of the one with the pointer over it, to know what it does before choosing it). `names`
    /// and `about` already come in the language in use.
    pub(super) fn cards<'s, F: FnOnce(&mut Config)>(
        &mut self,
        label: &str,
        about: impl Fn(usize) -> &'s str,
        names: &[&str],
        idx: &mut usize,
        art: impl Fn(usize) -> (Art, F),
    ) {
        ui::control_context(label);
        let n = names.len().max(1);
        let total = |cw: f32, cols: usize| cols as f32 * (cw + CARD_GAP) - CARD_GAP;
        // A few options go beside the text; otherwise below, at full width.
        let label_w = self.ui.p.measure(tr(label), 13.5, Weight::Regular).clamp(150.0, 210.0) + 34.0;
        let side_room = self.w - label_w - 12.0;
        let side = n <= 4 && total(CARD.0 + 8.0, n) <= side_room;
        let room = if side { side_room } else { self.w - 28.0 };
        let fit = (((room + CARD_GAP) / (CARD.0 + CARD_GAP)).floor() as usize).clamp(1, n);
        // Evenly spread: 5 in rows of 4 are 3 and 2, not 4 and 1.
        let cols = n.div_ceil(n.div_ceil(fit));
        let max_w = if side { 120.0 } else { CARD.1 };
        let cw = (((room + CARD_GAP) / cols as f32) - CARD_GAP).min(max_w).floor();
        let lines =
            names.iter().map(|t| self.ui.p.wrap(t, 12.0, Weight::Regular, cw - 8.0, 3).len()).max().unwrap_or(1);
        let th = (cw * CARD_RATIO).round();
        let ch = 4.0 + th + 5.0 + lines as f32 * 15.0 + 6.0;
        let rows = n.div_ceil(cols);
        // Room for the longest explanation: the page should not jump when going from one to another.
        let about_w = if side { self.w - total(cw, cols) - 14.0 } else { self.w } - 28.0;
        let more = (0..n)
            .map(|i| self.ui.p.wrap(about(i), 11.5, Weight::Regular, about_w, 9).len() as f32 * 15.0)
            .fold(0.0, f32::max);
        let head = if side { 10.0 } else { 10.0 + 20.0 + more + 8.0 };
        let mut h = head + rows as f32 * (ch + CARD_GAP) - CARD_GAP + 10.0;
        if side {
            h = h.max(34.0 + more + 16.0);
        }
        let r = self.row_bg(h);
        let x0 = if side { r.right() - 14.0 - total(cw, cols) } else { r.x + 14.0 };
        let y0 = if side { r.cy() - (rows as f32 * (ch + CARD_GAP) - CARD_GAP) * 0.5 } else { r.y + head };
        let card_at = |i: usize| {
            let (cx, cy) = ((i % cols) as f32, (i / cols) as f32);
            Rect::new(x0 + cx * (cw + CARD_GAP), y0 + cy * (ch + CARD_GAP), cw, ch)
        };
        if self.visible(h) {
            let over = (0..n).find(|&i| self.ui.input.hover(&card_at(i)) && self.ui.input.hover(&self.view));
            let lr = if side { r } else { Rect::new(r.x, r.y + 6.0, r.w, 20.0 + more + 6.0) };
            self.labels(lr, tr(label), about(over.unwrap_or(*idx)), r.w - about_w - 28.0);
        }
        for (i, text) in names.iter().enumerate() {
            let card = card_at(i);
            let sel = *idx == i;
            let pal = self.ui.pal;
            let hot = self.ui.input.hover(&card) && self.ui.input.hover(&self.view);
            let shown = card.bottom() > self.view.y && card.y < self.view.bottom();
            if shown {
                if sel {
                    self.ui.p.fill_rrect(card, 10.0, pal.accent.with_alpha(0.16));
                } else if hot {
                    self.ui.p.fill_rrect(card, 10.0, pal.hover);
                }
            }
            let t = Rect::new(card.x + 4.0, card.y + 4.0, cw - 8.0, th);
            let (a, set) = art(i);
            self.thumb(label, i, a, t, hot, 1.0, set);
            if shown {
                if sel {
                    self.ui.p.stroke_rrect(card.inset(0.75), 9.5, 1.5, pal.accent);
                }
                let c = if sel { pal.fg } else { pal.fg.with_alpha(0.78) };
                let parts = self.ui.p.wrap(text, 12.0, Weight::Regular, cw - 8.0, 3);
                let y0 = t.bottom() + 5.0 + (lines - parts.len().min(lines)) as f32 * 7.5;
                for (k, line) in parts.iter().enumerate() {
                    let lr = Rect::new(card.x + 3.0, y0 + k as f32 * 15.0, cw - 6.0, 15.0);
                    self.ui.p.text_in(line, lr, 12.0, Weight::Regular, c, HAlign::Center);
                }
                ui::note_control("option", text, card, sel);
                if self.ui.input.clicked(&card) && !sel {
                    *idx = i;
                    self.ui.changed = true;
                }
            }
        }
        self.adjust_index(r, idx, n);
        self.y += h + 3.0;
    }

    /// ← and → choose the neighboring option.
    pub(super) fn adjust_index(&mut self, r: Rect, idx: &mut usize, n: usize) {
        let k = self.row_keys(r);
        let new = idx.saturating_add_signed(k.adjust as isize).min(n.saturating_sub(1));
        if new != *idx {
            *idx = new;
            self.ui.changed = true;
        }
    }

    /// Color swatches and, at the end, a button to make a custom one with three sliders.
    pub(super) fn colors(
        &mut self,
        label: &str,
        desc: &str,
        v: &mut Rgba,
        colors: &[Rgba],
        art: Art,
        set: fn(&mut Config),
    ) -> bool {
        ui::control_context(label);
        let cw = colors.len() as f32 * 30.0 + 54.0;
        let right = if self.w < STACK_W { 0.0 } else { cw - 12.0 };
        let (h, below, ctl) = self.split(ROW_H, cw, (tr(label), tr(desc)), right, true);
        let (r, rest) = self.art_row(label, art, h, true, Some(ctl), set);
        let mut changed = false;
        let mut toggle_picker = false;
        if self.visible(h) {
            let text = Rect::new(rest.x, r.y, rest.w, h - below);
            self.labels(text, tr(label), tr(desc), right);
            // Below, from the left, in line with the text.
            let end = if below > 0.0 { rest.x + 16.0 + (colors.len() + 1) as f32 * 30.0 + 8.0 } else { r.right() };
            changed = self.ui.swatches(Rect::new(r.x, ctl.y, end - 46.0 - r.x, ctl.h), colors, v);
            toggle_picker = self.ui.own_color(Rect::new(end - 38.0, ctl.cy() - 11.0, 22.0, 22.0), colors, *v);
        }
        let k = self.row_keys(r);
        toggle_picker |= k.press;
        if k.adjust != 0 {
            let at = colors.iter().position(|c| c.to_hex() == v.to_hex()).unwrap_or(colors.len());
            let to = at.saturating_add_signed(k.adjust as isize);
            if to != at
                && let Some(c) = colors.get(to)
            {
                *v = *c;
                self.ui.changed = true;
                changed = true;
            }
        }
        self.y += h + 3.0;
        let mut open = self.picker.as_ref().is_some_and(|p| p.label == label);
        if toggle_picker {
            open = !open;
            *self.picker = open.then(|| Picker::new(label, *v));
        }
        if open {
            changed |= self.own_color_rows(label, v);
        }
        changed
    }

    pub(super) fn own_color_rows(&mut self, label: &str, v: &mut Rgba) -> bool {
        let mut hsl = match self.picker.as_ref() {
            Some(p) if p.hex == v.to_hex() => p.hsl,
            _ => v.to_hsl(),
        };
        let pct = |v: f32| i18n::percent(v * 100.0);
        let deg = |v: f32| format!("{}°", v.round());
        let h = &mut hsl;
        let mut changed = self.slider("Hue", "Red, yellow, green, blue…", &mut h[0], 0.0, 359.0, 1.0, &deg, None);
        changed |= self.slider("Intensity", "From gray to vivid", &mut h[1], 0.0, 1.0, 0.01, &pct, None);
        changed |= self.slider("Lightness", "From black to white", &mut h[2], 0.0, 1.0, 0.01, &pct, None);
        if changed {
            // As it is going to be saved (two digits per component).
            let c = Rgba::from_hsl(hsl[0], hsl[1], hsl[2]);
            *v = Rgba::parse(&c.to_hex()).unwrap_or(c);
        }
        *self.picker = Some(Picker { label: label.to_string(), hsl, hex: v.to_hex() });
        changed
    }

    pub(super) fn button(&mut self, label: &str, desc: &str, text: &str, art: Art) -> bool {
        ui::control_context(label);
        let text = tr(text);
        let bw = self.ui.p.measure(text, 13.0, Weight::Regular) + 32.0;
        let h = self.fit(ROW_H, tr(label), tr(desc), bw + 10.0, true);
        let (r, rest) = self.art_row(label, art, h, true, None, |_| {});
        let mut clicked = false;
        if self.visible(h) {
            self.labels(rest, tr(label), tr(desc), bw + 10.0);
            clicked = self.ui.button(Rect::new(r.right() - bw - 14.0, r.cy() - 15.0, bw, 30.0), text, false);
        }
        clicked |= self.row_keys(r).press;
        self.y += h + 3.0;
        clicked
    }

    /// How to read the drawings.
    pub(super) fn hint(&mut self) {
        self.y += 14.0;
        self.note("What each option changes is shown in color. Hover over a drawing to see it in action.");
        self.y -= 8.0;
    }

    pub(super) fn note(&mut self, text: &str) {
        let lines = self.ui.p.wrap(tr(text), 12.0, Weight::Regular, self.w - 16.0, 12);
        for l in lines {
            if self.visible(18.0) {
                self.ui.p.text_in(
                    &l,
                    Rect::new(self.x + 6.0, self.y, self.w - 12.0, 18.0),
                    12.0,
                    Weight::Regular,
                    self.ui.pal.fg_dim,
                    HAlign::Left,
                );
            }
            self.y += 18.0;
        }
        self.y += 4.0;
    }
}

/// What is specific to Termkyn.
impl Form<'_, '_, '_> {
    /// The logo, the name and the version.
    pub(super) fn brand(&mut self) {
        self.y += 14.0;
        let h = 92.0;
        let r = self.row_bg(h);
        if self.visible(h) {
            let pal = self.ui.pal;
            let p = &mut *self.ui.p;
            p.glyph("logo", Rect::new(r.x + 18.0, r.cy() - 28.0, 56.0, 56.0), Rgba::WHITE);
            let x = r.x + 92.0;
            p.text_in(
                "Termkyn",
                Rect::new(x, r.cy() - 25.0, r.w - 110.0, 28.0),
                20.0,
                Weight::Bold,
                pal.fg,
                HAlign::Left,
            );
            let v = trf!("Version {}", env!("CARGO_PKG_VERSION"));
            p.text_in(
                &v,
                Rect::new(x, r.cy() + 4.0, r.w - 110.0, 18.0),
                12.5,
                Weight::Regular,
                pal.fg_dim,
                HAlign::Left,
            );
        }
        self.y += h + 3.0;
    }

    /// An action and its keys. One click and they are changed.
    pub(super) fn shortcut(&mut self, a: Action, map: &Keymap, cfg: &mut Config) {
        let label = a.label();
        ui::control_context(label);
        let note = self.keys_ui.note.as_ref().filter(|(b, _)| *b == a).map(|(_, t)| t.clone()).unwrap_or_default();
        let waiting = self.keys_ui.waiting == Some(a);
        let keys = match map.of(a) {
            _ if waiting => tr("Press the keys…").to_string(),
            Some(c) => c.label(),
            None => tr("No shortcut").to_string(),
        };
        let kw = (self.ui.p.measure(&keys, 12.5, Weight::Regular) + 26.0).max(96.0);
        let own = cfg.keys.contains_key(a.id());
        let right = kw + 46.0;
        let h = self.fit(if note.is_empty() { 44.0 } else { 54.0 }, label, &note, right + 28.0, false);
        let r = self.row_bg(h);
        let k = self.row_keys(r);
        let mut press = k.press;
        if self.visible(h) {
            let pal = self.ui.pal;
            self.ui.p.glyph(a.glyph(), Rect::new(r.x + 14.0, r.cy() - 8.0, 16.0, 16.0), pal.fg.with_alpha(0.75));
            self.labels(Rect::new(r.x + 24.0, r.y, r.w - 24.0, r.h), label, &note, right);
            let b = Rect::new(r.right() - kw - 46.0, r.cy() - 14.0, kw, 28.0);
            let hot = self.ui.input.hover(&b) && self.ui.input.hover(&self.view);
            if waiting {
                self.ui.p.fill_rrect(b, 7.0, pal.accent.with_alpha(0.2));
                self.ui.p.stroke_rrect(b.inset(0.75), 6.5, 1.5, pal.accent);
            } else {
                self.ui.p.fill_rrect(b, 7.0, if hot { pal.pressed } else { pal.hover });
            }
            let ink = if map.of(a).is_some() || waiting { pal.fg } else { pal.fg_dim };
            self.ui.p.text_in(&keys, b, 12.5, Weight::Regular, ink, HAlign::Center);
            ui::note_control("shortcut", &keys, b, waiting);
            press |= self.ui.input.clicked(&b) && hot;
            if own {
                let back = Rect::new(r.right() - 38.0, r.cy() - 13.0, 26.0, 26.0);
                if self.ui.icon_button(back, "restart", None) {
                    cfg.keys.remove(a.id());
                    *self.keys_ui = KeysUi::default();
                    self.ui.changed = true;
                }
            }
        }
        if press {
            self.keys_ui.note = None;
            self.keys_ui.waiting = if waiting { None } else { Some(a) };
        }
        self.y += h + 3.0;
    }
}
