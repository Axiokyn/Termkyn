//! What the terminal window and the settings one have in common, so the program can
//! handle them the same way on Wayland and on X11.

use crate::app::{App, Pointer};
use crate::chrome::Chrome;
use crate::geom::Rect;
use crate::view::Area;
use termkyn_vt::keys::{Button, Input};
use tiny_skia::Pixmap;

pub trait Face {
    fn chrome(&self) -> &Chrome;
    /// The window state changed.
    fn set_window(&mut self, w: WindowState);
    fn resize(&mut self, w: f32, h: f32, scale: f32);
    fn key(&mut self, i: &Input, now: f64);
    fn commit(&mut self, text: &str, now: f64);
    fn compose(&mut self, text: &str);
    fn motion(&mut self, x: f32, y: f32, now: f64);
    fn leave(&mut self, now: f64);
    fn press(&mut self, b: Button, x: f32, y: f32, now: f64);
    fn release(&mut self, b: Button, x: f32, y: f32, now: f64);
    fn wheel(&mut self, dx: f32, dy: f32, exact: bool, now: f64);
    fn render(&mut self, now: f64);
    fn damage(&mut self) -> Vec<Area>;
    fn pixmap(&self) -> Option<&Pixmap>;
    fn caret(&self) -> Option<Rect>;
    fn next(&self, now: f64) -> Option<f64>;
    fn pointer(&self) -> Pointer;
    fn paste(&mut self, text: &str);
    fn close(&mut self);
    /// Can you see what is behind? (to request the blur).
    fn see_through(&self) -> bool;
}

/// How the window is, according to the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowState {
    pub active: bool,
    pub maximized: bool,
    pub fullscreen: bool,
    /// The frame is our own (otherwise, the desktop draws it).
    pub csd: bool,
    /// No transparency or shadow: there is nobody to blend them.
    pub flat: bool,
}

impl Default for WindowState {
    fn default() -> Self {
        WindowState { active: false, maximized: false, fullscreen: false, csd: true, flat: false }
    }
}

impl Chrome {
    /// Applies the state. `true` if the shape of the window changed.
    pub fn set(&mut self, w: WindowState) -> bool {
        let new = (w.csd && !w.fullscreen, w.maximized || w.fullscreen, w.flat);
        let old = (self.csd, self.maximized, self.flat);
        (self.csd, self.maximized, self.flat) = new;
        new != old
    }
}

impl Face for App {
    fn chrome(&self) -> &Chrome {
        &self.chrome
    }

    fn set_window(&mut self, w: WindowState) {
        let full = std::mem::replace(&mut self.fullscreen, w.fullscreen) != w.fullscreen;
        if self.chrome.set(w) || full {
            self.window_changed();
        }
        self.set_focus(w.active);
    }

    fn resize(&mut self, w: f32, h: f32, scale: f32) {
        App::resize(self, w, h, scale);
    }

    fn key(&mut self, i: &Input, now: f64) {
        App::key(self, i, now);
    }

    fn commit(&mut self, text: &str, now: f64) {
        App::commit(self, text, now);
    }

    fn compose(&mut self, text: &str) {
        App::compose(self, text);
    }

    fn motion(&mut self, x: f32, y: f32, now: f64) {
        App::motion(self, x, y, now);
    }

    fn leave(&mut self, now: f64) {
        App::leave(self, now);
    }

    fn press(&mut self, b: Button, x: f32, y: f32, now: f64) {
        App::press(self, b, x, y, now);
    }

    fn release(&mut self, b: Button, x: f32, y: f32, now: f64) {
        App::release(self, b, x, y, now);
    }

    fn wheel(&mut self, dx: f32, dy: f32, exact: bool, now: f64) {
        App::wheel(self, dx, dy, exact, now);
    }

    fn render(&mut self, now: f64) {
        App::render(self, now);
    }

    fn damage(&mut self) -> Vec<Area> {
        App::damage(self)
    }

    fn pixmap(&self) -> Option<&Pixmap> {
        App::pixmap(self)
    }

    fn caret(&self) -> Option<Rect> {
        App::caret(self)
    }

    fn next(&self, now: f64) -> Option<f64> {
        App::next(self, now)
    }

    fn pointer(&self) -> Pointer {
        self.pointer
    }

    fn paste(&mut self, text: &str) {
        App::paste(self, text);
    }

    fn close(&mut self) {
        self.close_window();
    }

    fn see_through(&self) -> bool {
        self.cfg.look.bg_opacity < 0.995
    }
}
