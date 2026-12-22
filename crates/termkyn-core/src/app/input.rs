//! The keyboard and the mouse.

use super::{App, Cmd, Drag, Edge, Modal, Pointer, Then};
use crate::actions::Action;
use crate::chrome::{Hit, ResizeEdge, WinButton};
use crate::geom::Rect;
use crate::i18n::tr;
use crate::layout::{Dir, PaneId};
use crate::links::{self, Target, existing};
use crate::ui;
use termkyn_vt::keys::{self, Button, Input, Key, Kind, Mods, Mouse};
use termkyn_vt::select::{Link, SelectMode, Selection};
use termkyn_vt::term::{MouseMode, Shell};

/// What can be clicked in the bar and in what floats over the panes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Tab(u64),
    TabClose(u64),
    NewTab,
    Menu,
    Window(WinButton),
    FindPrev,
    FindNext,
    FindClose,
    /// The rest of the search box: it does nothing, but it is not terminal text.
    Panel,
    CopyOutput(PaneId, u32),
    Again(PaneId, u32),
    Header(PaneId, u32),
    ToBottom(PaneId),
    /// The close button of a job's card.
    HideJob(PaneId),
}

/// How far you have to move for a click to become a drag.
const SLOP: f32 = 4.0;

impl App {
    /// A key. What it types comes in `i.text`.
    pub fn key(&mut self, i: &Input, now: f64) {
        self.now = now;
        let was = self.mods;
        self.mods = i.mods;
        if was.ctrl != i.mods.ctrl {
            self.point();
        }
        if i.kind == Kind::Release {
            if self.modal.is_none() && !self.find_focused() {
                self.send(i);
            }
            return;
        }
        if matches!(i.key, Key::Modifier(_)) {
            self.send(i);
            return;
        }
        if self.cfg.r#use.hide_mouse && self.ui.pos.is_some() && !self.hidden_pointer && !i.text.is_empty() {
            self.hidden_pointer = true;
        }
        if self.modal.is_some() {
            if let Some(Modal::Links(..)) = self.modal {
                self.link_key(i);
                return;
            }
            // Pasting also works inside a text box.
            if matches!(self.keys.find(i), Some(Action::Paste)) || i.mods.ctrl && i.key == Key::Char('v') {
                self.cmds.push(Cmd::Ask { primary: false });
                return;
            }
            self.feed_ui(i);
            self.dirty.over = true;
            self.render(now);
            return;
        }
        let action = self.keys.find(i);
        if self.find_focused() {
            if action.is_none_or(|_| !i.text.is_empty() && !i.mods.ctrl && !i.mods.alt) {
                self.find_key(i);
                return;
            }
            if action == Some(Action::Find) {
                self.close_find();
                return;
            }
        }
        if action.is_some_and(|a| self.act(a)) {
            return;
        }
        let c = i.key == Key::Char('c') || i.base == Some('c') && !i.key_is_latin();
        let v = i.key == Key::Char('v') || i.base == Some('v') && !i.key_is_latin();
        if self.cfg.r#use.smart_copy && i.mods.ctrl && !i.mods.shift && !i.mods.alt && !i.mods.logo {
            if c && self.copy() {
                return;
            }
            // In a program, Ctrl+V can be something else: it is only taken while a command is being typed.
            if v && self
                .current()
                .is_some_and(|p| matches!(p.term.shell, Shell::Input(..)) && p.term.kitty_flags() == 0)
            {
                self.cmds.push(Cmd::Ask { primary: false });
                return;
            }
        }
        if i.key == Key::Enter && self.current().is_some_and(|p| p.ended.is_some()) {
            if let Some(id) = self.tab().map(|t| t.focus) {
                self.remove_pane(id);
            }
            return;
        }
        if self.accept(i) {
            return;
        }
        self.send(i);
    }

    /// Sends the key to the programs that are listening.
    fn send(&mut self, i: &Input) {
        let now = self.now;
        for id in self.targets() {
            let Some(p) = self.panes.get_mut(&id).filter(|p| p.ended.is_none()) else { continue };
            let b = keys::encode(i, &p.term.modes, p.term.kitty_flags());
            if b.is_empty() {
                continue;
            }
            if i.kind != Kind::Release && !matches!(i.key, Key::Modifier(_)) {
                p.typed_at = now;
                let moved = p.to_bottom();
                let had = p.selection.take().is_some();
                self.dirty.text |= moved || had;
                p.secret.typed(&b, now);
            }
            self.cmds.push(Cmd::Write(id, b));
        }
        if !self.blink_on {
            self.blink_on = true;
            self.dirty.text = true;
        }
    }

    /// Text that arrived whole (from an input method).
    pub fn commit(&mut self, text: &str, now: f64) {
        self.now = now;
        self.preedit.clear();
        self.dirty.text = true;
        if self.modal.is_some() || self.find_focused() {
            self.ui.type_str(text);
            self.dirty.over = true;
            if self.modal.is_none() {
                self.find_typed();
            }
            self.render(now);
            return;
        }
        for id in self.targets() {
            if let Some(p) = self.panes.get_mut(&id) {
                p.typed_at = now;
                p.to_bottom();
                p.selection = None;
                p.secret.typed(text.as_bytes(), now);
            }
            self.cmds.push(Cmd::Write(id, text.as_bytes().to_vec()));
        }
    }

    /// What is being composed, not confirmed yet.
    pub fn compose(&mut self, text: &str) {
        if self.preedit != text {
            self.preedit = text.into();
            self.dirty.text = true;
            self.dirty.over |= self.modal.is_some() || self.find.is_some();
        }
    }

    fn feed_ui(&mut self, i: &Input) {
        let m = i.mods;
        let k = match i.key {
            Key::Up => ui::Key::Up,
            Key::Down => ui::Key::Down,
            Key::Left => ui::Key::Left,
            Key::Right => ui::Key::Right,
            Key::Enter => ui::Key::Enter,
            Key::Escape => ui::Key::Escape,
            Key::Backspace if m.ctrl || m.alt => ui::Key::WordBackspace,
            Key::Char('w') if m.ctrl => ui::Key::WordBackspace,
            Key::Backspace => ui::Key::Backspace,
            Key::Delete => ui::Key::Delete,
            Key::Tab if m.shift => ui::Key::BackTab,
            Key::Tab => ui::Key::Tab,
            Key::Home => ui::Key::Home,
            Key::End => ui::Key::End,
            Key::PageUp => ui::Key::PageUp,
            Key::PageDown => ui::Key::PageDown,
            _ => {
                if !m.ctrl && !m.alt && !m.logo {
                    self.ui.type_str(i.text);
                }
                return;
            }
        };
        self.ui.press(k);
    }

    fn find_key(&mut self, i: &Input) {
        match i.key {
            Key::Escape => {
                self.close_find();
                return;
            }
            Key::Enter => self.find_step(!i.mods.shift),
            Key::Up => self.find_step(true),
            Key::Down => self.find_step(false),
            _ => {
                self.feed_ui(i);
                self.find_typed();
            }
        }
        self.dirty.over = true;
    }

    /// Passes what was typed to the search box.
    pub(super) fn find_typed(&mut self) {
        let typed = std::mem::take(&mut self.ui.typed);
        self.ui.keys.clear();
        self.ui.text.clear();
        if self.find.as_mut().is_some_and(|f| f.field.edit(&typed)) {
            self.search(true);
        }
        self.dirty.over = true;
    }

    fn link_key(&mut self, i: &Input) {
        self.dirty.over = true;
        let Some(Modal::Links(list, typed)) = &mut self.modal else { return };
        match i.key {
            Key::Backspace if !typed.is_empty() => {
                typed.pop();
                return;
            }
            Key::Char(c) if c.is_ascii_alphabetic() && !i.mods.ctrl && !i.mods.alt => {
                typed.push(c.to_ascii_lowercase())
            }
            _ => {
                self.modal = None;
                return;
            }
        }
        if !list.iter().any(|(n, _)| n.starts_with(typed.as_str())) {
            self.modal = None;
            return;
        }
        if let Some(l) = list.iter().find(|(n, _)| n == typed).map(|(_, l)| l.clone()) {
            self.modal = None;
            if i.mods.shift { self.copy_text(l.target) } else { self.open_link(&l) }
        }
    }

    // ------------------------------------------------------------ mouse

    fn px(&self, v: f32) -> f32 {
        v * self.scale
    }

    /// The pointer moved (in logical points of the window).
    pub fn motion(&mut self, x: f32, y: f32, now: f64) {
        self.now = now;
        if self.ui.pos == Some((x, y)) {
            return;
        }
        self.hidden_pointer = false;
        self.ui.pos = Some((x, y));
        self.ui.motion = true;
        match self.drag.clone() {
            Some(Drag::Select(id)) => self.drag_select(id),
            Some(Drag::App(id)) => {
                let b = self.held;
                self.report(id, Mouse::Move(b), x, y);
            }
            Some(Drag::Divider(d)) => {
                let along = if d.side { (x - d.area.x) / d.area.w } else { (y - d.area.y) / d.area.h };
                if let Some(r) = self.tabs.get_mut(self.active).and_then(|t| t.root.ratio_at(&d.path)) {
                    *r = along.clamp(0.08, 0.92);
                }
                self.dirty.layout = true;
                self.dirty.everything();
            }
            Some(Drag::Bar(id, grab)) => self.drag_bar(id, y - grab),
            Some(Drag::Tab { id, grab, moved }) => {
                let far = self.ui.press_pos.is_some_and(|(px, _)| (x - px).abs() > SLOP);
                if moved || far {
                    self.drag = Some(Drag::Tab { id, grab, moved: true });
                    self.drag_tab(id, x - grab);
                }
            }
            Some(Drag::Window) => {
                if self.ui.press_pos.is_some_and(|(a, b)| (x - a).abs() + (y - b).abs() > SLOP) {
                    self.drag = None;
                    self.ui.down = false;
                    self.cmds.push(Cmd::Move);
                }
            }
            Some(Drag::Modal) | None => {}
        }
        if self.modal.is_some() {
            self.dirty.over = true;
        }
        self.point();
    }

    pub fn leave(&mut self, now: f64) {
        self.now = now;
        self.let_go();
        self.ui.pos = None;
        self.point();
        self.dirty.over |= self.modal.is_some();
    }

    /// The mouse leaves with a button pressed: the desktop took it (the screen was locked, the
    /// window is being moved) and will never report that it was released.
    fn let_go(&mut self) {
        let Some(b) = self.held.take() else { return };
        self.ui.down = false;
        self.pressed_link = None;
        if self.pressed.take().is_some() {
            (self.dirty.bar, self.dirty.over) = (true, true);
        }
        let (x, y) = self.ui.pos.unwrap_or_default();
        match self.drag.take() {
            Some(Drag::App(id)) => {
                self.report(id, Mouse::Release(b), x, y);
            }
            Some(Drag::Select(id)) => {
                if self.panes.get(&id).is_some_and(|p| p.selection.is_some_and(|s| !s.is_empty())) {
                    self.finish_select(id, x, y);
                } else if let Some(p) = self.panes.get_mut(&id) {
                    (p.selection, self.dirty.text) = (None, true);
                }
            }
            Some(Drag::Tab { moved, .. }) => {
                self.dirty.bar = true;
                if moved {
                    self.cmds.push(Cmd::Session);
                }
            }
            Some(Drag::Bar(..)) => self.dirty.bars = true,
            _ => {}
        }
    }

    /// What is under the pointer: the shape it takes and what lights up.
    pub(super) fn point(&mut self) {
        let old = (self.hover_spot, self.hover_command, self.hover_bar);
        let mut shape = Pointer::Arrow;
        let mut spot = None;
        let mut command = None;
        let mut bar = None;
        let mut link = None;
        if let Some((x, y)) = self.ui.pos.filter(|_| self.modal.is_none()) {
            spot = self.spot_at(x, y);
            let (w, h) = self.size;
            match (&self.drag, self.frame_hit(w, h, x, y)) {
                (Some(Drag::Select(_)), _) => shape = Pointer::Text,
                (Some(Drag::Divider(d)), _) => shape = if d.side { Pointer::Cols } else { Pointer::Rows },
                (Some(Drag::Tab { moved: true, .. }), _) => shape = Pointer::Grabbing,
                (Some(_), _) => {}
                (None, Hit::Resize(e)) if spot.is_none() => shape = Pointer::Edge(edge(e)),
                (None, Hit::Content) if spot.is_none() => {
                    if let Some(d) = self.divider_at(x, y) {
                        shape = if d.side { Pointer::Cols } else { Pointer::Rows };
                    } else if let Some(id) = self.pane_at(x, y) {
                        if self.on_bar(id, x) {
                            bar = Some(id);
                        } else {
                            shape = Pointer::Text;
                            link = self.link_under(id, x, y).map(|l| (id, l));
                            if link.is_some() {
                                shape = Pointer::Hand;
                            }
                            if self.panes.get(&id).is_some_and(|p| p.term.modes.mouse != MouseMode::Off)
                                && !self.mods.shift
                            {
                                shape = if link.is_some() { Pointer::Hand } else { Pointer::Arrow };
                            }
                            command = self.command_under(id, x, y);
                        }
                    }
                }
                (None, _) => {}
            }
            // Over the command's buttons, it is still that command.
            if let Some(Spot::CopyOutput(p, c) | Spot::Again(p, c)) = spot {
                command = Some((p, c));
            }
        }
        for p in self.panes.values_mut() {
            let l = link.as_ref().filter(|(id, _)| *id == p.id).map(|(_, l)| l.clone());
            if p.link != l {
                p.link = l;
                self.dirty.text = true;
            }
        }
        self.pointer = if self.hidden_pointer { Pointer::Hidden } else { shape };
        if self.hover_spot != spot {
            self.hover_since = self.now;
        }
        (self.hover_spot, self.hover_command, self.hover_bar) = (spot, command, bar);
        let new = (self.hover_spot, self.hover_command, self.hover_bar);
        if old != new {
            self.dirty.bar = true;
            self.dirty.over |= old.0 != new.0 || old.1 != new.1;
            self.dirty.bars |= old.2 != new.2;
        }
    }

    fn frame_hit(&self, w: f32, h: f32, x: f32, y: f32) -> Hit {
        let hit = self.chrome.hit(w, h, x, y);
        match hit {
            Hit::Resize(_) if self.dropdown => Hit::Content,
            Hit::TitleBar if y >= self.body().y => Hit::Content,
            h => h,
        }
    }

    fn spot_at(&self, x: f32, y: f32) -> Option<Spot> {
        self.buttons.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, s)| *s)
    }

    pub(super) fn visible(&self) -> Vec<PaneId> {
        match self.tab() {
            Some(t) if t.zoomed => vec![t.focus],
            Some(t) => t.root.leaves(),
            None => Vec::new(),
        }
    }

    fn pane_at(&self, x: f32, y: f32) -> Option<PaneId> {
        self.visible().into_iter().find(|id| self.panes.get(id).is_some_and(|p| p.rect.contains(x, y)))
    }

    fn divider_at(&self, x: f32, y: f32) -> Option<super::Divider> {
        let g = crate::layout::GRIP;
        let wide = |r: &Rect, side: bool| if side { r.inset_xy(-g, 0.0) } else { r.inset_xy(0.0, -g) };
        self.dividers.iter().find(|d| wide(&d.line, d.side).contains(x, y)).cloned()
    }

    fn cell(&self) -> (usize, usize) {
        (self.font.m.w, self.font.m.h)
    }

    /// The link under the pointer, with Ctrl pressed (or if the program set it).
    fn link_under(&self, id: PaneId, x: f32, y: f32) -> Option<Link> {
        if !self.mods.ctrl {
            return None;
        }
        let p = self.panes.get(&id)?;
        let (px, py) = (self.px(x), self.px(y));
        let t = p.text;
        if px < t.x0 as f32 || px >= t.x1 as f32 || py < t.y0 as f32 || py >= t.y1 as f32 {
            return None;
        }
        let at = p.cell_at(px, py, self.cell());
        let mut l = p.term.link_at(at)?;
        if !l.url {
            l.target = existing(&l.target, &p.folder(), &self.home)?.to_string_lossy().into_owned();
        }
        Some(l)
    }

    /// The command whose row is under the pointer, if it already finished.
    fn command_under(&self, id: PaneId, x: f32, y: f32) -> Option<(PaneId, u32)> {
        let p = self.panes.get(&id).filter(|p| self.cfg.commands.toolbar && !p.term.in_alt())?;
        let (l, _) = p.cell_at(self.px(x), self.px(y), self.cell());
        let c = p.term.command_at(l)?;
        p.term.command(c).filter(|c| c.took.is_some())?;
        let (a, b, _) = p.term.command_lines(c)?;
        (l >= a && l < b.max(a + 1)).then_some((id, c))
    }

    fn report(&mut self, id: PaneId, what: Mouse, x: f32, y: f32) -> bool {
        let (px, py) = (self.px(x), self.px(y));
        let (cell, mods, held) = (self.cell(), self.mods, self.last_cell);
        let Some(p) = self.panes.get_mut(&id) else { return false };
        let rx = (px - p.text.x0 as f32).clamp(0.0, (p.text.x1 - p.text.x0 - 1).max(0) as f32) as usize;
        let ry = (py - p.text.y0 as f32).clamp(0.0, (p.text.y1 - p.text.y0 - 1).max(0) as f32) as usize;
        let at = ((rx / cell.0).min(p.term.cols() - 1), (ry / cell.1).min(p.term.rows() - 1));
        let pixels = p.term.modes.encoding == termkyn_vt::term::MouseEncoding::Pixels;
        if matches!(what, Mouse::Move(_)) && held == Some((id, at)) && !pixels {
            return true;
        }
        self.last_cell = Some((id, at));
        let b = keys::mouse(what, mods, at, (rx, ry), &p.term.modes);
        if b.is_empty() {
            return false;
        }
        self.cmds.push(Cmd::Write(id, b));
        true
    }

    pub fn press(&mut self, b: Button, x: f32, y: f32, now: f64) {
        self.motion(x, y, now);
        (self.now, self.ui.pos, self.ui.press_pos) = (now, Some((x, y)), Some((x, y)));
        self.held = Some(b);
        self.tip_done = true;
        let left = b == Button::Left;
        self.ui.down |= left;
        if self.modal.is_some() {
            (self.ui.just_pressed, self.ui.right_pressed) = (left, b == Button::Right);
            self.drag = Some(Drag::Modal);
            self.dirty.over = true;
            if matches!(self.modal, Some(Modal::Links(..))) {
                self.modal = None;
            }
            self.render(now);
            return;
        }
        if let Some(s) = self.spot_at(x, y) {
            self.press_spot(s, b, x, y);
            return;
        }
        let (w, h) = self.size;
        match self.frame_hit(w, h, x, y) {
            Hit::Resize(e) if left => self.cmds.push(Cmd::Resizing(e)),
            Hit::TitleBar => match b {
                Button::Left => {
                    if self.count_click(x, y) == 2 {
                        self.clicks.3 = 0;
                        self.cmds.push(Cmd::Maximize);
                    } else {
                        self.drag = Some(Drag::Window);
                    }
                }
                Button::Right => self.window_menu((x, y)),
                _ => {}
            },
            Hit::Content => {
                if let Some(d) = self.divider_at(x, y).filter(|_| left) {
                    if self.count_click(x, y) == 2 {
                        // Double click: half and half.
                        if let Some(r) = self.tabs.get_mut(self.active).and_then(|t| t.root.ratio_at(&d.path)) {
                            *r = 0.5;
                        }
                        self.dirty.layout = true;
                        self.dirty.everything();
                        return;
                    }
                    self.drag = Some(Drag::Divider(d));
                } else if let Some(id) = self.pane_at(x, y) {
                    self.press_pane(id, b, x, y);
                }
            }
            _ => {}
        }
    }

    fn count_click(&mut self, x: f32, y: f32) -> u32 {
        let (t, px, py, n) = self.clicks;
        let again = self.now - t < 0.4 && (x - px).abs() < 5.0 && (y - py).abs() < 5.0;
        let n = if again { n % 3 + 1 } else { 1 };
        self.clicks = (self.now, x, y, n);
        n
    }

    fn press_spot(&mut self, s: Spot, b: Button, x: f32, y: f32) {
        match (s, b) {
            (Spot::Tab(id) | Spot::TabClose(id), Button::Middle) => self.close_asking(Then::CloseTab(id)),
            (Spot::Tab(id), Button::Left) => {
                if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
                    let grab = x - self.tabs[i].x;
                    if self.count_click(x, y) == 2 && i == self.active {
                        self.clicks.3 = 0;
                        self.act(Action::RenameTab);
                        return;
                    }
                    self.select_tab(i);
                    self.drag = Some(Drag::Tab { id, grab, moved: false });
                }
            }
            (Spot::Tab(id) | Spot::TabClose(id), Button::Right) => {
                if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
                    self.select_tab(i);
                    self.tab_menu((x, y));
                }
            }
            (_, Button::Left) => {
                self.pressed = Some(s);
                self.dirty.bar = true;
                self.dirty.over = true;
            }
            _ => {}
        }
    }

    fn release_spot(&mut self, s: Spot, r: Option<Rect>) {
        let now = self.now;
        match s {
            Spot::TabClose(id) => self.close_asking(Then::CloseTab(id)),
            Spot::NewTab => {
                self.act(Action::NewTab);
            }
            Spot::Menu => {
                let r = r.unwrap_or_default();
                self.window_menu((r.right() - 4.0, r.bottom() + 4.0));
            }
            Spot::Window(WinButton::Close) => self.close_window(),
            Spot::Window(WinButton::Maximize) => self.cmds.push(Cmd::Maximize),
            Spot::Window(WinButton::Minimize) => self.cmds.push(Cmd::Minimize),
            Spot::FindPrev => self.find_step(true),
            Spot::FindNext => self.find_step(false),
            Spot::FindClose => self.close_find(),
            Spot::CopyOutput(p, c) => {
                self.focus_pane(p);
                self.pick(crate::menu::Pick::CopyResult(c));
            }
            Spot::Again(p, c) => {
                self.focus_pane(p);
                self.pick(crate::menu::Pick::Again(c));
            }
            Spot::Header(id, c) => {
                if let Some(p) = self.panes.get_mut(&id)
                    && let Some((l, ..)) = p.term.command_lines(c)
                {
                    p.reveal(l, true, now);
                    self.dirty.text = true;
                }
            }
            Spot::ToBottom(id) => {
                let (ch, smooth) = (self.font.m.h, self.cfg.r#use.smooth_scroll);
                if let Some(p) = self.panes.get_mut(&id) {
                    p.scroll(f32::MIN / 4.0, ch, smooth, now);
                    self.dirty.text = true;
                }
            }
            Spot::HideJob(id) => self.hide_job(id),
            Spot::Tab(_) | Spot::Panel => {}
        }
    }

    fn press_pane(&mut self, id: PaneId, b: Button, x: f32, y: f32) {
        self.focus_pane(id);
        if b == Button::Left && self.on_bar(id, x) {
            let thumb = self.thumb(id);
            let grab = thumb.filter(|t| y >= t.y && y < t.bottom()).map_or(0.0, |t| y - t.y);
            if grab == 0.0
                && let Some(t) = thumb
            {
                self.drag_bar(id, y - t.h / 2.0);
            }
            let grab = self.thumb(id).map_or(0.0, |t| y - t.y);
            self.drag = Some(Drag::Bar(id, grab));
            self.dirty.bars = true;
            return;
        }
        let (px, py, cell, mods) = (self.px(x), self.px(y), self.cell(), self.mods);
        if let Some(l) = self.panes.get(&id).and_then(|p| p.link.clone()).filter(|_| b == Button::Left && mods.ctrl) {
            self.pressed_link = Some(l);
            return;
        }
        let takes = self.panes.get(&id).is_some_and(|p| p.term.modes.mouse != MouseMode::Off && p.term.view == 0);
        if takes && !mods.shift && self.report(id, Mouse::Press(b), x, y) {
            self.drag = Some(Drag::App(id));
            return;
        }
        let clicks = if b == Button::Left { self.count_click(x, y) } else { 1 };
        let Some(p) = self.panes.get_mut(&id) else { return };
        match b {
            Button::Left => {
                let edge = p.edge_at(px, py, cell);
                let mode = match clicks {
                    2 => SelectMode::Word,
                    3 => SelectMode::Line,
                    _ if mods.alt => SelectMode::Block,
                    _ => SelectMode::Char,
                };
                match &mut p.selection {
                    Some(s) if mods.shift && !s.is_empty() => s.extend(&p.term, edge),
                    _ => {
                        let at = if clicks > 1 { p.cell_at(px, py, cell) } else { edge };
                        p.selection = Some(Selection::new(&p.term, mode, at));
                    }
                }
                self.drag = Some(Drag::Select(id));
                self.dirty.text = true;
            }
            Button::Middle => self.cmds.push(Cmd::Ask { primary: true }),
            Button::Right => {
                let at = p.cell_at(px, py, cell);
                let command = (!p.term.in_alt()).then(|| p.term.command_at(at.0)).flatten();
                let folder = p.folder();
                let link = p.term.link_at(at).and_then(|mut l| {
                    if !l.url {
                        l.target = existing(&l.target, &folder, &self.home)?.to_string_lossy().into_owned();
                    }
                    Some(l)
                });
                self.pane_menu((x, y), link, command);
            }
            _ => {}
        }
    }

    pub fn release(&mut self, b: Button, x: f32, y: f32, now: f64) {
        self.motion(x, y, now);
        self.now = now;
        self.held = None;
        let left = b == Button::Left;
        if left {
            self.ui.down = false;
        }
        let drag = self.drag.take();
        if self.modal.is_some() {
            self.ui.just_released = left;
            self.dirty.over = true;
            self.render(now);
            return;
        }
        if let Some(l) = self.pressed_link.take() {
            if self.panes.values().any(|p| p.link.as_ref() == Some(&l)) {
                self.open_link(&l);
            }
            return;
        }
        if let Some(s) = self.pressed.take() {
            self.dirty.bar = true;
            self.dirty.over = true;
            if self.spot_at(x, y) == Some(s) {
                let r = self.buttons.iter().rev().find(|(_, t)| *t == s).map(|(r, _)| *r);
                self.release_spot(s, r);
            }
            self.point();
            return;
        }
        match drag {
            Some(Drag::App(id)) => {
                self.report(id, Mouse::Release(b), x, y);
            }
            Some(Drag::Select(id)) => self.finish_select(id, x, y),
            Some(Drag::Tab { moved, .. }) => {
                self.dirty.bar = true;
                if moved {
                    self.cmds.push(Cmd::Session);
                }
            }
            Some(Drag::Bar(..)) => self.dirty.bars = true,
            _ => {}
        }
        self.point();
    }

    fn drag_select(&mut self, id: PaneId) {
        let Some((x, y)) = self.ui.pos else { return };
        let (px, py, cell) = (self.px(x), self.px(y), self.cell());
        let Some(p) = self.panes.get_mut(&id) else { return };
        let edge = p.edge_at(px, py, cell);
        if let Some(s) = &mut p.selection {
            let was = *s;
            s.extend(&p.term, edge);
            self.dirty.text |= was != *s;
        }
    }

    /// When selecting past the edge, the screen follows.
    pub(super) fn autoscroll(&mut self, dt: f32) -> bool {
        let (Some(Drag::Select(id)), Some((_, y))) = (self.drag.clone(), self.ui.pos) else { return false };
        let (py, ch, now) = (self.px(y), self.font.m.h, self.now);
        let Some(p) = self.panes.get_mut(&id) else { return false };
        let over = if py < p.text.y0 as f32 {
            p.text.y0 as f32 - py
        } else if py > p.text.y1 as f32 {
            p.text.y1 as f32 - py
        } else {
            return false;
        };
        p.scroll((over * 12.0).clamp(-4000.0, 4000.0) * dt, ch, false, now);
        self.drag_select(id);
        self.dirty.text = true;
        true
    }

    fn finish_select(&mut self, id: PaneId, x: f32, y: f32) {
        let copy = self.cfg.r#use.copy_on_select;
        let (px, py, cell) = (self.px(x), self.px(y), self.cell());
        let plain = self.mods.none();
        let Some(p) = self.panes.get_mut(&id) else { return };
        if p.selection.is_some_and(|s| !s.is_empty()) {
            let text = p.selection.map(|s| s.text(&p.term)).unwrap_or_default();
            if !text.is_empty() {
                self.cmds.push(Cmd::Copy { text: text.clone(), primary: true });
                if copy {
                    self.cmds.push(Cmd::Copy { text, primary: false });
                    self.say(crate::i18n::tr("Copied"), "copy");
                }
            }
            return;
        }
        p.selection = None;
        self.dirty.text = true;
        // A click on what is being typed takes the cursor there.
        let at = p.edge_at(px, py, cell);
        let (cx, cy) = p.term.cursor();
        let line = p.term.grid.top() + cy;
        if let Shell::Input(x0, l0) = p.term.shell
            && plain
            && self.clicks.3 == 1
            && p.term.view == 0
            && at.0 == line
            && (l0 < line || at.1 >= x0)
        {
            let row = p.term.grid.row(cy);
            let to = at.1.min(row.text_len().max(cx));
            let (a, b) = (cx.min(to), cx.max(to));
            let steps = (a..b).filter(|k| !row.at(*k).attr.has(termkyn_vt::Attr::SPACER)).count();
            if steps > 0 {
                let key = if to < cx { Key::Left } else { Key::Right };
                let i = Input { key, mods: Mods::default(), kind: Kind::Press, text: "", shifted: None, base: None };
                let one = keys::encode(&i, &p.term.modes, p.term.kitty_flags());
                p.typed_at = self.now;
                self.cmds.push(Cmd::Write(id, one.repeat(steps)));
            }
        }
    }

    fn drag_tab(&mut self, id: u64, x: f32) {
        let Some(i) = self.tabs.iter().position(|t| t.id == id) else { return };
        self.tabs[i].x = x;
        let mid = x + self.tabs[i].w / 2.0;
        // It changes place on passing the middle of the one next to it.
        let w = self.tabs[i].w.max(1.0);
        let at = ((mid - self.strip.x + self.tab_scroll) / w).floor().clamp(0.0, (self.tabs.len() - 1) as f32) as usize;
        if at != i {
            let t = self.tabs.remove(i);
            self.tabs.insert(at, t);
            self.active = at;
        }
        self.dirty.bar = true;
    }

    /// The wheel: `dy` in notches (positive: up), or `exact` in points, if it is a touchpad.
    pub fn wheel(&mut self, dx: f32, dy: f32, exact: bool, now: f64) {
        self.now = now;
        let Some((x, y)) = self.ui.pos else { return };
        self.tip_done = true;
        if self.modal.is_some() {
            self.ui.scroll += dy;
            self.dirty.over = true;
            return;
        }
        if y < self.body().y {
            let w = self.strip.w;
            let total: f32 = self.tabs.iter().map(|t| t.w).sum();
            if total > w {
                let by = if exact { dx + dy } else { (dx + dy) * 60.0 };
                self.tab_scroll = (self.tab_scroll - by).clamp(0.0, total - w);
                self.dirty.bar = true;
            } else if !exact && self.tabs.len() > 1 {
                let n = self.tabs.len();
                self.select_tab(if dy < 0.0 { (self.active + 1).min(n - 1) } else { self.active.saturating_sub(1) });
            }
            return;
        }
        let Some(id) = self.pane_at(x, y) else { return };
        if self.mods.ctrl {
            self.wheel += if exact { dy / 60.0 } else { dy };
            while self.wheel.abs() >= 1.0 {
                let s = self.wheel.signum();
                self.wheel -= s;
                self.act(if s > 0.0 { Action::Bigger } else { Action::Smaller });
            }
            return;
        }
        let ch = self.font.m.h as f32;
        let lines = if exact { self.px(dy) / ch } else { dy * self.cfg.r#use.wheel_lines };
        let Some(p) = self.panes.get_mut(&id) else { return };
        let takes = p.term.modes.mouse != MouseMode::Off && !self.mods.shift;
        let arrows = p.term.in_alt() && p.term.modes.alt_scroll && !self.mods.shift;
        if takes && p.term.view == 0 || arrows {
            // In whole steps: what is left over is kept for the next one.
            let step = if takes && !exact { dy } else { lines };
            if self.wheel.signum() != step.signum() {
                self.wheel = 0.0;
            }
            self.wheel += step;
            let n = self.wheel.trunc();
            self.wheel -= n;
            for _ in 0..(n.abs() as usize).min(60) {
                if takes {
                    let b = if n > 0.0 { Button::WheelUp } else { Button::WheelDown };
                    self.report(id, Mouse::Press(b), x, y);
                } else {
                    let key = if n > 0.0 { Key::Up } else { Key::Down };
                    let i =
                        Input { key, mods: Mods::default(), kind: Kind::Press, text: "", shifted: None, base: None };
                    if let Some(p) = self.panes.get(&id) {
                        self.cmds.push(Cmd::Write(id, keys::encode(&i, &p.term.modes, p.term.kitty_flags())));
                    }
                }
            }
            return;
        }
        if p.term.in_alt() {
            return;
        }
        let smooth = self.cfg.r#use.smooth_scroll && !exact;
        p.scroll(if exact { self.scale * dy } else { (lines * ch).round() }, ch as usize, smooth, now);
        self.dirty.text = true;
        self.point();
    }

    pub(super) fn open_link(&mut self, l: &Link) {
        let target = if l.url {
            links::url(&l.target)
        } else {
            let folder = self.current().map(|p| p.folder()).unwrap_or_default();
            existing(&l.target, &folder, &self.home).map_or(Target::No, |p| links::file(&p))
        };
        match target {
            Target::Open(t) => self.cmds.push(Cmd::Open(t)),
            Target::Folder(t) => {
                self.say(tr("It is a program: opening its folder instead"), "folder");
                self.cmds.push(Cmd::Open(t));
            }
            Target::No => self.say(tr("That link cannot be opened from here"), "info"),
        }
    }

    // ------------------------------------------------------------ scrollbar

    /// The strip on the right of the pane.
    pub(super) fn bar_strip(&self, id: PaneId) -> Option<Rect> {
        let p = self.panes.get(&id)?;
        Some(Rect::new(p.rect.right() - 11.0, p.rect.y + 2.0, 10.0, (p.rect.h - 5.0).max(0.0)))
    }

    fn on_bar(&self, id: PaneId, x: f32) -> bool {
        let scrolls = self.panes.get(&id).is_some_and(|p| p.term.grid.history() > 0 && !p.term.in_alt());
        scrolls
            && self.cfg.r#use.scrollbar != crate::config::SideBar::Never
            && self.bar_strip(id).is_some_and(|r| x >= r.x)
    }

    /// Where the part you grab is.
    pub(super) fn thumb(&self, id: PaneId) -> Option<Rect> {
        let r = self.bar_strip(id)?;
        let p = self.panes.get(&id)?;
        let ch = self.font.m.h as f32;
        let (rows, hist) = (p.term.rows() as f32, p.term.grid.history() as f32);
        let h = (r.h * rows / (rows + hist)).max(28.0).min(r.h);
        let pos = p.term.view as f32 + p.frac / ch;
        let k = if hist > 0.0 { 1.0 - pos / hist } else { 1.0 };
        Some(Rect::new(r.x, r.y + (r.h - h) * k.clamp(0.0, 1.0), r.w, h))
    }

    fn drag_bar(&mut self, id: PaneId, top: f32) {
        let (Some(r), Some(t), ch, now) = (self.bar_strip(id), self.thumb(id), self.font.m.h as f32, self.now) else {
            return;
        };
        let k = ((top - r.y) / (r.h - t.h).max(1.0)).clamp(0.0, 1.0);
        let Some(p) = self.panes.get_mut(&id) else { return };
        let hist = p.term.grid.history() as f32;
        let to = ((1.0 - k) * hist).round() * ch;
        let is = p.term.view as f32 * ch + p.frac;
        p.scroll(to - is, ch as usize, false, now);
        self.dirty.text = true;
        self.dirty.bars = true;
    }

    /// The pane in that direction (for the tests and the shortcuts).
    pub fn go(&mut self, d: Dir) -> bool {
        self.walk(d)
    }
}

fn edge(e: ResizeEdge) -> Edge {
    match e {
        ResizeEdge::Top => Edge::N,
        ResizeEdge::Bottom => Edge::S,
        ResizeEdge::Left => Edge::W,
        ResizeEdge::Right => Edge::E,
        ResizeEdge::TopLeft => Edge::Nw,
        ResizeEdge::TopRight => Edge::Ne,
        ResizeEdge::BottomLeft => Edge::Sw,
        ResizeEdge::BottomRight => Edge::Se,
    }
}

trait LatinKey {
    fn key_is_latin(&self) -> bool;
}

impl LatinKey for Input<'_> {
    fn key_is_latin(&self) -> bool {
        matches!(self.key, Key::Char(c) if c.is_ascii() || ('ß'..='ÿ').contains(&c))
    }
}
