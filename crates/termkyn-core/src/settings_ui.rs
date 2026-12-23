//! Settings window: sections on the left and options on the right, same as in Dokyn. Changes
//! are applied live.

mod form;
mod pages;
#[cfg(test)]
mod tests;
mod win;

use crate::actions::{Action, Combo, Keymap};
use crate::app::Cmd;
use crate::chrome::{self, Chrome};
use crate::color::Rgba;
use crate::config::*;
use crate::geom::Rect;
use crate::gfx::{HAlign, Painter};
use crate::i18n::{self, tr};
use crate::sketch::{self, Art, Ask, Thumbs};
use crate::text::Weight;
use crate::theme::{Palette, SystemLook};
use crate::trf;
use crate::ui::{self, Input, Key, ScrollBar, Typed, Ui, id};
use form::Form;
pub use pages::Page;
pub use win::{MIN, SIZE, SettingsWin};

/// What has the keyboard focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    /// Nothing: the mouse is being used.
    None,
    /// The list of sections.
    Pages,
    /// A row of the content, counting from the top.
    Row(usize),
}

/// What the keyboard asked of the focused row in this frame.
#[derive(Clone, Copy, Debug, Default)]
struct RowKeys {
    /// Steps with ← (negative) and →.
    adjust: i32,
    /// Enter or space.
    press: bool,
}

/// A custom color being picked. The hue is kept separately: a gray does not have one, and it
/// would be lost on passing through one.
#[derive(Clone, Debug, PartialEq)]
struct Picker {
    label: String,
    hsl: [f32; 3],
    /// The color `hsl` gave (if it changed some other way, it is computed again).
    hex: String,
}

impl Picker {
    fn new(label: &str, c: Rgba) -> Picker {
        Picker { label: label.to_string(), hsl: c.to_hsl(), hex: c.to_hex() }
    }
}

pub struct Settings {
    pub page: Page,
    /// How far down to scroll, and what is seen now (it gets there gradually).
    scroll: f32,
    shown: f32,
    /// The time of this frame (see `tick`) and that of the last one that moved the page.
    now: Option<f64>,
    moved_at: Option<f64>,
    pub input: Input,
    active: Option<u64>,
    bar: ScrollBar,
    content_h: f32,
    focus: Focus,
    /// How many rows can be focused, as they were in the last frame.
    rows: usize,
    picker: Option<Picker>,
    focus_rect: Option<Rect>,
    /// Something changed after being drawn: another frame is needed.
    again: bool,
    animating: bool,
    /// The window's own frame (top bar, buttons, shadow).
    pub chrome: Chrome,
    /// The drawings of the options, and the one that is moving.
    pub thumbs: Thumbs,
    playing: Option<(u64, f64)>,
    /// The big preview of the page: with which configuration it is being moved and since when.
    stage: Option<(u64, f64)>,
    /// The shortcuts page: the one being changed and the latest thing to report.
    pub keys_ui: KeysUi,
    /// A button that asks for confirmation was already pressed once.
    sure: bool,
}

/// What happens on the shortcuts page.
#[derive(Clone, Debug, Default)]
pub struct KeysUi {
    pub waiting: Option<Action>,
    pub note: Option<(Action, String)>,
}

/// What the settings window has to know about the machine.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    /// The families that suit a terminal.
    pub fonts: Vec<String>,
    /// It is in the applications menu, and it is the one the desktop opens.
    pub installed: bool,
    pub main: bool,
    /// The desktop can blur what is behind.
    pub blur: bool,
    /// It can be placed against an edge of the screen.
    pub dropdown: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self::new()
    }
}

const SIDEBAR_W: f32 = 236.0;
/// Gap between the content panel and the edge of the window (right and bottom).
const PANEL_GAP: f32 = 8.0;
/// What hides under the edges while there is more content that way fades over this height.
const FADE_H: f32 = 18.0;
/// The scrollbar strip, against the right edge of the panel.
const BAR_LANE: f32 = 16.0;
/// Minimum margin of the content on each side inside the panel.
const CONTENT_X: f32 = 32.0;
/// Maximum width of the options column: any wider, and the name of a row ends up too far from
/// its control.
const CONTENT_MAX_W: f32 = 760.0;
/// The content column inside the panel (x, width): centered, so that in a wide window the spare
/// space does not end up all on one side.
fn content_column(panel: Rect) -> (f32, f32) {
    let w = (panel.w - 2.0 * CONTENT_X).min(CONTENT_MAX_W);
    (panel.x + ((panel.w - w) * 0.5).max(CONTENT_X), w)
}

fn panel_bg(pal: &Palette) -> Rgba {
    if pal.dark { Rgba::rgb8(0x1d, 0x1e, 0x23) } else { Rgba::rgb8(0xf4, 0xf4, 0xf7) }
}

/// A white veil over the panel, already blended: an opaque color is painted much faster.
fn raised(pal: &Palette, a: f32) -> Rgba {
    panel_bg(pal).mix(Rgba::WHITE, a)
}

const ACCENTS: &[(u8, u8, u8)] = &[
    (0x3d, 0x8b, 0xfd),
    (0x8e, 0x5c, 0xf6),
    (0xe0, 0x4f, 0x9b),
    (0xe5, 0x48, 0x4d),
    (0xf5, 0x8a, 0x1f),
    (0xe8, 0xb3, 0x1a),
    (0x3c, 0xb3, 0x71),
    (0x13, 0xa8, 0xb5),
    (0x8a, 0x8d, 0x99),
];

impl Settings {
    pub fn new() -> Settings {
        Settings {
            page: Page::ALL[0],
            scroll: 0.0,
            shown: 0.0,
            now: None,
            moved_at: None,
            input: Input::default(),
            active: None,
            bar: ScrollBar::default(),
            content_h: 0.0,
            focus: Focus::None,
            rows: 0,
            picker: None,
            focus_rect: None,
            again: false,
            animating: false,
            chrome: Chrome::default(),
            thumbs: Thumbs::default(),
            playing: None,
            stage: None,
            keys_ui: KeysUi::default(),
            sure: false,
        }
    }

    /// Height of all the content of the section (including what does not fit in the window).
    pub fn content_height(&self) -> f32 {
        self.content_h
    }

    /// Goes to a section, from the top.
    pub fn show_page(&mut self, page: Page) {
        if self.page != page {
            self.page = page;
            self.thumbs.clear();
            self.stage = None;
            self.to_top();
            self.picker = None;
            (self.keys_ui, self.sure) = (KeysUi::default(), false);
            if matches!(self.focus, Focus::Row(_)) {
                self.focus = Focus::Pages;
            }
        }
    }

    fn to_top(&mut self) {
        (self.scroll, self.shown) = (0.0, 0.0);
    }

    /// The time of the next frame: with it the page glides to where it was asked to. Without it (in
    /// the tests) it jumps straight there.
    pub fn tick(&mut self, now: f64) {
        self.now = Some(now);
    }

    /// Brings what is seen closer to where it was asked to go. Each wheel notch is 39 px: in a
    /// single jump it looked choppy.
    fn glide(&mut self, animate: bool) {
        let left = self.scroll - self.shown;
        let Some(now) = self.now.take().filter(|_| animate && left.abs() > 0.4) else {
            (self.shown, self.moved_at) = (self.scroll, None);
            return;
        };
        let dt = self.moved_at.map_or(1.0 / 120.0, |t| (now - t).clamp(0.0, 0.1)) as f32;
        self.shown += left * (1.0 - (-dt * 22.0).exp());
        self.moved_at = Some(now);
        self.again = true;
    }

    /// A control is being dragged (a slider).
    pub fn dragging(&self) -> bool {
        self.active.is_some()
    }

    /// Another frame has to be drawn even if no event arrives.
    pub fn needs_frame(&self) -> bool {
        self.again || self.animating || self.thumbs.waiting()
    }

    /// All that is left is moving the drawing under the pointer: 60 frames per second are enough
    /// even if the screen can do more.
    pub fn only_animating(&self) -> bool {
        self.animating && !self.again && !self.thumbs.waiting()
    }

    /// How many rows of the section can be focused with the keyboard.
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// Where the focused row was drawn.
    pub fn focused_rect(&self) -> Option<Rect> {
        self.focus_rect
    }

    /// Dispatches the keyboard: moves the focus, scrolls the page or passes the key to the focused
    /// row. Returns what is for the row and whether closing was requested.
    fn keyboard(&mut self, view_h: f32) -> (RowKeys, bool) {
        let mut out = RowKeys::default();
        let mut close = false;
        for t in std::mem::take(&mut self.input.typed) {
            let k = match t {
                Typed::Key(k) => k,
                Typed::Char(' ') => Key::Enter,
                Typed::Char(_) => continue,
            };
            let n = self.rows;
            match (k, self.focus) {
                (Key::Escape, _) => close = true,
                (Key::PageDown, _) => self.scroll += view_h * 0.85,
                (Key::PageUp, _) => self.scroll -= view_h * 0.85,
                (Key::Home, _) => self.scroll = 0.0,
                (Key::End, _) => self.scroll = f32::MAX,
                (Key::Tab | Key::BackTab, Focus::None) => self.focus = Focus::Pages,
                (Key::Tab | Key::Right | Key::Enter, Focus::Pages) if n > 0 => self.focus = Focus::Row(0),
                (Key::BackTab, Focus::Pages) if n > 0 => self.focus = Focus::Row(n - 1),
                (Key::Tab, Focus::Row(i)) => {
                    self.focus = if i + 1 < n { Focus::Row(i + 1) } else { Focus::Pages };
                }
                (Key::BackTab, Focus::Row(i)) => self.focus = if i > 0 { Focus::Row(i - 1) } else { Focus::Pages },
                (Key::Up | Key::Down, Focus::None) => self.scroll += if k == Key::Down { 60.0 } else { -60.0 },
                (Key::Up | Key::Down, Focus::Pages) => {
                    let cur = Page::ALL.iter().position(|p| *p == self.page).unwrap_or(0);
                    let to = if k == Key::Down { cur + 1 } else { cur.saturating_sub(1) };
                    if let Some(&p) = Page::ALL.get(to) {
                        self.show_page(p);
                        self.rows = 0;
                    }
                }
                (Key::Down, Focus::Row(i)) => self.focus = Focus::Row((i + 1).min(n.saturating_sub(1))),
                (Key::Up, Focus::Row(i)) => self.focus = Focus::Row(i.saturating_sub(1)),
                (Key::Right, Focus::Row(_)) => out.adjust += 1,
                (Key::Left, Focus::Row(_)) => out.adjust -= 1,
                (Key::Enter, Focus::Row(_)) => out.press = true,
                _ => {}
            }
        }
        (out, close)
    }

    /// Draws the window. Returns whether the configuration changed and the commands requested.
    pub fn frame(
        &mut self,
        p: &mut Painter,
        cfg: &mut Config,
        pal: &Palette,
        sys: &SystemLook,
        info: &Info,
    ) -> (bool, Vec<Cmd>) {
        let mut cmds = Vec::new();
        p.clear();
        // The window (without the shadow), all of one tone: only the cards stand out.
        let win = self.chrome.window(p.width(), p.height());
        let panel_bg = panel_bg(pal);
        self.chrome.paint_frame(p, win, panel_bg, pal);
        let panel = Rect::new(
            win.x + SIDEBAR_W,
            win.y + chrome::TOP_H,
            win.w - SIDEBAR_W - PANEL_GAP,
            win.h - chrome::TOP_H - PANEL_GAP,
        );

        self.again = false;
        let now = self.now.filter(|_| cfg.general.animations);
        let dragging = self.active.is_some();
        self.thumbs.begin(cfg, sys, p.s);
        self.thumbs.paused = dragging;
        let page_before = self.page;
        let focus_before = self.focus;
        let (keys, close) = self.keyboard(panel.h);
        if close {
            cmds.push(Cmd::Close);
        }
        // With the mouse, the focus frame gets in the way.
        if self.input.just_pressed {
            self.focus = Focus::None;
        }
        let mut follow = self.focus != focus_before || keys.adjust != 0 || keys.press;
        let mut active = self.active;
        let mut input = self.input.clone();
        // The scrollbar goes before the content: what is dragged with it shows in this same frame,
        // without gliding behind the pointer.
        let lane = Rect::new(panel.right() - BAR_LANE, panel.y + 8.0, BAR_LANE, panel.h - 16.0);
        if active.is_none()
            && let Some(to) = self.bar.drag(&input, lane, panel.h, self.content_h, self.shown)
        {
            (self.scroll, self.shown) = (to, to);
        }
        let bar_input = input.clone();
        if self.bar.dragging() || input.pressed_in(&lane) {
            // With the scrollbar grabbed, the pointer does not touch what is under it.
            (input.pos, input.press_pos) = (None, None);
        }
        let mut changed = false;
        {
            let mut ui = Ui::new(p, pal, &input, &mut active);
            // Top bar: logo and name above the list of sections…
            let bx = win.x + 14.0 + self.chrome.left_width(win);
            ui.p.glyph("logo", Rect::new(bx, win.y + 11.0, 30.0, 30.0), Rgba::WHITE);
            let bar = |x: f32, w: f32| Rect::new(x, win.y, w, chrome::TOP_H);
            let name_w = ui.p.measure("term", 19.0, Weight::Bold);
            ui.p.text_in("term", bar(bx + 40.0, name_w + 2.0), 19.0, Weight::Bold, pal.fg, HAlign::Left);
            let amber = if pal.dark { Rgba::rgb8(0xff, 0xb1, 0x3b) } else { Rgba::rgb8(0xd9, 0x80, 0x00) };
            ui.p.text_in("kyn", bar(bx + 40.0 + name_w, 60.0), 19.0, Weight::Bold, amber, HAlign::Left);
            // …the section title above the content, and the window buttons.
            let buttons = self.chrome.buttons(win);
            let right_limit = buttons.iter().map(|(_, r)| r.x).filter(|&x| x > win.cx()).fold(win.right(), f32::min);
            let tx = content_column(panel).0;
            let tw = (right_limit - tx - 16.0).max(40.0);
            ui.p.text_in(
                self.page.label(),
                Rect::new(tx, win.y + 7.0, tw, 22.0),
                16.5,
                Weight::Bold,
                pal.fg,
                HAlign::Left,
            );
            ui.p.text_in(
                self.page.subtitle(),
                Rect::new(tx, win.y + 28.0, tw, 17.0),
                11.5,
                Weight::Regular,
                pal.fg_dim,
                HAlign::Left,
            );
            if let Some(b) = self.chrome.paint_buttons(ui.p, win, pal, &input) {
                cmds.push(match b {
                    chrome::WinButton::Minimize => Cmd::Minimize,
                    chrome::WinButton::Maximize => Cmd::Maximize,
                    chrome::WinButton::Close => Cmd::Close,
                });
            }
            // Sections.
            ui::control_context("");
            // If any name does not fit, they all shrink.
            let widest = Page::ALL.iter().map(|pg| ui.p.measure(pg.label(), 13.5, Weight::Regular));
            let size = 13.5 * ((SIDEBAR_W - 67.0) / widest.fold(1.0, f32::max)).min(1.0);
            // In a short window they move closer together, so they all fit.
            let step = ((panel.h - 2.0) / Page::ALL.len() as f32).min(40.0);
            for (i, &pg) in Page::ALL.iter().enumerate() {
                let r = Rect::new(win.x + 10.0, panel.y + 2.0 + i as f32 * step, SIDEBAR_W - 20.0, step - 4.0);
                let sel = pg == self.page;
                if sel {
                    ui.p.fill_rrect(r, 8.0, pal.accent.with_alpha(0.22));
                } else if input.hover(&r) {
                    ui.p.fill_rrect(r, 8.0, pal.hover);
                }
                ui.p.glyph(
                    pg.glyph(),
                    Rect::new(r.x + 12.0, r.cy() - 9.0, 18.0, 18.0),
                    if sel { pal.accent } else { pal.fg },
                );
                ui.p.text_in(
                    pg.label(),
                    Rect::new(r.x + 42.0, r.y, r.w - 46.0, r.h),
                    size,
                    Weight::Regular,
                    pal.fg,
                    HAlign::Left,
                );
                ui::note_control("section", pg.label(), r, sel);
                if sel && self.focus == Focus::Pages {
                    ui.p.stroke_rrect(r.inset(1.0), 7.0, 2.0, pal.accent);
                }
                if input.clicked(&r) && !sel {
                    self.page = pg;
                    self.thumbs.clear();
                    self.stage = None;
                    self.to_top();
                    self.picker = None;
                    (self.keys_ui, self.sure) = (KeysUi::default(), false);
                }
            }
            // Scrollable content, inside the panel.
            let view = panel;
            if input.scroll != 0.0 && input.hover(&view) && ui.active.is_none() {
                self.scroll += input.scroll * 2.6;
            }
            let max = (self.content_h - view.h).max(0.0);
            self.scroll = self.scroll.clamp(0.0, max);
            self.shown = self.shown.clamp(0.0, max);
            self.glide(cfg.general.animations);
            // In whole pixels: the text stays sharp while it moves.
            let shown = (self.shown * ui.p.s).round() / ui.p.s;
            ui.p.set_clip(Some(view));
            let (cx, cw) = content_column(view);
            let top = view.y + 4.0 - shown;
            let focus = if let Focus::Row(i) = self.focus { Some(i) } else { None };
            let mut f = Form {
                ui: &mut ui,
                x: cx,
                w: cw,
                y: top,
                view,
                focus,
                keys,
                rows: 0,
                focus_rect: None,
                picker: &mut self.picker,
                thumbs: &mut self.thumbs,
                dragging,
                now,
                playing: &mut self.playing,
                stage: &mut self.stage,
                keys_ui: &mut self.keys_ui,
                sure: &mut self.sure,
                play_seen: false,
                play_hot: false,
            };
            ui::control_context(self.page.label());
            changed |= Self::page_content(self.page, &mut f, cfg, info, &mut cmds);
            let end = f.y + 26.0;
            let focus_rect = f.focus_rect;
            let rows = f.rows;
            let play_seen = f.play_seen;
            let still_on = f.play_hot;
            if !still_on {
                self.playing = None;
            }
            self.animating = play_seen;
            self.focus_rect = focus_rect;
            // The height changed (something opened or closed): the position is corrected in another frame.
            self.again |= self.content_h != end - top;
            self.content_h = end - top;
            if rows != self.rows {
                if let Focus::Row(i) = self.focus {
                    self.focus = if rows == 0 { Focus::Pages } else { Focus::Row(i.min(rows - 1)) };
                    self.again = true;
                }
                self.rows = rows;
            }
            // Make the focused row fully visible.
            if let Some(r) = focus_rect
                && std::mem::take(&mut follow)
            {
                // `r` is where it was drawn, which may not yet be where the page is going.
                let before = self.scroll;
                if r.y + shown - before < view.y + 12.0 {
                    self.scroll = shown - (view.y + 12.0 - r.y);
                } else if r.bottom() + shown - before > view.bottom() - 12.0 {
                    self.scroll = shown + r.bottom() - view.bottom() + 12.0;
                }
                self.scroll = self.scroll.clamp(0.0, (self.content_h - view.h).max(0.0));
                self.again |= self.scroll != before;
            }
            ui.p.set_clip(None);
            // With no line to cut the content, it fades: that also tells there is more.
            let more = (self.content_h - view.h - shown).max(0.0);
            let clear = panel_bg.with_alpha(0.0);
            if shown > 0.0 {
                let r = Rect::new(cx, view.y, cw, FADE_H);
                ui.p.fill_rrect_vgrad(r, 0.0, panel_bg.with_alpha((shown / FADE_H).min(1.0)), clear);
            }
            if more > 0.0 {
                let r = Rect::new(cx, view.bottom() - FADE_H, cw, FADE_H);
                ui.p.fill_rrect_vgrad(r, 0.0, clear, panel_bg.with_alpha((more / FADE_H).min(1.0)));
            }
            changed |= ui.changed;
            self.bar.paint(ui.p, pal, &bar_input, lane, view.h, self.content_h, shown);
        }
        // The sections are drawn before handling the click: without another frame, the title and the
        // marked section stayed stale until the mouse moved.
        if self.page != page_before {
            self.again = true;
        }
        self.active = active;
        // A control was released or something changed: the drawings catch up in the frames that follow.
        self.again |= changed || dragging && self.active.is_none();
        // A click is handled after drawing what it changes (“Press the keys…”, “Yes, reset”).
        self.again |= self.input.just_released || keys.press;
        self.input.end_frame();
        if changed {
            cfg.sanitize();
        }
        (changed, cmds)
    }
}
