//! Painting the window: the background once, and after that only what changes.

use super::input::Spot;
use super::{App, Cmd, Dialog, Drag, Modal, Size, Tab};
use crate::actions::Action;
use crate::anim::ease_out_cubic;
use crate::chrome::{SHADOW_BLUR, SHADOW_DY, WinButton};
use crate::color::Rgba;
use crate::config::SideBar;
use crate::geom::Rect;
use crate::gfx::{HAlign, Painter, Res, again};
use crate::i18n::tr;
use crate::layout::{Node, PaneId};
use crate::menu::panel;
use crate::pane::{Hello, Pane};
use crate::text::{Fonts, Weight};
use crate::theme;
use crate::trf;
use crate::ui::{Key, note_control};
use crate::view::{Area, Canvas, Caret, Extras};
use std::time::Duration;
use termkyn_vt::term::Progress;
use tiny_skia::{Pixmap, PixmapMut};

/// What has to be redone.
#[derive(Default)]
pub struct Dirty {
    pub layout: bool,
    pub all: bool,
    pub bar: bool,
    pub text: bool,
    /// The scrollbars.
    pub bars: bool,
    /// Whatever floats.
    pub over: bool,
}

impl Dirty {
    pub fn everything(&mut self) {
        (self.all, self.bar, self.text, self.bars, self.over) = (true, true, true, true, true);
    }

    fn any(&self) -> bool {
        self.layout || self.all || self.bar || self.text || self.bars || self.over
    }
}

/// The window background with nothing on top. In the middle all columns are the same, so what
/// is kept is the sides (with the corners and the shadow) and one color per row.
#[derive(Default)]
pub struct Base {
    side: usize,
    w: usize,
    left: Vec<u8>,
    right: Vec<u8>,
    pub rows: Vec<[u8; 4]>,
}

impl Base {
    fn take(pm: &PixmapMut, side: usize) -> Base {
        let (w, h) = (pm.width() as usize, pm.height() as usize);
        // As far as something differs from the middle: the corners, and what shows of the shadow.
        let most = side.min(w / 2);
        let mut side = 0;
        for r in pm.as_ref().data().chunks_exact(w * 4) {
            let px = r.as_chunks::<4>().0;
            let differs = |x: &usize| px[*x] != px[w / 2] || px[w - 1 - x] != px[w / 2];
            side = (side..most).rev().find(differs).map_or(side, |x| x + 1);
        }
        let (mut left, mut right) = (Vec::with_capacity(side * h * 4), Vec::with_capacity(side * h * 4));
        let mut rows = Vec::with_capacity(h);
        for r in pm.as_ref().data().chunks_exact(w * 4) {
            left.extend_from_slice(&r[..side * 4]);
            right.extend_from_slice(&r[(w - side) * 4..]);
            let m = w / 2 * 4;
            rows.push([r[m], r[m + 1], r[m + 2], r[m + 3]]);
        }
        Base { side, w, left, right, rows }
    }

    /// Leaves `r` as if nothing had been drawn.
    fn restore(&self, pm: &mut PixmapMut, r: Area) {
        let (w, s) = (self.w, self.side);
        let r = r.meet(&Area::new(0, 0, w as i32, self.rows.len() as i32));
        if r.empty() {
            return;
        }
        let (x0, x1) = (r.x0 as usize, r.x1 as usize);
        for y in r.y0 as usize..r.y1 as usize {
            let row = &mut pm.data_mut()[y * w * 4..(y + 1) * w * 4];
            if x0 < s {
                let e = x1.min(s);
                row[x0 * 4..e * 4].copy_from_slice(&self.left[(y * s + x0) * 4..(y * s + e) * 4]);
            }
            let (a, b) = (x0.max(s), x1.min(w - s));
            if a < b {
                row[a * 4..b * 4].as_chunks_mut::<4>().0.fill(self.rows[y]);
            }
            if x1 > w - s {
                let a = x0.max(w - s);
                let k = y * s + a - (w - s);
                row[a * 4..x1 * 4].copy_from_slice(&self.right[k * 4..(k + x1 - a) * 4]);
            }
        }
    }
}

/// For how long the size of a pane is told after it changes, in seconds.
pub(super) const HINT: f64 = 1.0;

/// How far floating things stick out, because of the shadow.
pub(super) const HALO: f32 = 24.0;

/// What separates the tabs from the window edges: the same above, below and at the side.
pub(super) const TAB_GAP: f32 = 5.0;
/// The air on each side of a tab, and its corners.
const TAB_SIDE: f32 = 2.0;
const TAB_RADIUS: f32 = 8.0;
/// How narrow a tab gets before they start to scroll, and how wide with room to spare.
const TAB_W: (f32, f32) = (96.0, 240.0);
/// Size of its title.
const TAB_TEXT: f32 = 13.0;

fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

/// The same areas with none overlapping another: translucent things cannot be painted twice.
fn apart(mut l: Vec<Area>) -> Vec<Area> {
    let mut i = 0;
    while i < l.len() {
        match (i + 1..l.len()).find(|j| l[i].touches(&l[*j])) {
            Some(j) => {
                let other = l.swap_remove(j);
                l[i] = l[i].join(&other);
                i = 0;
            }
            None => i += 1,
        }
    }
    l
}

impl App {
    fn area(&self, r: &Rect) -> Area {
        let s = self.scale;
        let (a, b) = ((r.x * s).floor(), (r.y * s).floor());
        Area::new(a as i32, b as i32, (r.right() * s).ceil() as i32, (r.bottom() * s).ceil() as i32)
    }

    /// Lays out the panes and tells the programs if their size changed.
    fn layout(&mut self) {
        self.dirty.layout = false;
        // Panes may have come from another window, or left.
        self.make_fonts(false);
        let body = self.body();
        let (l, t, r, b) = self.paddings();
        let s = self.scale;
        let mut sizes = Vec::new();
        let mut told = false;
        self.dividers.clear();
        for (i, tab) in self.tabs.iter().enumerate() {
            let (places, lines) = if tab.zoomed { (vec![(tab.focus, body)], Vec::new()) } else { tab.root.place(body) };
            if i == self.active {
                self.dividers = lines;
            }
            for (id, rect) in places {
                let Some(p) = self.panes.get_mut(&id) else { continue };
                let m = self.sizes.of(p.grown).m;
                let (cw, ch) = (m.w, m.h);
                let (x0, y0) = (((rect.x + l) * s).round() as i32, ((rect.y + t) * s).round() as i32);
                let w = ((rect.right() - r) * s).floor() as i32 - x0;
                let h = ((rect.bottom() - b) * s).floor() as i32 - y0;
                let cols = (w.max(0) as usize / cw).clamp(2, 1000);
                let rows = (h.max(0) as usize / ch).clamp(1, 1000);
                let text = Area::new(x0, y0, x0 + (cols * cw) as i32, y0 + (rows * ch) as i32);
                let edge = (3.0 * s).ceil() as i32;
                let full = Area::new(
                    (rect.x * s).ceil() as i32 + edge,
                    (rect.y * s).ceil() as i32,
                    (rect.right() * s).floor() as i32 - (11.0 * s).ceil() as i32,
                    (rect.bottom() * s).floor() as i32 - edge,
                );
                if p.text != text || p.rect != rect {
                    p.view.forget();
                    (p.text, p.rect) = (text, rect);
                }
                (p.view.x, p.view.y) = (text.x0, text.y0);
                p.view.clip = Area::new(full.x0, text.y0, text.x1.max(full.x0), text.y1).meet(&Area::new(
                    full.x0,
                    full.y0,
                    full.x1.max(text.x1.min((rect.right() * s).floor() as i32)),
                    full.y1.max(full.y0),
                ));
                let cell = (cw as u16, ch as u16);
                let same = !p.term.set_cell_px(cell);
                if p.told != (cols, rows) {
                    // If it gets narrower, the welcome is rearranged before; if it gets wider, after.
                    let narrower = cols < p.term.cols();
                    if let Hello::Shown(s) = &mut p.hello
                        && narrower
                    {
                        s.fit(&mut p.term, cols);
                    }
                    p.term.resize(cols, rows);
                    if let Hello::Shown(s) = &mut p.hello
                        && !narrower
                    {
                        s.fit(&mut p.term, cols);
                    }
                    // Not while the window is still being placed.
                    told |= p.told != (0, 0) && i == self.active && id == tab.focus && self.now - p.born > 1.0;
                    p.told = (cols, rows);
                    p.selection = None;
                    p.found.clear();
                    p.found_now = None;
                    sizes.push((id, Size::of((cols, rows), (cw, ch))));
                } else if !same {
                    sizes.push((id, Size::of((cols, rows), (cw, ch))));
                }
            }
        }
        if told {
            self.hint = self.tabs.get(self.active).map(|t| (t.focus, self.now));
            self.dirty.over = true;
        }
        if !sizes.is_empty()
            && let Some(f) = &mut self.find
        {
            f.stale = true;
        }
        for (id, size) in sizes {
            let spawn = self.cmds.iter_mut().find_map(|c| match c {
                Cmd::Spawn { pane, size, .. } if *pane == id => Some(size),
                _ => None,
            });
            match spawn {
                Some(s) => *s = size,
                None => {
                    self.cmds.push(Cmd::Resize(id, size));
                    let Some(p) = self.panes.get_mut(&id) else { continue };
                    let reply = std::mem::take(&mut p.term.reply);
                    if !reply.is_empty() {
                        self.cmds.push(Cmd::Write(id, reply));
                    }
                }
            }
        }
    }

    /// What changed in the image since last time, in pixels.
    pub fn damage(&mut self) -> Vec<Area> {
        std::mem::take(&mut self.damage)
    }

    pub fn pixmap(&self) -> Option<&Pixmap> {
        self.pm.as_ref()
    }

    /// The window was shown as it is in its own image, which is no longer needed: it goes back to
    /// drawing on the ones lent to it. With a menu open it stays: each click has to be drawn at once,
    /// and there may be none to lend.
    pub fn drop_image(&mut self) {
        if self.modal.is_none() && self.damage.is_empty() {
            self.pm = None;
        }
    }

    /// The size of the window in pixels.
    pub fn pixels(&self) -> (u32, u32) {
        let px = |v: f32| (v * self.scale).round().max(1.0) as u32;
        (px(self.size.0), px(self.size.1))
    }

    /// Where the cursor is, to place the input method's little window.
    pub fn caret(&self) -> Option<Rect> {
        let p = self.current()?;
        let (x, y) = p.term.cursor();
        let (m, s) = (self.sizes.of(p.grown).m, self.scale);
        let (cw, ch) = (m.w as f32, m.h as f32);
        Some(Rect::new((p.text.x0 as f32 + x as f32 * cw) / s, (p.text.y0 as f32 + y as f32 * ch) / s, cw / s, ch / s))
    }

    /// When to draw again (`None`: when something happens). It can be “now”.
    pub fn next(&self, now: f64) -> Option<f64> {
        if self.dirty.any() || !self.damage.is_empty() {
            return Some(now);
        }
        let mut at: Option<f64> = None;
        let mut sooner = |t: f64| at = Some(at.map_or(t, |a: f64| a.min(t)));
        if self.moving && !self.over_moving(now) {
            return Some(now);
        }
        for id in self.visible() {
            let Some(p) = self.panes.get(&id) else { continue };
            if p.moving() || now - p.flash < 0.25 {
                return Some(now);
            }
            if p.term.sync.is_some() {
                sooner(now + 0.03);
            }
            if p.bar_on {
                sooner((p.moved_at + 1.2).max(now + 0.03));
            }
        }
        if matches!(self.drag, Some(Drag::Select(_))) {
            sooner(now + 0.03);
        }
        for t in [
            self.greetings_next(now),
            self.jobs_next(now),
            self.lives_next(now),
            self.secrets_next(now),
            self.suggest_next(now),
        ]
        .into_iter()
        .flatten()
        {
            sooner(t);
        }
        match &self.modal {
            Some(Modal::Menu(m)) if m.animating(now) => return Some(now),
            Some(Modal::Palette(p)) if p.animating(now) => return Some(now),
            Some(Modal::Ask(d)) if now - d.t0 < 0.2 => return Some(now),
            _ => {}
        }
        if let Some(t) = &self.toast {
            let age = now - t.t0;
            if !(0.2..t.stay()).contains(&age) {
                return Some(now);
            }
            sooner(t.t0 + t.stay());
        }
        if let Some((_, t0)) = self.hint {
            if now >= t0 + HINT {
                return Some(now);
            }
            sooner(t0 + HINT);
        }
        if let Some(f) = &self.find
            && f.stale
        {
            sooner(f.at + 0.15);
        }
        if self.tabs.iter().any(|t| self.tab_progress(t) == Some(Progress::Busy)) {
            sooner(now + 0.05);
        }
        // Until it is exactly in place: the last half pixel is drawn too.
        if self.tabs.iter().enumerate().any(|(i, t)| t.x != self.slot(i).x) {
            return Some(now);
        }
        if self.hover_spot.is_some_and(|s| self.tip_text(s).is_some()) && !self.tip_done && self.modal.is_none() {
            let t = self.hover_since + 0.55;
            if now < t + 0.2 {
                sooner(t);
            }
        }
        if let Some(t) = self.blink_next(now) {
            sooner(t);
        }
        at
    }

    /// Does the cursor blink? If so, since when: typing starts it over, so it shows while you type.
    fn blinks(&self) -> Option<f64> {
        let p = self.current().filter(|_| self.chrome.active)?;
        let on = p.term.modes.blink.unwrap_or(self.cfg.text.blink) && p.term.modes.cursor;
        on.then_some(p.typed_at)
    }

    fn blink_next(&self, now: f64) -> Option<f64> {
        let t0 = self.blinks()?;
        Some(t0 + (((now - t0) / 0.53).floor() + 1.0) * 0.53)
    }

    /// Places the panes and writes the welcome, if there is a program waiting for that to start: this way
    /// it does so while the window is drawn for the first time.
    pub fn settle(&mut self, now: f64) {
        let waits = self.cmds.iter().any(|c| matches!(c, Cmd::Spawn { .. }));
        if waits && self.size.0 > 0.0 {
            self.now = now;
            if self.dirty.layout {
                self.layout();
                self.point();
            }
            self.write_greetings();
        }
    }

    /// Draws whatever is needed on its own image. What changed is left in `damage`.
    pub fn render(&mut self, now: f64) {
        let (w, h) = self.pixels();
        let kept = self.pm.take().filter(|p| (p.width(), p.height()) == (w, h));
        let blank = kept.is_none();
        let Some(mut pm) = kept.or_else(|| Pixmap::new(w, h)) else { return };
        self.render_to(&mut pm.as_mut(), blank, now);
        self.pm = Some(pm);
    }

    /// The same on an image that has the previous frame, or nothing yet (`blank`).
    pub fn render_to(&mut self, pm: &mut PixmapMut, blank: bool, now: f64) {
        if blank {
            self.dirty.everything();
        }
        let dt = (now - self.last).clamp(0.0, 0.1) as f32;
        (self.last, self.now) = (now, now);
        if self.size.0 <= 0.0 || self.tabs.is_empty() {
            return;
        }
        if self.dirty.layout {
            self.layout();
            // The tab strip depends on how many there are.
            self.point();
        }
        if self.find.as_ref().is_some_and(|f| f.stale && now - f.at > 0.15) {
            let first = self.find.as_ref().is_some_and(|f| f.at < 0.0);
            self.search(first);
        }
        self.greetings(dt);
        self.jobs(dt);
        self.lives(dt);
        self.secrets(dt);
        self.suggest();
        if self.sizes.poll() {
            self.dirty.text = true;
        }
        let blink = self.blinks().is_none_or(|t0| ((now - t0) / 0.53) as u64 % 2 == 0);
        if blink != self.blink_on {
            self.blink_on = blink;
            self.dirty.text = true;
        }
        // The cursor is shown filled only where you are typing.
        let typing = self.chrome.active && self.modal.is_none() && !self.find_focused();
        if self.typing != typing {
            self.typing = typing;
            self.dirty.text = true;
        }
        // The administrator or remote machine line sits between the bar and the text.
        let warned = self.warning().map(|w| w.0);
        if self.warned != warned {
            (self.warned, self.dirty.all) = (warned, true);
        }
        // A menu that opens or closes changes which window button is lit, without the mouse moving.
        let lit = self.lit();
        if self.lit != lit {
            (self.lit, self.dirty.bar) = (lit, true);
        }
        // A tab's name changes for many reasons: the title, the command, the folder.
        let names: Vec<String> = (0..self.tabs.len()).map(|i| self.tab_title(i)).collect();
        if self.names != names {
            (self.names, self.dirty.bar) = (names, true);
        }
        self.autoscroll(dt);
        let smooth = self.cfg.text.smooth_cursor && self.cfg.general.animations && self.chrome.active;
        for id in self.visible() {
            let Some(p) = self.panes.get_mut(&id) else { continue };
            let m = self.sizes.of(p.grown).m;
            if p.tick(dt, (m.w, m.h), smooth, now) {
                self.dirty.text = true;
            }
            self.dirty.bars |= p.bar_on || now - p.moved_at < 1.6;
            let seen = ((p.term.view > 0).then(|| p.term.view_top()), p.frac.round() as i32);
            if std::mem::replace(&mut p.seen, seen) != seen {
                (self.dirty.over, self.dirty.text) = (true, true);
            }
            self.dirty.over |= now - p.flash < 0.3;
        }
        let mut res = std::mem::replace(&mut self.res, Res::new(Fonts::empty()));
        self.paint(pm, &mut res, dt);
        res.trim();
        self.res = res;
        // What is under the pointer may have changed without it moving: a new tab, a notice.
        if !self.damage.is_empty() && self.ui.pos.is_some() {
            self.point();
        }
        // What was picked in a menu may have changed something: left for the next frame.
        let title = self.tab_title(self.active);
        if title != self.title {
            self.title.clone_from(&title);
            self.cmds.push(Cmd::Title(title));
        }
    }

    fn paint(&mut self, pm: &mut PixmapMut, res: &mut Res, dt: f32) {
        let win = self.chrome.window(self.size.0, self.size.1);
        let full = Area::new(0, 0, pm.width() as i32, pm.height() as i32);
        let mut damage = Vec::new();
        if std::mem::take(&mut self.dirty.all) {
            self.paint_base(pm, res, win);
            self.panes.values_mut().for_each(|p| {
                p.view.forget();
                p.bar_key = 0;
            });
            self.over.clear();
            self.paint_lines(pm, res, None);
            damage.push(full);
            (self.dirty.bar, self.dirty.text, self.dirty.bars, self.dirty.over) = (true, true, true, true);
        }
        let mut touched = Vec::new();
        let text = std::mem::take(&mut self.dirty.text);
        if text {
            self.paint_text(pm, &mut touched);
        }
        // When scrolled up, new output does not change the text but does change how much history there
        // is.
        if std::mem::take(&mut self.dirty.bars) || text || !touched.is_empty() {
            self.paint_bars(pm, res, &mut touched);
        }
        let sliding = self.slide_tabs(dt);
        if std::mem::take(&mut self.dirty.bar) || sliding {
            self.paint_bar(pm, res, &mut touched);
        }
        // Whatever floats is redrawn if it changed, or if what is under it changed.
        let old = apart(self.over.iter().map(|r| self.area(r)).collect());
        let under = touched.iter().any(|t| old.iter().any(|o| o.touches(t)));
        let moving = self.over_moving(self.now);
        // And once more when it stops moving: the last frame may have been left half faded in.
        if std::mem::take(&mut self.dirty.over) || under || moving || self.moving {
            self.moving = moving;
            for r in &old {
                self.base.restore(pm, *r);
                for p in self.panes.values_mut() {
                    let ch = self.sizes.of(p.grown).m.h;
                    let shift = p.frac.round() as i32;
                    p.view.spoiled(r, ch, shift);
                    p.bar_key = 0;
                }
            }
            if !old.is_empty() {
                self.paint_lines(pm, res, Some(&old));
                self.paint_text(pm, &mut touched);
                self.paint_bars(pm, res, &mut touched);
                if old.iter().any(|r| r.y0 < self.area(&self.body()).y0) {
                    self.paint_bar(pm, res, &mut touched);
                }
            }
            self.over.clear();
            self.paint_over(pm, res, win);
            touched.extend(old);
            touched.extend(self.over.iter().map(|r| self.area(r)));
        }
        damage.extend(touched);
        damage.retain_mut(|d| {
            *d = d.meet(&full);
            !d.empty()
        });
        self.damage.extend(damage);
        if self.damage.len() > 64 {
            let all = self.damage.iter().fold(Area::default(), |a, b| a.join(b));
            self.damage = vec![all];
        }
    }

    /// The shadow, the background with its corners, and the border.
    fn paint_base(&mut self, pm: &mut PixmapMut, res: &mut Res, win: Rect) {
        let s = self.scale;
        pm.fill(tiny_skia::Color::TRANSPARENT);
        let (r, margin) = (self.chrome.radius(), self.chrome.margin());
        let k = self.cfg.look.shadow;
        if margin > 0.0 && k > 0.0 {
            let mut p = Painter::new(again(pm), s, res);
            let a = if self.pal.dark { 0.75 } else { 0.45 } * k * if self.chrome.active { 1.0 } else { 0.6 };
            p.shadow(win, r, SHADOW_BLUR, Rgba::BLACK.with_alpha(a), SHADOW_DY);
        }
        // The color of each row: the layers of the chosen style, one over another.
        let layers = theme::layers(&self.cfg, &self.pal);
        let (w, h) = (pm.width() as usize, pm.height() as usize);
        let (x0, y0) = ((win.x * s).round(), (win.y * s).round());
        let (x1, y1) = ((win.right() * s).round().min(w as f32), (win.bottom() * s).round().min(h as f32));
        let rad = r * s;
        for y in y0 as usize..y1 as usize {
            let t = (y as f32 + 0.5 - y0) / (y1 - y0).max(1.0);
            let mut c = [0.0f32; 4];
            for l in &layers {
                let k = clamp01((t - l[0].0) / (l[1].0 - l[0].0).max(0.001));
                let o = l[0].1.mix(l[1].1, k);
                for (c, v) in c.iter_mut().zip([o.b * o.a, o.g * o.a, o.r * o.a, o.a]) {
                    *c = v + *c * (1.0 - o.a);
                }
            }
            let px = c.map(|v| (clamp01(v) * 255.0).round() as u8);
            let row = &mut pm.data_mut()[y * w * 4..(y + 1) * w * 4];
            let (a, b) = (x0 as usize, x1 as usize);
            row[a * 4..b * 4].as_chunks_mut::<4>().0.iter_mut().enumerate().for_each(|(i, p)| {
                let fx = (a + i) as f32 + 0.5;
                let fy = y as f32 + 0.5;
                let dx = (x0 + rad - fx).max(fx - (x1 - rad)).max(0.0);
                let dy = (y0 + rad - fy).max(fy - (y1 - rad)).max(0.0);
                if dx <= 0.0 || dy <= 0.0 {
                    *p = px;
                    return;
                }
                let cov = clamp01(rad + 0.5 - (dx * dx + dy * dy).sqrt());
                for k in 0..4 {
                    p[k] = (f32::from(px[k]) * cov + f32::from(p[k]) * (1.0 - cov)).round() as u8;
                }
            });
        }
        if margin > 0.0 && self.pal.border.a > 0.0 {
            let mut p = Painter::new(again(pm), s, res);
            let line = 1.0_f32.max(1.0 / s);
            p.stroke_rrect(win.inset(line * 0.5), (r - 0.5).max(0.0), line, self.pal.border);
        }
        let side = (margin + r + SHADOW_BLUR * 2.5 + 4.0) * s;
        self.base = Base::take(pm, side.ceil() as usize);
        // The shadow may vary slightly across the width: make it exactly what will be put back later.
        self.base.restore(pm, Area::new(0, 0, w as i32, h as i32));
    }

    /// The lines between panes, and the one that tells where you are.
    fn paint_lines(&self, pm: &mut PixmapMut, res: &mut Res, only: Option<&[Area]>) {
        let mut p = Painter::new(again(pm), self.scale, res);
        let clips = only.map_or(vec![None], |o| o.iter().map(|a| Some(self.logical(a))).collect());
        let focus = self.tab().and_then(|t| self.panes.get(&t.focus)).map(|p| p.rect);
        let all = self.tab().is_some_and(|t| t.all);
        for c in clips {
            p.set_clip(c);
            for d in &self.dividers {
                let r = if all { d.line.inset_xy(-0.5, -0.5) } else { d.line };
                p.fill_rect(r, if all { self.pal.warn.with_alpha(0.9) } else { self.pal.separator });
                if let Some(f) = focus.filter(|_| !all) {
                    // The stretch that touches the pane being typed in, with the accent.
                    let near = f.inset_xy(-1.5, -1.5).intersect(&d.line);
                    if let Some(n) = near.filter(|n| n.w.max(n.h) > 3.0) {
                        p.fill_rect(n, self.pal.accent.with_alpha(0.85));
                    }
                }
            }
            if let Some((color, _)) = self.warning() {
                let b = self.body();
                p.fill_rect(Rect::new(b.x, b.y - 1.5, b.w, 1.5), color);
            }
        }
        p.set_clip(None);
    }

    fn logical(&self, a: &Area) -> Rect {
        let s = self.scale;
        Rect::new(a.x0 as f32 / s, a.y0 as f32 / s, (a.x1 - a.x0) as f32 / s, (a.y1 - a.y0) as f32 / s)
    }

    /// The color and name of what is worth keeping in mind: administrator or another machine.
    fn warning(&self) -> Option<(Rgba, &'static str)> {
        let p = self.current().filter(|_| self.cfg.commands.remote_color)?;
        if p.proc.root {
            Some((self.pal.bad, "shield"))
        } else {
            p.proc.remote.as_ref().map(|_| (self.pal.warn, "server"))
        }
    }

    fn paint_text(&mut self, pm: &mut PixmapMut, damage: &mut Vec<Area>) {
        let (w, h) = (pm.width() as i32, pm.height() as i32);
        let mut c = Canvas { data: pm.data_mut(), w, h };
        let focus = self.tab().map(|t| (t.focus, t.all));
        let window = self.chrome.active;
        for id in self.visible() {
            let on = focus.is_some_and(|(f, all)| f == id || all);
            let tones = self.tones(on);
            let Some(p) = self.panes.get_mut(&id) else { continue };
            // Halfway through a drawing the program asked to show whole: the previous one stays, if any.
            if p.view.intact() && p.term.sync.is_some_and(|t| t.elapsed() < Duration::from_millis(150)) {
                self.dirty.text = true;
                continue;
            }
            let style = self.cfg.text.cursor.asked(p.term.modes.shape);
            let width = (self.cfg.text.cursor_width * self.scale).round() as i32;
            let typing = on && window && self.modal.is_none() && self.find.as_ref().is_none_or(|f| f.pane != id);
            let shown = p.term.modes.cursor && p.ended.is_none() && (self.blink_on || !typing);
            let ink = p.term.ink();
            let ex = Extras {
                selection: p.selection.as_ref().filter(|s| !s.is_empty()),
                found: &p.found,
                found_now: p.found_now,
                hover: p.link.as_ref().map(|l| (l.start, l.end)),
                cursor: shown.then_some(Caret { style, width, focus: typing }),
                preedit: if typing { &self.preedit } else { "" },
                shift: p.frac.round() as i32,
                cursor_at: p.cursor_at(),
                live: &p.live.shines,
                mask: p.secret.shine.as_ref(),
                ghost: self.ghost.as_ref().filter(|g| g.pane == id && typing).map(|g| (g.shown.as_str(), g.show)),
                ink: &ink,
            };
            p.view.draw(&mut c, &p.term, self.sizes.of_mut(p.grown), &self.base.rows, &tones, &ex, damage);
        }
    }

    fn paint_bars(&mut self, pm: &mut PixmapMut, res: &mut Res, damage: &mut Vec<Area>) {
        let now = self.now;
        for id in self.visible() {
            let (Some(strip), Some(thumb), Some(p)) = (self.bar_strip(id), self.thumb(id), self.panes.get(&id)) else {
                continue;
            };
            let held = matches!(&self.drag, Some(Drag::Bar(i, _)) if *i == id);
            let hot = self.hover_bar == Some(id) || held;
            let age = (now - p.moved_at) as f32;
            let show = match self.cfg.r#use.scrollbar {
                _ if p.term.grid.history() == 0 || p.term.in_alt() => 0.0,
                SideBar::Never => 0.0,
                SideBar::Always => 1.0,
                SideBar::Auto if hot || p.term.view > 0 && age < 1.2 => 1.0,
                SideBar::Auto => clamp01(1.0 - (age - 1.2) / 0.4),
            };
            let fades = show > 0.0 && !hot && self.cfg.r#use.scrollbar == SideBar::Auto;
            let ticks: Vec<f32> = if show > 0.0 { self.ticks(p) } else { Vec::new() };
            let mut key = 1u64;
            let seen = [
                show.to_bits().into(),
                u64::from(hot) + u64::from(held),
                thumb.y.to_bits().into(),
                thumb.h.to_bits().into(),
                ticks.len() as u64,
                p.rect.x as u64,
            ];
            for v in seen.into_iter().chain(ticks.iter().map(|t| (t * 4000.0) as u64)) {
                key = (key ^ v).wrapping_mul(0x0100_0000_01b3).rotate_left(17) | 1;
            }
            let same = p.bar_key == key;
            if let Some(p) = self.panes.get_mut(&id) {
                (p.bar_key, p.bar_on) = (key, fades);
            }
            if same {
                continue;
            }
            let a = self.area(&strip);
            self.base.restore(pm, a);
            damage.push(a);
            if show > 0.0 {
                let mut q = Painter::new(again(pm), self.scale, res);
                q.alpha = show;
                let w = if hot { 7.0 } else { 4.0 };
                let x = strip.right() - w - 1.5;
                for t in &ticks {
                    q.fill_rect(Rect::new(x - 1.0, strip.y + (strip.h - 2.0) * t, w + 2.0, 2.0), self.pal.warn);
                }
                let ink = self.pal.fg.with_alpha(if held {
                    0.55
                } else if hot {
                    0.42
                } else {
                    0.28
                });
                q.fill_rrect(Rect::new(x, thumb.y, w, thumb.h), w * 0.5, ink);
            }
        }
    }

    /// Where the matches are, from 0 to 1.
    fn ticks(&self, p: &Pane) -> Vec<f32> {
        let (a, b) = p.term.grid.span();
        let n = (b - a).max(1) as f32;
        let mut v: Vec<f32> = p.found.iter().map(|m| (((m.0.0 - a) as f32 / n) * 400.0).round() / 400.0).collect();
        v.dedup();
        v
    }

    // ------------------------------------------------------------ the top bar

    /// The place of tab `i`.
    fn slot(&self, i: usize) -> Rect {
        let n = self.tabs.len().max(1) as f32;
        let w = (self.strip.w / n).clamp(TAB_W.0, TAB_W.1).min(self.strip.w.max(1.0));
        Rect::new(self.strip.x + i as f32 * w - self.tab_scroll, self.strip.y, w, self.strip.h)
    }

    /// Where the tabs go, between the window buttons.
    fn measure_strip(&mut self) {
        let win = self.chrome.window(self.size.0, self.size.1);
        let h = self.bar_h();
        let buttons = self.window_buttons(win);
        // Next to the window buttons, a bit more air than against the edge.
        let taken = if buttons.is_empty() { 0.0 } else { self.chrome.left_width(win).max(0.0) };
        let left = win.x + if taken > 0.0 { taken + 8.0 } else { TAB_GAP - TAB_SIDE };
        let right = buttons.iter().map(|(_, r)| r.x).filter(|x| *x >= left - 8.0).fold(win.right() - 6.0, f32::min);
        // The menu is always there; the “+”, as long as it leaves room for a tab.
        let room = right - 34.0 - left;
        self.roomy = room >= 94.0;
        self.strip = Rect::new(left, win.y, (room - if self.roomy { 34.0 } else { 0.0 }).max(20.0), h);
        let total = self.slot(0).w * self.tabs.len() as f32;
        let most = (total - self.strip.w).max(0.0);
        self.tab_scroll = self.tab_scroll.clamp(0.0, most);
        // The one in use is shown whole.
        let s = self.slot(self.active);
        if self.drag.is_none() && most > 0.0 {
            if s.x < self.strip.x {
                self.tab_scroll -= self.strip.x - s.x;
            } else if s.right() > self.strip.right() {
                self.tab_scroll += s.right() - self.strip.right();
            }
        }
    }

    fn window_buttons(&self, win: Rect) -> Vec<(WinButton, Rect)> {
        if self.dropdown || self.fullscreen { Vec::new() } else { self.chrome.buttons(win) }
    }

    fn slide_tabs(&mut self, dt: f32) -> bool {
        self.measure_strip();
        let mut moving = false;
        let held = match &self.drag {
            Some(Drag::Tab { id, moved: true, .. }) => Some(*id),
            _ => None,
        };
        for i in 0..self.tabs.len() {
            let to = self.slot(i);
            let anim = self.cfg.general.animations;
            let t = &mut self.tabs[i];
            t.w = to.w;
            if held == Some(t.id) {
                continue;
            }
            if t.x.is_nan() || !anim || (t.x - to.x).abs() < 0.5 {
                moving |= t.x != to.x && !t.x.is_nan();
                t.x = to.x;
            } else {
                t.x += (to.x - t.x) * (1.0 - (-dt * 24.0).exp());
                moving = true;
            }
        }
        moving
    }

    fn paint_bar(&mut self, pm: &mut PixmapMut, res: &mut Res, damage: &mut Vec<Area>) {
        self.buttons.retain(|(_, s)| {
            !matches!(s, Spot::Tab(_) | Spot::TabClose(_) | Spot::NewTab | Spot::Menu | Spot::Window(_))
        });
        let h = self.bar_h();
        if h <= 0.0 {
            return;
        }
        let win = self.chrome.window(self.size.0, self.size.1);
        let bar = Rect::new(win.x, win.y, win.w, h);
        let a = self.area(&bar);
        self.base.restore(pm, a);
        damage.push(a);
        let mut p = Painter::new(again(pm), self.scale, res);
        let pal = &self.pal;
        let warn = self.warning();
        if let Some((c, _)) = warn {
            let r = self.chrome.radius();
            p.set_clip(Some(Rect::new(bar.x, bar.y, bar.w, bar.h - 1.5)));
            p.fill_rrect(Rect::new(bar.x, bar.y, bar.w, bar.h + r * 2.0), r, c.with_alpha(0.13));
            p.set_clip(None);
        }
        let mut buttons = Vec::new();
        let fade = if self.chrome.active { 1.0 } else { 0.6 };
        p.set_clip(Some(self.strip));
        // The one being dragged, on top of the rest.
        let held = matches!(self.drag, Some(Drag::Tab { moved: true, .. }));
        let order = (0..self.tabs.len()).filter(|i| *i != self.active).chain([self.active]);
        for i in order {
            let t = &self.tabs[i];
            let cell = Rect::new(t.x, bar.y, t.w, bar.h);
            if !cell.intersects(&self.strip) {
                continue;
            }
            let pill = cell.inset_xy(TAB_SIDE, TAB_GAP);
            let on = i == self.active;
            let hot = matches!(self.hover_spot, Some(Spot::Tab(id) | Spot::TabClose(id)) if id == t.id);
            // All of them have a background, so that they are seen as tabs even when not in use.
            let (used, over, idle) = if pal.dark { (0.19, 0.115, 0.075) } else { (0.17, 0.095, 0.065) };
            if on {
                if held {
                    p.shadow(pill, TAB_RADIUS, 6.0, Rgba::BLACK.with_alpha(0.35), 2.0);
                    p.fill_rrect(pill, TAB_RADIUS, pal.bg.with_alpha(1.0));
                }
                p.fill_rrect(pill, TAB_RADIUS, pal.fg.with_alpha(used * (0.5 + fade * 0.5)));
            } else {
                p.fill_rrect(pill, TAB_RADIUS, pal.fg.with_alpha(if hot { over } else { idle }));
            }
            let mark = self.tab_mark(t);
            let mut x = pill.x + 13.0;
            if let Some(m) = &mark {
                self.paint_mark(&mut p, m, Rect::centered(x + 6.0, pill.cy(), 14.0, 14.0));
                x += 20.0;
            }
            let closing = hot || on && t.w > 110.0;
            let end = pill.right() - if closing { 31.0 } else { 12.0 };
            let ink = if on { pal.fg.fade(fade) } else { pal.fg_dim.fade(fade) };
            let title = self.tab_title(i);
            let shown = p.ellipsize(&title, TAB_TEXT, Weight::Regular, (end - x).max(0.0));
            p.text_in(
                &shown,
                Rect::new(x, pill.y, (end - x).max(0.0) + 1.0, pill.h),
                TAB_TEXT,
                Weight::Regular,
                ink,
                HAlign::Left,
            );
            note_control("tab", &title, pill, on);
            buttons.push((pill.intersect(&self.strip).unwrap_or(pill), Spot::Tab(t.id)));
            if closing {
                let r = Rect::centered(pill.right() - 16.0, pill.cy(), 22.0, 22.0);
                self.round_button(&mut p, r, "close", Spot::TabClose(t.id), 0.5, 0.7 * fade);
                if r.right() <= self.strip.right() {
                    buttons.push((r, Spot::TabClose(t.id)));
                }
            }
        }
        p.set_clip(None);
        let end = self.tabs.iter().map(|t| t.x + t.w).fold(0.0, f32::max).min(self.strip.right());
        let plus = Rect::centered(end + 18.0, bar.cy(), 28.0, 28.0);
        if self.roomy {
            self.round_button(&mut p, plus, "plus", Spot::NewTab, 0.55, 0.8 * fade);
            buttons.push((plus, Spot::NewTab));
        }
        let at = self.strip.right() + if self.roomy { 52.0 } else { 18.0 };
        let menu = Rect::centered(at, bar.cy(), 28.0, 28.0);
        self.round_button(&mut p, menu, "menu", Spot::Menu, 0.58, 0.8 * fade);
        buttons.push((menu, Spot::Menu));
        if let Some((c, g)) = warn {
            // Next to the menu, what it is.
            let r = Rect::centered(menu.x - 12.0, bar.cy(), 15.0, 15.0);
            if r.x > plus.right() {
                p.glyph(g, r, c);
            }
        }
        if !self.dropdown && !self.fullscreen {
            let mut input = self.ui.clone();
            if self.modal.is_some() {
                input.pos = None;
            }
            self.chrome.paint_buttons(&mut p, win, pal, &input);
            buttons.extend(self.window_buttons(win).into_iter().map(|(b, r)| (r, Spot::Window(b))));
        }
        drop(p);
        // At the very bottom of the list: whatever floats goes later, on top.
        buttons.append(&mut self.buttons);
        self.buttons = buttons;
        if warn.is_some() {
            let r = [a];
            self.paint_lines(pm, res, Some(&r));
        }
    }

    /// The window button under the mouse, and whether it is pressed.
    fn lit(&self) -> Option<(WinButton, bool)> {
        let (x, y) = self.ui.pos.filter(|_| self.modal.is_none())?;
        let win = self.chrome.window(self.size.0, self.size.1);
        let (b, r) = self.window_buttons(win).into_iter().find(|(_, r)| r.contains(x, y))?;
        Some((b, self.ui.down && self.ui.press_pos.is_some_and(|(x, y)| r.contains(x, y))))
    }

    pub(super) fn round_button(&self, p: &mut Painter, r: Rect, glyph: &str, s: Spot, size: f32, ink: f32) {
        let hot = self.hover_spot == Some(s);
        if hot {
            let held = self.pressed == Some(s);
            p.fill_rrect(r, r.h * 0.32, if held { self.pal.pressed } else { self.pal.hover });
        }
        let g = r.h * size;
        note_control("button", glyph, r, false);
        p.glyph(glyph, Rect::centered(r.cx(), r.cy(), g, g), self.pal.fg.with_alpha(if hot { 1.0 } else { ink }));
    }

    fn tab_mark(&self, t: &Tab) -> Option<Mark> {
        if let Some(p) = self.tab_progress(t) {
            return Some(Mark::Progress(p));
        }
        let panes: Vec<&Pane> = t.root.leaves().iter().filter_map(|id| self.panes.get(id)).collect();
        if panes.iter().any(|p| p.alert) {
            return Some(Mark::Alert);
        }
        let f = self.panes.get(&t.focus)?;
        if f.proc.root && self.cfg.commands.remote_color {
            return Some(Mark::Glyph("shield", self.pal.bad));
        }
        if f.proc.remote.is_some() && self.cfg.commands.remote_color {
            return Some(Mark::Glyph("server", self.pal.warn));
        }
        None
    }

    fn paint_mark(&self, p: &mut Painter, m: &Mark, r: Rect) {
        let pal = &self.pal;
        let (cx, cy) = (r.cx(), r.cy());
        let tau = std::f32::consts::TAU;
        match m {
            Mark::Alert => p.fill_circle(cx, cy, 4.0, pal.accent),
            Mark::Glyph(g, c) => p.glyph(g, r, *c),
            Mark::Progress(v) => {
                let (color, k, from) = match v {
                    Progress::Percent(n) => (pal.accent, f32::from(*n) / 100.0, 0.0),
                    Progress::Error(n) => (pal.bad, (f32::from(*n) / 100.0).max(0.25), 0.0),
                    Progress::Paused(n) => (pal.warn, (f32::from(*n) / 100.0).max(0.25), 0.0),
                    Progress::Busy => (pal.accent, 0.28, (self.now * 1.1).fract() as f32),
                };
                p.arc(cx, cy, 5.5, 0.0, tau, 2.2, pal.fg.with_alpha(0.16));
                if k > 0.0 {
                    p.arc(cx, cy, 5.5, from * tau - tau / 4.0, k.min(1.0) * tau, 2.2, color);
                }
            }
        }
    }

    // ------------------------------------------------------------ whatever floats

    fn over_moving(&self, now: f64) -> bool {
        let tip = self.hover_since + 0.55;
        self.toast.is_some()
            || self.hint.is_some()
            || self.visible().iter().any(|id| self.panes.get(id).is_some_and(|p| now - p.flash < 0.3))
            || match &self.modal {
                Some(Modal::Menu(m)) => m.animating(now),
                Some(Modal::Palette(p)) => p.animating(now),
                Some(Modal::Ask(d)) => now - d.t0 < 0.2,
                _ => false,
            }
            || self.hover_spot.is_some() && !self.tip_done && (tip..tip + 0.3).contains(&now)
    }

    fn paint_over(&mut self, pm: &mut PixmapMut, res: &mut Res, win: Rect) {
        self.buttons.retain(|(_, s)| {
            matches!(s, Spot::Tab(_) | Spot::TabClose(_) | Spot::NewTab | Spot::Menu | Spot::Window(_))
        });
        let mut p = Painter::new(again(pm), self.scale, res);
        // Nothing leaves the window: the corners belong to the shadow.
        p.set_clip(Some(win.inset(1.0)));
        for id in self.visible() {
            self.paint_return(&mut p, id);
            self.paint_job(&mut p, id);
            self.paint_party(&mut p, id);
            self.paint_flash(&mut p, id);
        }
        self.paint_toolbar(&mut p);
        self.paint_find(&mut p);
        self.paint_size(&mut p);
        self.paint_toast(&mut p, win);
        if self.modal.is_none() {
            self.paint_tip(&mut p, win);
        }
        let anim = self.cfg.general.animations;
        let now = self.now;
        let pal = self.pal.clone();
        let mut pick = None;
        let mut choice = None;
        let mut answer = None;
        let mut modal = self.modal.take();
        let input = std::mem::take(&mut self.ui);
        match &mut modal {
            Some(Modal::Menu(m)) => {
                pick = m.frame(&mut p, &pal, &input, now, anim);
                self.over.push(m.rect().inset(-HALO));
            }
            Some(Modal::Palette(c)) => {
                let before = c.rect();
                choice = c.frame(&mut p, &pal, &input, now, anim);
                self.over.push(before.union(&c.rect()).inset(-HALO));
            }
            Some(Modal::Ask(d)) => answer = self.paint_ask(&mut p, d, &input, win),
            Some(Modal::Links(list, typed)) => self.paint_links(&mut p, list, typed),
            None => {}
        }
        self.ui = input;
        self.ui.end_frame();
        p.set_clip(None);
        drop(p);
        self.modal = modal;
        if let Some(k) = pick {
            self.modal = None;
            self.dirty.over = true;
            self.pick(k);
        }
        if let Some(c) = choice {
            self.modal = None;
            self.dirty.over = true;
            if let Ok(c) = c {
                self.choose(c);
            }
        }
        if let Some(yes) = answer {
            self.dirty.over = true;
            if let Some(Modal::Ask(d)) = self.modal.take().filter(|_| yes) {
                self.finish(d.then, d.field.map(|f| f.text));
            }
        }
        self.dirty.text |= self.modal.is_none() && self.dirty.over;
    }

    /// The button to go back to the end, at the bottom right, while looking at what came before.
    fn paint_return(&mut self, p: &mut Painter, id: PaneId) {
        let Some(pane) = self.panes.get(&id).filter(|p| p.term.view > 0 && !p.term.in_alt()) else { return };
        let r = pane.rect;
        if pane.rect.w > 120.0 && pane.rect.h > 80.0 {
            let b = Rect::new(r.right() - 48.0, r.bottom() - 44.0, 32.0, 32.0);
            panel(p, &self.pal, b, 16.0);
            self.round_button(p, b, "arrow-down", Spot::ToBottom(id), 0.5, 0.85);
            self.buttons.push((b, Spot::ToBottom(id)));
            self.over.push(b.inset(-HALO));
        }
    }

    fn paint_flash(&mut self, p: &mut Painter, id: PaneId) {
        let Some(pane) = self.panes.get(&id) else { return };
        let age = (self.now - pane.flash) as f32;
        if age < 0.25 {
            p.fill_rect(pane.rect, self.pal.fg.with_alpha(0.16 * (1.0 - age / 0.25)));
            self.over.push(pane.rect);
        }
    }

    /// The buttons of the command under the pointer.
    fn paint_toolbar(&mut self, p: &mut Painter) {
        let Some((id, c)) = self.hover_command.filter(|_| self.modal.is_none() && self.drag.is_none()) else { return };
        let Some(pane) = self.panes.get(&id) else { return };
        let Some((line, ..)) = pane.term.command_lines(c) else { return };
        let top = pane.term.view_top();
        if line < top || line >= top + pane.term.rows() {
            return;
        }
        let s = self.scale;
        let ch = self.sizes.of(pane.grown).m.h as f32 / s;
        let y = (pane.text.y0 as f32 + pane.frac.round()) / s + (line - top) as f32 * ch;
        let h = 28.0;
        let r = Rect::new(pane.rect.right() - 16.0 - 60.0, (y + ch * 0.5 - h * 0.5).max(pane.rect.y + 1.0), 60.0, h);
        panel(p, &self.pal, r, 9.0);
        let spots = [("copy-out", Spot::CopyOutput(id, c)), ("repeat", Spot::Again(id, c))];
        for (i, (g, spot)) in spots.into_iter().enumerate() {
            let b = Rect::new(r.x + 3.0 + i as f32 * 27.0, r.y + 2.0, 27.0, h - 4.0);
            self.round_button(p, b, g, spot, 0.62, 0.8);
            self.buttons.push((b, spot));
        }
        self.over.push(r.inset(-HALO));
    }

    fn paint_find(&mut self, p: &mut Painter) {
        let Some(f) = &self.find else { return };
        let Some(pane) = self.panes.get(&f.pane).filter(|p| self.visible().contains(&p.id)) else { return };
        // In a very narrow pane it sticks out at the side: otherwise there is no room to type.
        let body = self.body();
        let w = (pane.rect.w - 16.0).clamp(250.0, 340.0).min(body.w - 16.0);
        let x = (pane.rect.right() - w - 14.0).max(body.x + 8.0).min(body.right() - w - 8.0);
        let r = Rect::new(x, pane.rect.y + 6.0, w, 42.0);
        panel(p, &self.pal, r, 11.0);
        self.buttons.push((r, Spot::Panel));
        p.glyph("search", Rect::new(r.x + 13.0, r.cy() - 8.0, 16.0, 16.0), self.pal.fg_dim);
        let n = pane.found.len();
        let count = match pane.found_now {
            Some(i) => trf!("{} of {}", i + 1, n),
            None if f.field.text.is_empty() => String::new(),
            None => tr("None##when searching").into(),
        };
        let bx = r.right() - 3.0 * 28.0 - 6.0;
        let mut cw = p.measure(&count, 12.0, Weight::Regular);
        let room = |cw: f32| bx - cw - 18.0 - r.x - 38.0;
        // What is typed comes before the count.
        if room(cw) < 90.0 {
            cw = 0.0;
        }
        let count = if cw > 0.0 { count } else { String::new() };
        let color = if n == 0 { self.pal.bad } else { self.pal.fg_dim };
        p.text_in(&count, Rect::new(bx - cw - 8.0, r.y, cw + 1.0, r.h), 12.0, Weight::Regular, color, HAlign::Right);
        let fr = Rect::new(r.x + 38.0, r.y + 8.0, room(cw), r.h - 16.0);
        f.field.draw(p, &self.pal, fr, 13.5, tr("Search"), self.modal.is_none() && self.chrome.active);
        let spots = [("chevron-up", Spot::FindPrev), ("chevron-down", Spot::FindNext), ("close", Spot::FindClose)];
        for (i, (g, s)) in spots.into_iter().enumerate() {
            let b = Rect::new(bx + i as f32 * 28.0, r.cy() - 13.0, 26.0, 26.0);
            self.round_button(p, b, g, s, 0.56, 0.8);
            self.buttons.push((b, s));
        }
        self.over.push(r.inset(-HALO));
    }

    /// How many columns and rows fit, in the middle of the pane, for a moment after it changes.
    fn paint_size(&mut self, p: &mut Painter) {
        let Some((id, t0)) = self.hint else { return };
        let left = (t0 + HINT - self.now) as f32 / 0.15 + 1.0;
        let Some(pane) = self.panes.get(&id).filter(|_| left > 0.0 && self.visible().contains(&id)) else {
            self.hint = None;
            return;
        };
        let text = format!("{} × {}", pane.term.cols(), pane.term.rows());
        let w = p.measure(&text, 15.0, Weight::Regular).ceil() + 36.0;
        let r = Rect::new((pane.rect.cx() - w * 0.5).round(), (pane.rect.cy() - 20.0).round(), w, 40.0);
        p.alpha = clamp01(left);
        panel(p, &self.pal, r, 12.0);
        p.text_in(&text, r, 15.0, Weight::Regular, self.pal.fg, HAlign::Center);
        p.alpha = 1.0;
        self.over.push(r.inset(-HALO));
    }

    fn paint_toast(&mut self, p: &mut Painter, win: Rect) {
        let Some(t) = &self.toast else { return };
        let (age, end) = ((self.now - t.t0) as f32, t.stay() as f32 + 0.25);
        if age > end {
            self.toast = None;
            return;
        }
        let a = ease_out_cubic(clamp01(age / 0.14)).min(clamp01((end - age) / 0.25));
        let lines = p.wrap(&t.text, 13.0, Weight::Regular, (win.w - 82.0).clamp(80.0, 520.0), 4);
        let w = lines.iter().map(|l| p.measure(l, 13.0, Weight::Regular)).fold(0.0, f32::max) + 58.0;
        let h = 36.0 + 18.0 * (lines.len().max(1) - 1) as f32;
        let r = Rect::new((win.cx() - w * 0.5).round(), win.bottom() - 22.0 - h + (1.0 - a) * 6.0, w.ceil(), h);
        p.alpha = a;
        panel(p, &self.pal, r, 18.0);
        p.glyph(
            t.glyph,
            Rect::new(r.x + 15.0, r.cy() - 8.0, 16.0, 16.0),
            self.pal.accent_text(Rgba::rgb8(0x27, 0x28, 0x2e)),
        );
        for (i, l) in lines.iter().enumerate() {
            let row = Rect::new(r.x + 39.0, r.y + 9.0 + 18.0 * i as f32, r.w - 50.0, 18.0);
            p.text_in(l, row, 13.0, Weight::Regular, self.pal.fg, HAlign::Left);
        }
        p.alpha = 1.0;
        self.over.push(r.inset(-HALO));
    }

    /// What a button that is only a drawing is called.
    fn tip_text(&self, s: Spot) -> Option<String> {
        let action = |a: Action| {
            let keys = self.keys.of(a).map(|c| format!("  {}", c.label())).unwrap_or_default();
            Some(format!("{}{keys}", a.label()))
        };
        match s {
            Spot::NewTab => action(Action::NewTab),
            Spot::Menu => Some(tr("Menu").into()),
            Spot::CopyOutput(..) => Some(tr("Copy the output").into()),
            Spot::Again(..) => Some(tr("Run the command again").into()),
            Spot::ToBottom(_) => action(Action::Bottom),
            Spot::HideJob(_) => Some(tr("Hide").into()),
            Spot::Tab(id) => {
                let i = self.tabs.iter().position(|t| t.id == id)?;
                let t = self.tab_title(i);
                (self.res_width(&t) > self.tabs[i].w - 50.0).then_some(t)
            }
            _ => None,
        }
    }

    /// A rough estimate, to avoid measuring with the font outside of drawing.
    fn res_width(&self, t: &str) -> f32 {
        t.chars().count() as f32 * 6.9
    }

    fn paint_tip(&mut self, p: &mut Painter, win: Rect) {
        let Some(s) = self.hover_spot.filter(|_| !self.tip_done && self.drag.is_none()) else { return };
        let age = (self.now - self.hover_since) as f32 - 0.55;
        if age < 0.0 {
            return;
        }
        let Some(r) = self.buttons.iter().rev().find(|(_, t)| *t == s).map(|(r, _)| *r) else { return };
        let Some(text) = self.tip_text(s) else { return };
        let text = p.ellipsize(&text, 12.0, Weight::Regular, (win.w - 40.0).min(520.0));
        let w = p.measure(&text, 12.0, Weight::Regular) + 20.0;
        let x = (r.cx() - w * 0.5).clamp(win.x + 6.0, (win.right() - w - 6.0).max(win.x + 6.0));
        let below = r.bottom() + 7.0;
        let y = if below + 28.0 > win.bottom() - 4.0 { r.y - 35.0 } else { below };
        let t = Rect::new(x.round(), y.round(), w.round(), 28.0);
        p.alpha = if self.cfg.general.animations { clamp01(age / 0.12) } else { 1.0 };
        panel(p, &self.pal, t, 8.0);
        p.text_in(&text, t, 12.0, Weight::Regular, self.pal.fg, HAlign::Center);
        p.alpha = 1.0;
        self.over.push(t.inset(-HALO));
    }

    fn paint_links(&mut self, p: &mut Painter, list: &[(String, termkyn_vt::select::Link)], typed: &str) {
        let Some(pane) = self.current() else { return };
        let s = self.scale;
        let m = self.sizes.of(pane.grown).m;
        let (cw, ch) = (m.w as f32 / s, m.h as f32 / s);
        let top = pane.term.view_top();
        let rect = pane.rect;
        for (name, l) in list.iter().filter(|(n, _)| n.starts_with(typed)) {
            let (line, col) = l.start;
            if line < top || line >= top + pane.term.rows() {
                continue;
            }
            let w = p.measure(&name.to_uppercase(), 12.0, Weight::Bold) + 10.0;
            let x = pane.text.x0 as f32 / s + col as f32 * cw - 2.0;
            let y = (pane.text.y0 as f32 + pane.frac) / s + (line - top) as f32 * ch;
            let r = Rect::new(x, y + ch * 0.5 - 9.0, w, 18.0);
            p.fill_rrect(r.translate(0.0, 1.0), 5.0, Rgba::BLACK.with_alpha(0.35));
            p.fill_rrect(r, 5.0, self.pal.accent);
            p.text_in(&name.to_uppercase(), r, 12.0, Weight::Bold, self.pal.on_accent, HAlign::Center);
        }
        self.over.push(rect);
    }

    /// A question. Returns the answer.
    fn paint_ask(&mut self, p: &mut Painter, d: &mut Dialog, input: &crate::ui::Input, win: Rect) -> Option<bool> {
        let pal = &self.pal;
        let mut out = None;
        if let Some(f) = &mut d.field {
            f.edit(&input.typed);
        }
        for k in &input.keys {
            match k {
                Key::Escape => out = Some(false),
                Key::Enter => out = Some(d.focus_yes),
                Key::Tab | Key::BackTab => d.focus_yes = !d.focus_yes,
                Key::Left | Key::Right if d.field.is_none() => d.focus_yes = !d.focus_yes,
                _ => {}
            }
        }
        let w = 430.0_f32.min(win.w - 24.0);
        let inner = w - 44.0;
        let lines: Vec<String> = d.text.iter().flat_map(|t| p.wrap(t, 13.0, Weight::Regular, inner, 4)).collect();
        let sample: Vec<&str> = d.sample.iter().flat_map(|s| s.lines()).collect();
        let sh = if sample.is_empty() { 0.0 } else { sample.len() as f32 * 19.0 + 30.0 };
        let fh = if d.field.is_some() { 50.0 } else { 0.0 };
        let h = 56.0 + lines.len() as f32 * 19.0 + sh + fh + 62.0;
        let t =
            if self.cfg.general.animations { ease_out_cubic(clamp01((self.now - d.t0) as f32 / 0.15)) } else { 1.0 };
        p.alpha = t;
        let r = Rect::new((win.cx() - w * 0.5).round(), (win.y + (win.h - h) * 0.38).round().max(win.y + 6.0), w, h);
        // What is behind gets dimmed: now it is time to answer.
        p.fill_rrect(win, self.chrome.radius(), Rgba::BLACK.with_alpha(0.28));
        let r = r.translate(0.0, (1.0 - t) * 8.0);
        panel(p, pal, r, 14.0);
        p.text_in(&d.title, Rect::new(r.x + 22.0, r.y + 16.0, inner, 28.0), 16.0, Weight::Bold, pal.fg, HAlign::Left);
        let mut y = r.y + 50.0;
        for l in &lines {
            p.text_in(l, Rect::new(r.x + 22.0, y, inner, 19.0), 13.0, Weight::Regular, pal.fg_dim, HAlign::Left);
            y += 19.0;
        }
        if !sample.is_empty() {
            let b = Rect::new(r.x + 22.0, y + 10.0, inner, sh - 16.0);
            p.fill_rrect(b, 8.0, pal.field);
            for (i, l) in sample.iter().enumerate() {
                let l: String = l.chars().map(|c| if c.is_control() { ' ' } else { c }).take(200).collect();
                let lr = Rect::new(b.x + 12.0, b.y + 7.0 + i as f32 * 19.0, b.w - 24.0, 19.0);
                let l = p.ellipsize(&l, 12.5, Weight::Regular, lr.w);
                p.text_in(&l, lr, 12.5, Weight::Regular, pal.fg, HAlign::Left);
            }
        }
        if let Some(f) = &d.field {
            let b = Rect::new(r.x + 22.0, y + 10.0, inner, 36.0);
            p.fill_rrect(b, 9.0, pal.field);
            p.stroke_rrect(b, 9.0, 1.5, pal.accent);
            f.draw(p, pal, b.inset_xy(12.0, 4.0), 13.5, "", true);
        }
        let yw = (p.measure(&d.yes, 13.0, Weight::Regular) + 36.0).max(96.0);
        let no = tr("Cancel");
        let nw = (p.measure(no, 13.0, Weight::Regular) + 36.0).max(96.0);
        let by = r.bottom() - 48.0;
        let yes = Rect::new(r.right() - 20.0 - yw, by, yw, 32.0);
        let cancel = Rect::new(yes.x - 10.0 - nw, by, nw, 32.0);
        for (b, text, main) in [(yes, d.yes.as_str(), true), (cancel, no, false)] {
            let hot = input.hover(&b);
            let (bg, ink) = match (main, d.danger) {
                (true, true) => (pal.bad.darken(if pal.dark { 0.25 } else { 0.0 }), Rgba::WHITE),
                (true, false) => (pal.accent, pal.on_accent),
                _ => (pal.hover, pal.fg),
            };
            p.fill_rrect(b, 9.0, if hot { bg.mix(pal.fg.with_alpha(bg.a), 0.14) } else { bg });
            if d.focus_yes == main && d.field.is_none() {
                p.stroke_rrect(b.inset(-2.5), 11.0, 1.5, pal.accent.with_alpha(0.8));
            }
            p.text_in(text, b.inset_xy(6.0, 0.0), 13.0, Weight::Regular, ink, HAlign::Center);
            note_control("button", text, b, false);
            if input.clicked(&b) {
                out = Some(main);
            }
        }
        p.alpha = 1.0;
        self.over.push(win);
        out
    }

    // ------------------------------------------------------------ for the program

    /// The open tabs, to open them again next time: folder and name.
    pub fn session(&self) -> Vec<(String, Option<String>)> {
        let one = |t: &Tab| self.panes.get(&t.focus).map(|p| (p.folder(), t.name.clone()));
        self.tabs.iter().filter_map(one).collect()
    }

    /// How many panes does the visible tab have?
    pub fn shown(&self) -> usize {
        self.tab().map_or(0, |t| match &t.root {
            Node::Leaf(_) => 1,
            n => n.leaves().len(),
        })
    }
}

enum Mark {
    Progress(Progress),
    Alert,
    Glyph(&'static str, Rgba),
}
