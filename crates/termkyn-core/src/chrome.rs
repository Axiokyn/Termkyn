//! The settings window's own frame, like Sonkore's: without the system bar, with a top bar that
//! moves the window, window buttons in whichever style is chosen, rounded corners, shadow and
//! edges to resize it.

use crate::color::Rgba;
use crate::config::WindowButtons;
use crate::geom::Rect;
use crate::gfx::Painter;
use crate::theme::Palette;
use crate::ui::Input;
use tiny_skia::{Path, PathBuilder};

/// Shadow around the window (not maximized): how much larger the surface is on each side.
pub const MARGIN: f32 = 24.0;
/// Radius of the window corners.
pub const RADIUS: f32 = 10.0;
/// Height of the top bar: the one in the settings windows and the one with the tabs.
pub const TOP_H: f32 = 52.0;
pub const TABS_H: f32 = 36.0;
/// Strip for resizing: both inside the window and outside (over the shadow). Outside it is
/// wide, since that is where people look for it; inside it is not, so as not to cover the
/// scrollbar.
pub const GRIP_IN: f32 = 5.0;
pub const GRIP_OUT: f32 = 14.0;
/// Without a shadow there is no outside: the whole strip goes inside.
const GRIP_FLAT: f32 = 8.0;
/// Length of the corners for resizing diagonally.
const GRIP_CORNER: f32 = 32.0;
pub const SHADOW_BLUR: f32 = 10.0;
pub const SHADOW_DY: f32 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WinButton {
    Minimize,
    Maximize,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonStyle {
    /// Thin strokes, no background.
    Stroke,
    /// Tall strips up to the edge.
    Block,
    /// Three colored circles, on the left.
    Lights,
    /// Glyphs over small discs.
    Chip,
}

impl ButtonStyle {
    pub fn of(choice: WindowButtons) -> ButtonStyle {
        match choice {
            WindowButtons::Stroke => ButtonStyle::Stroke,
            WindowButtons::Block => ButtonStyle::Block,
            WindowButtons::Lights => ButtonStyle::Lights,
            WindowButtons::Chip => ButtonStyle::Chip,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeEdge {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// What is under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// Over the shadow, away from the window.
    Outside,
    Content,
    TitleBar,
    Button(WinButton),
    Resize(ResizeEdge),
}

/// Which buttons go on each side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ButtonLayout {
    pub left: Vec<WinButton>,
    pub right: Vec<WinButton>,
}

impl Default for ButtonLayout {
    fn default() -> Self {
        ButtonLayout { left: Vec::new(), right: vec![WinButton::Minimize, WinButton::Maximize, WinButton::Close] }
    }
}

impl ButtonLayout {
    /// KWin's letters (`ButtonsOnLeft` / `ButtonsOnRight`): I = minimize, A = maximize,
    /// X = close. The others (menu, help, on all desktops…) do not go here.
    pub fn from_kwin(left: &str, right: &str) -> ButtonLayout {
        let parse = |s: &str| {
            s.chars()
                .filter_map(|c| match c {
                    'I' => Some(WinButton::Minimize),
                    'A' => Some(WinButton::Maximize),
                    'X' => Some(WinButton::Close),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let l = ButtonLayout { left: parse(left), right: parse(right) };
        if l.left.is_empty() && l.right.is_empty() { ButtonLayout::default() } else { l }
    }

    /// What the user chose in Plasma (System Settings → Window Decorations → Buttons).
    pub fn detect() -> ButtonLayout {
        let ini = crate::xdg::read_ini(&crate::xdg::config_home().join("kwinrc"));
        let Some(sec) = ini.get("org.kde.kdecoration2") else { return ButtonLayout::default() };
        // KWin's factory values when the key is missing.
        let left = sec.get("ButtonsOnLeft").map_or("MS", String::as_str);
        let right = sec.get("ButtonsOnRight").map_or("HIAX", String::as_str);
        ButtonLayout::from_kwin(left, right)
    }
}

/// Window state that matters for the frame.
#[derive(Clone, Debug)]
pub struct Chrome {
    /// `false`: the compositor draws its own frame (no buttons or shadow of ours).
    pub csd: bool,
    /// Only when maximized does it go without a shadow and with square corners. Snapped to half the
    /// screen (tiled) it stays the same as floating, like the other Plasma windows.
    pub maximized: bool,
    /// With nobody to blend the windows (bare X11): no shadow or corners, but it still resizes.
    pub flat: bool,
    pub active: bool,
    pub style: ButtonStyle,
    pub layout: ButtonLayout,
    pub can_minimize: bool,
    pub can_maximize: bool,
    /// Height of the top bar.
    pub top: f32,
}

impl Default for Chrome {
    fn default() -> Self {
        Chrome {
            csd: true,
            maximized: false,
            flat: false,
            active: true,
            style: ButtonStyle::Stroke,
            layout: ButtonLayout::default(),
            can_minimize: true,
            can_maximize: true,
            top: TOP_H,
        }
    }
}

impl Chrome {
    fn floating(&self) -> bool {
        self.csd && !self.maximized
    }

    /// How much larger the surface is on each side (the shadow).
    pub fn margin(&self) -> f32 {
        if self.floating() && !self.flat { MARGIN } else { 0.0 }
    }

    pub fn radius(&self) -> f32 {
        if self.floating() && !self.flat { RADIUS } else { 0.0 }
    }

    /// The window inside a surface of `w` × `h`.
    pub fn window(&self, w: f32, h: f32) -> Rect {
        let m = self.margin();
        Rect::new(m, m, (w - 2.0 * m).max(0.0), (h - 2.0 * m).max(0.0))
    }

    /// What receives the pointer: the window and a thin strip around it for resizing.
    pub fn input_rect(&self, w: f32, h: f32) -> Option<Rect> {
        if self.margin() <= 0.0 {
            return None;
        }
        let win = self.window(w, h);
        Some(Rect::new(win.x - GRIP_OUT, win.y - GRIP_OUT, win.w + 2.0 * GRIP_OUT, win.h + 2.0 * GRIP_OUT))
    }

    fn shown(&self, b: WinButton) -> bool {
        match b {
            WinButton::Minimize => self.can_minimize,
            WinButton::Maximize => self.can_maximize,
            WinButton::Close => true,
        }
    }

    /// Which buttons go on each side, depending on the style.
    fn sides(&self) -> (Vec<WinButton>, Vec<WinButton>) {
        use WinButton::*;
        let (l, r) = match self.style {
            // Always on the left, close first.
            ButtonStyle::Lights => (vec![Close, Minimize, Maximize], Vec::new()),
            ButtonStyle::Block | ButtonStyle::Chip => (Vec::new(), vec![Minimize, Maximize, Close]),
            ButtonStyle::Stroke => (self.layout.left.clone(), self.layout.right.clone()),
        };
        let keep = |v: Vec<WinButton>| v.into_iter().filter(|b| self.shown(*b)).collect::<Vec<_>>();
        (keep(l), keep(r))
    }

    /// Size of a button, gap between buttons and distance to the edge.
    fn cell(&self) -> (f32, f32, f32, f32) {
        match self.style {
            ButtonStyle::Stroke => (28.0, 28.0, 2.0, 12.0),
            ButtonStyle::Block => (46.0, BLOCK_H, 0.0, 0.0),
            ButtonStyle::Lights => (20.0, 20.0, 0.0, 14.0),
            ButtonStyle::Chip => (26.0, 26.0, 10.0, 12.0),
        }
    }

    /// The buttons and their rectangle (where clicks are taken).
    pub fn buttons(&self, win: Rect) -> Vec<(WinButton, Rect)> {
        if !self.csd {
            return Vec::new();
        }
        let (bw, bh, gap, edge) = self.cell();
        let y = if self.style == ButtonStyle::Block { win.y } else { win.y + ((self.top - bh) * 0.5).round() };
        let (left, right) = self.sides();
        let mut out = Vec::new();
        let mut x = win.x + edge;
        for b in left {
            out.push((b, Rect::new(x, y, bw, bh)));
            x += bw + gap;
        }
        let mut x = win.right() - edge - right.len() as f32 * (bw + gap) + gap;
        for b in right {
            out.push((b, Rect::new(x, y, bw, bh)));
            x += bw + gap;
        }
        out
    }

    /// Width taken by the buttons on the left (to shift the logo).
    pub fn left_width(&self, win: Rect) -> f32 {
        let left: Vec<Rect> =
            self.buttons(win).into_iter().filter(|(_, r)| r.cx() < win.cx()).map(|(_, r)| r).collect();
        left.iter().map(|r| r.right()).fold(win.x, f32::max) - win.x
    }

    /// What is at (`x`, `y`) of a surface of `w` × `h`.
    pub fn hit(&self, w: f32, h: f32, x: f32, y: f32) -> Hit {
        let win = self.window(w, h);
        if self.floating() {
            let grip = if self.margin() > 0.0 { GRIP_IN } else { GRIP_FLAT };
            let outer = Rect::new(win.x - GRIP_OUT, win.y - GRIP_OUT, win.w + 2.0 * GRIP_OUT, win.h + 2.0 * GRIP_OUT);
            if !outer.contains(x, y) {
                return Hit::Outside;
            }
            let top = y < win.y + grip;
            let bottom = y >= win.bottom() - grip;
            let left = x < win.x + grip;
            let right = x >= win.right() - grip;
            // Near a corner, the strip gets longer to make the diagonal easier to grab.
            let near_top = y < win.y + GRIP_CORNER;
            let near_bottom = y >= win.bottom() - GRIP_CORNER;
            let near_left = x < win.x + GRIP_CORNER;
            let near_right = x >= win.right() - GRIP_CORNER;
            let edge = if (top && near_left) || (left && near_top) {
                Some(ResizeEdge::TopLeft)
            } else if (top && near_right) || (right && near_top) {
                Some(ResizeEdge::TopRight)
            } else if (bottom && near_left) || (left && near_bottom) {
                Some(ResizeEdge::BottomLeft)
            } else if (bottom && near_right) || (right && near_bottom) {
                Some(ResizeEdge::BottomRight)
            } else if top {
                Some(ResizeEdge::Top)
            } else if bottom {
                Some(ResizeEdge::Bottom)
            } else if left {
                Some(ResizeEdge::Left)
            } else if right {
                Some(ResizeEdge::Right)
            } else {
                None
            };
            if let Some(e) = edge {
                // Inside the window, buttons flush with the edge (Windows style) win: to
                // resize from that corner there is the outer strip.
                let on_button = self.buttons(win).iter().any(|(_, r)| r.contains(x, y));
                if !(on_button && win.contains(x, y)) {
                    return Hit::Resize(e);
                }
            }
        } else if !win.contains(x, y) {
            return Hit::Outside;
        }
        if let Some((b, _)) = self.buttons(win).into_iter().find(|(_, r)| r.contains(x, y)) {
            return Hit::Button(b);
        }
        if y < win.y + self.top { Hit::TitleBar } else { Hit::Content }
    }

    /// Shadow, rounded background and thin border of the window.
    pub fn paint_frame(&self, p: &mut Painter, win: Rect, bg: Rgba, pal: &Palette) {
        let r = self.radius();
        if self.margin() > 0.0 {
            let a = match (pal.dark, self.active) {
                (true, true) => 0.55,
                (true, false) => 0.35,
                (false, true) => 0.30,
                (false, false) => 0.18,
            };
            let blur = if self.active { SHADOW_BLUR } else { SHADOW_BLUR * 0.7 };
            // The window is opaque: the middle of the shadow is not visible.
            p.shadow_under(win, r, blur, Rgba::BLACK.with_alpha(a), SHADOW_DY);
        }
        p.fill_rrect(win, r, bg);
        if self.margin() > 0.0 {
            let border = if pal.dark { Rgba::WHITE.with_alpha(0.09) } else { Rgba::BLACK.with_alpha(0.14) };
            p.stroke_rrect(win.inset(0.5), (r - 0.5).max(0.0), 1.0, border);
        }
    }

    /// Draws the buttons. Returns the one that was clicked.
    pub fn paint_buttons(&self, p: &mut Painter, win: Rect, pal: &Palette, input: &Input) -> Option<WinButton> {
        let buttons = self.buttons(win);
        let group_hot = buttons.iter().any(|(_, r)| input.hover(r));
        let mut clicked = None;
        for (b, r) in &buttons {
            let hot = input.hover(r);
            let down = hot && input.down && input.press_pos.is_some_and(|(x, y)| r.contains(x, y));
            crate::ui::note_control("window", &format!("{b:?}"), *r, false);
            if input.clicked(r) {
                clicked = Some(*b);
            }
            match self.style {
                ButtonStyle::Stroke => self.paint_stroke(p, *b, *r, pal, hot, down),
                ButtonStyle::Block => self.paint_block(p, *b, *r, win, pal, hot, down),
                ButtonStyle::Lights => self.paint_lights(p, *b, *r, group_hot, down),
                ButtonStyle::Chip => self.paint_chip(p, *b, *r, pal, hot, down),
            }
        }
        clicked
    }

    fn ink(&self, pal: &Palette) -> Rgba {
        if self.active { pal.fg } else { pal.fg_dim }
    }

    fn paint_stroke(&self, p: &mut Painter, b: WinButton, r: Rect, pal: &Palette, hot: bool, down: bool) {
        let close = b == WinButton::Close;
        let bg = if close && hot {
            Some(if down { Rgba::rgb8(0xb8, 0x31, 0x3f) } else { Rgba::rgb8(0xda, 0x44, 0x53) })
        } else if hot {
            Some(pal.fg.with_alpha(if down { 0.20 } else { 0.12 }))
        } else {
            None
        };
        if let Some(c) = bg {
            p.fill_circle(r.cx(), r.cy(), 11.0, c);
        }
        let ink = if close && hot { Rgba::WHITE } else { self.ink(pal) };
        let (cx, cy) = (r.cx(), r.cy());
        match b {
            WinButton::Minimize => polyline(p, &[(cx - 4.5, cy - 2.0), (cx, cy + 2.5), (cx + 4.5, cy - 2.0)], 1.3, ink),
            WinButton::Maximize if self.maximized => {
                polygon(p, &[(cx, cy - 4.5), (cx + 4.5, cy), (cx, cy + 4.5), (cx - 4.5, cy)], 1.3, ink)
            }
            WinButton::Maximize => polyline(p, &[(cx - 4.5, cy + 2.0), (cx, cy - 2.5), (cx + 4.5, cy + 2.0)], 1.3, ink),
            WinButton::Close => cross(p, cx, cy, 4.0, 1.3, ink),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_block(&self, p: &mut Painter, b: WinButton, r: Rect, win: Rect, pal: &Palette, hot: bool, down: bool) {
        let close = b == WinButton::Close;
        let bg = if close && hot {
            Some(if down { Rgba::rgb8(0xb3, 0x26, 0x18) } else { Rgba::rgb8(0xc4, 0x2b, 0x1c) })
        } else if hot {
            Some(pal.fg.with_alpha(if down { 0.12 } else { 0.08 }))
        } else {
            None
        };
        if let Some(c) = bg {
            // It hangs from the edge: square at the top and rounded at the bottom. The corner one also
            // follows the curve of the window.
            let corner = if (r.right() - win.right()).abs() < 0.5 { self.radius() } else { 0.0 };
            if let Some(path) = rounded_corners(r, [0.0, corner, BLOCK_RADIUS, BLOCK_RADIUS]) {
                p.fill_path(&path, c);
            }
        }
        let ink = if close && hot { Rgba::WHITE } else { self.ink(pal) };
        let (cx, cy) = (r.cx().round(), r.cy().round());
        match b {
            WinButton::Minimize => p.line(cx - 5.0, cy + 0.5, cx + 5.0, cy + 0.5, 1.0, ink),
            WinButton::Maximize if self.maximized => {
                p.stroke_rrect(Rect::new(cx - 5.0, cy - 3.0, 8.0, 8.0), 1.5, 1.0, ink);
                polyline(p, &[(cx - 3.0, cy - 5.0), (cx + 5.0, cy - 5.0), (cx + 5.0, cy + 3.0)], 1.0, ink);
            }
            WinButton::Maximize => p.stroke_rrect(Rect::new(cx - 5.0, cy - 5.0, 10.0, 10.0), 1.5, 1.0, ink),
            WinButton::Close => cross(p, cx, cy, 5.0, 1.0, ink),
        }
    }

    fn paint_lights(&self, p: &mut Painter, b: WinButton, r: Rect, group_hot: bool, down: bool) {
        let base = if !self.active && !group_hot {
            Rgba::rgb8(0x5a, 0x5b, 0x60)
        } else {
            match b {
                WinButton::Close => Rgba::rgb8(0xff, 0x5f, 0x57),
                WinButton::Minimize => Rgba::rgb8(0xfe, 0xbc, 0x2e),
                WinButton::Maximize => Rgba::rgb8(0x28, 0xc8, 0x40),
            }
        };
        let c = if down { base.mix(Rgba::BLACK, 0.2) } else { base };
        let (cx, cy) = (r.cx(), r.cy());
        p.fill_circle(cx, cy, 6.5, c);
        if let Some(ring) = PathBuilder::from_circle(cx, cy, 6.0) {
            p.stroke_path(&ring, 1.0, Rgba::BLACK.with_alpha(0.18));
        }
        if group_hot {
            let ink = Rgba::BLACK.with_alpha(0.6);
            match b {
                WinButton::Close => cross(p, cx, cy, 2.6, 1.2, ink),
                WinButton::Minimize => p.line(cx - 3.2, cy, cx + 3.2, cy, 1.2, ink),
                WinButton::Maximize => {
                    // The two diagonal arrows.
                    polygon(p, &[(cx - 3.0, cy + 3.0), (cx - 3.0, cy - 1.2), (cx + 1.2, cy + 3.0)], 0.0, ink);
                    polygon(p, &[(cx + 3.0, cy - 3.0), (cx + 3.0, cy + 1.2), (cx - 1.2, cy - 3.0)], 0.0, ink);
                }
            }
        }
    }

    fn paint_chip(&self, p: &mut Painter, b: WinButton, r: Rect, pal: &Palette, hot: bool, down: bool) {
        let a = if down {
            0.22
        } else if hot {
            0.16
        } else {
            0.09
        };
        p.fill_circle(r.cx(), r.cy(), 12.0, pal.fg.with_alpha(a));
        let ink = self.ink(pal);
        let (cx, cy) = (r.cx().round(), r.cy().round());
        match b {
            WinButton::Minimize => p.line(cx - 4.0, cy + 3.5, cx + 4.0, cy + 3.5, 1.5, ink),
            WinButton::Maximize if self.maximized => {
                p.stroke_rrect(Rect::new(cx - 3.0, cy - 3.0, 6.0, 6.0), 1.0, 1.5, ink);
            }
            WinButton::Maximize => p.stroke_rrect(Rect::new(cx - 4.0, cy - 4.0, 8.0, 8.0), 1.0, 1.5, ink),
            WinButton::Close => cross(p, cx, cy, 3.5, 1.5, ink),
        }
    }
}

/// Height of a strip button, the same in all the Axiokyn apps: it hangs from the edge and leaves a
/// bit of the bar free below.
const BLOCK_H: f32 = 32.0;
/// Bottom rounding of its box.
const BLOCK_RADIUS: f32 = 8.0;

/// Rectangle with one radius per corner: top left, top right, bottom right and bottom left.
fn rounded_corners(r: Rect, rads: [f32; 4]) -> Option<Path> {
    // Quarter circle with a cubic: how far away its control points are.
    const K: f32 = 1.0 - 0.552_284_8;
    let [tl, tr, br, bl] = rads.map(|v| v.min(r.w * 0.5).min(r.h * 0.5).max(0.0));
    let (x0, y0, x1, y1) = (r.x, r.y, r.right(), r.bottom());
    let mut pb = PathBuilder::new();
    pb.move_to(x0 + tl, y0);
    pb.line_to(x1 - tr, y0);
    pb.cubic_to(x1 - tr * K, y0, x1, y0 + tr * K, x1, y0 + tr);
    pb.line_to(x1, y1 - br);
    pb.cubic_to(x1, y1 - br * K, x1 - br * K, y1, x1 - br, y1);
    pb.line_to(x0 + bl, y1);
    pb.cubic_to(x0 + bl * K, y1, x0, y1 - bl * K, x0, y1 - bl);
    pb.line_to(x0, y0 + tl);
    pb.cubic_to(x0, y0 + tl * K, x0 + tl * K, y0, x0 + tl, y0);
    pb.close();
    pb.finish()
}

fn polyline(p: &mut Painter, pts: &[(f32, f32)], width: f32, c: Rgba) {
    let mut pb = PathBuilder::new();
    for (i, &(x, y)) in pts.iter().enumerate() {
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    if let Some(path) = pb.finish() {
        p.stroke_path(&path, width, c);
    }
}

/// Closed polygon: with `width` > 0 the outline, otherwise filled.
fn polygon(p: &mut Painter, pts: &[(f32, f32)], width: f32, c: Rgba) {
    let mut pb = PathBuilder::new();
    for (i, &(x, y)) in pts.iter().enumerate() {
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    pb.close();
    if let Some(path) = pb.finish() {
        if width > 0.0 {
            p.stroke_path(&path, width, c);
        } else {
            p.fill_path(&path, c);
        }
    }
}

fn cross(p: &mut Painter, cx: f32, cy: f32, r: f32, width: f32, c: Rgba) {
    p.line(cx - r, cy - r, cx + r, cy + r, width, c);
    p.line(cx - r, cy + r, cx + r, cy - r, width, c);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chrome(style: ButtonStyle) -> Chrome {
        Chrome { style, ..Chrome::default() }
    }

    #[test]
    fn kwin_letters() {
        let l = ButtonLayout::from_kwin("MS", "HIAX");
        assert!(l.left.is_empty());
        assert_eq!(l.right, vec![WinButton::Minimize, WinButton::Maximize, WinButton::Close]);
        let l = ButtonLayout::from_kwin("XAI", "M");
        assert_eq!(l.left, vec![WinButton::Close, WinButton::Maximize, WinButton::Minimize]);
        // No known button at all: the usual ones.
        assert_eq!(ButtonLayout::from_kwin("M", "S"), ButtonLayout::default());
    }

    #[test]
    fn what_is_under_the_pointer() {
        let c = chrome(ButtonStyle::Stroke);
        let (w, h) = (1000.0, 700.0);
        let win = c.window(w, h);
        assert_eq!(c.hit(w, h, 2.0, 2.0), Hit::Outside);
        // It can be grabbed from quite far outside, and the corners from even farther.
        assert_eq!(c.hit(w, h, win.x - 13.0, win.cy()), Hit::Resize(ResizeEdge::Left));
        assert_eq!(c.hit(w, h, win.right() + 13.0, win.cy()), Hit::Resize(ResizeEdge::Right));
        assert_eq!(c.hit(w, h, win.cx(), win.bottom() + 13.0), Hit::Resize(ResizeEdge::Bottom));
        assert_eq!(c.hit(w, h, win.right() + 10.0, win.bottom() - 30.0), Hit::Resize(ResizeEdge::BottomRight));
        assert_eq!(c.hit(w, h, win.x - 15.0, win.cy()), Hit::Outside);
        assert_eq!(c.hit(w, h, win.x + 2.0, win.y + 2.0), Hit::Resize(ResizeEdge::TopLeft));
        assert_eq!(c.hit(w, h, win.right() - 2.0, win.bottom() - 10.0), Hit::Resize(ResizeEdge::BottomRight));
        assert_eq!(c.hit(w, h, win.cx(), win.y + 20.0), Hit::TitleBar);
        assert_eq!(c.hit(w, h, win.cx(), win.y + TOP_H + 20.0), Hit::Content);
        for (b, r) in c.buttons(win) {
            assert_eq!(c.hit(w, h, r.cx(), r.cy()), Hit::Button(b));
            assert!(r.right() <= win.right() && r.y >= win.y && r.bottom() <= win.y + TOP_H);
        }
    }

    /// Whichever style is chosen, the buttons stay inside the bar with the tabs, which is the lowest
    /// of the two.
    #[test]
    fn the_buttons_fit_in_the_tab_bar() {
        use ButtonStyle::*;
        for style in [Stroke, Block, Lights, Chip] {
            let c = Chrome { top: TABS_H, ..chrome(style) };
            let win = c.window(1000.0, 700.0);
            for (_, r) in c.buttons(win) {
                assert!(r.y >= win.y && r.bottom() < win.y + TABS_H, "{style:?}: {r:?}");
            }
        }
    }

    /// On X11 with nobody to blend the windows there is no shadow, but it still resizes.
    #[test]
    fn resizes_without_a_shadow_too() {
        let c = Chrome { flat: true, ..chrome(ButtonStyle::Stroke) };
        assert_eq!((c.margin(), c.input_rect(800.0, 600.0)), (0.0, None));
        assert_eq!(c.hit(800.0, 600.0, 3.0, 300.0), Hit::Resize(ResizeEdge::Left));
        assert_eq!(c.hit(800.0, 600.0, 798.0, 598.0), Hit::Resize(ResizeEdge::BottomRight));
        assert_eq!(c.hit(800.0, 600.0, 400.0, 300.0), Hit::Content);
    }

    #[test]
    fn maximized_without_shadow_or_borders() {
        let c = Chrome { maximized: true, ..chrome(ButtonStyle::Stroke) };
        assert_eq!(c.margin(), 0.0);
        assert_eq!(c.input_rect(800.0, 600.0), None);
        assert_eq!(c.hit(800.0, 600.0, 1.0, 300.0), Hit::Content);
        assert_eq!(c.hit(800.0, 600.0, 400.0, 1.0), Hit::TitleBar);
    }

    #[test]
    fn mac_on_the_left_and_windows_in_the_corner() {
        let c = chrome(ButtonStyle::Lights);
        let win = c.window(1000.0, 700.0);
        let b = c.buttons(win);
        assert_eq!(b[0].0, WinButton::Close);
        assert!(b.iter().all(|(_, r)| r.cx() < win.cx()));
        assert!(c.left_width(win) > 60.0);
        let c = chrome(ButtonStyle::Block);
        let win = c.window(1000.0, 700.0);
        let b = c.buttons(win);
        let (last, r) = b[b.len() - 1];
        assert_eq!(last, WinButton::Close);
        assert_eq!((r.right(), r.y), (win.right(), win.y));
        // The close button wins over the top edge.
        assert_eq!(c.hit(1000.0, 700.0, r.cx(), r.y + 2.0), Hit::Button(WinButton::Close));
        assert_eq!(c.hit(1000.0, 700.0, r.right() - 1.0, r.y + 1.0), Hit::Button(WinButton::Close));
        assert_eq!(c.hit(1000.0, 700.0, r.right() + 6.0, r.y + 1.0), Hit::Resize(ResizeEdge::TopRight));
    }

    /// The box of a strip button is square against the top edge and rounded at the bottom; the
    /// close one, also at the window corner.
    #[test]
    fn strip_buttons_are_round_at_the_bottom() {
        let r = Rect::new(10.0, 0.0, 46.0, BLOCK_H);
        let covers = |rads: [f32; 4], x: f32, y: f32| {
            let mut pm = tiny_skia::Pixmap::new(70, 40).unwrap();
            let mut res = crate::gfx::test_res();
            let path = rounded_corners(r, rads).unwrap();
            Painter::new(pm.as_mut(), 1.0, &mut res).fill_path(&path, Rgba::WHITE);
            pm.pixel(x as u32, y as u32).unwrap().alpha() > 128
        };
        let min = [0.0, 0.0, BLOCK_RADIUS, BLOCK_RADIUS];
        let close = [0.0, RADIUS, BLOCK_RADIUS, BLOCK_RADIUS];
        assert!(covers(min, 10.5, 0.5) && covers(min, 55.5, 0.5) && covers(min, 33.0, 16.0));
        let low = BLOCK_H - 0.5;
        assert!(!covers(min, 10.5, low) && !covers(min, 55.5, low));
        assert!(covers(close, 10.5, 0.5) && !covers(close, 55.5, 0.5) && !covers(close, 55.5, low));
    }

    #[test]
    fn no_minimize_if_the_compositor_forbids_it() {
        let c = Chrome { can_minimize: false, ..chrome(ButtonStyle::Stroke) };
        let win = c.window(1000.0, 700.0);
        assert!(c.buttons(win).iter().all(|(b, _)| *b != WinButton::Minimize));
        let c = Chrome { csd: false, ..chrome(ButtonStyle::Stroke) };
        assert!(c.buttons(c.window(1000.0, 700.0)).is_empty());
    }
}
