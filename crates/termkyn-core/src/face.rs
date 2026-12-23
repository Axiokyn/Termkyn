//! What the terminal window and the settings one have in common, so the program can
//! handle them the same way on Wayland and on X11.

use crate::app::{App, Pointer};
use crate::chrome::Chrome;
use crate::geom::Rect;
use crate::view::Area;
use termkyn_vt::keys::{Button, Input};
use tiny_skia::{Pixmap, PixmapMut};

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
    /// What can be decided before drawing, so that programs start as soon as possible.
    fn settle(&mut self, _now: f64) {}
    /// Draws what changed on its own image, `pixmap`.
    fn render(&mut self, now: f64);
    /// The same on an image that is lent to it, which has the previous frame, or nothing yet
    /// (`blank`).
    fn render_to(&mut self, pm: &mut PixmapMut, blank: bool, now: f64);
    /// Does it draw everything in each frame? Then what the image has does not matter.
    fn whole(&self) -> bool {
        false
    }
    /// Its own image, already shown, is no longer needed: the next frame goes on one lent to it.
    fn drop_image(&mut self);
    /// The size of the window in pixels.
    fn pixels(&self) -> (u32, u32);
    fn damage(&mut self) -> Vec<Area>;
    fn pixmap(&self) -> Option<&Pixmap>;
    fn caret(&self) -> Option<Rect>;
    /// When to draw again, as seen from `now`: often it is “in a moment”, however late it is asked.
    /// That is why whoever waits does it through [`Due`].
    fn next(&self, now: f64) -> Option<f64>;
    fn pointer(&self) -> Pointer;
    fn paste(&mut self, text: &str);
    fn close(&mut self);
    /// Can you see what is behind? (to request the blur).
    fn see_through(&self) -> bool;
}

/// When a window has to be drawn again. It keeps the earliest time it asked for: on waking up it
/// is asked once more, and with only that answer (“in 16 ms”, again) the time would never come.
#[derive(Clone, Copy, Debug, Default)]
pub struct Due(Option<f64>);

impl Due {
    /// Asks the window and says when to come back.
    pub fn ask(&mut self, f: &dyn Face, now: f64) -> Option<f64> {
        self.0 = f.next(now).map(|t| self.0.map_or(t, |old| old.min(t)));
        self.0
    }

    /// Is it time to draw?
    pub fn is_now(&mut self, f: &dyn Face, now: f64) -> bool {
        self.ask(f, now).is_some_and(|t| t <= now + 0.0005)
    }

    /// It was drawn: what it asked for before no longer counts.
    pub fn done(&mut self) {
        self.0 = None;
    }
}

/// What a window drew while it ran on its own. Only the last two drawings are kept: at several
/// megabytes each, a few seconds of them would fill the machine's memory.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Ran {
    /// How many drawings there were, and how many looked different from the one before.
    pub drawn: usize,
    pub changes: usize,
    pub before: Option<Pixmap>,
    pub last: Option<Pixmap>,
}

/// Lets a window run on its own for `secs`, as the program does: it sleeps until the time it asked
/// for, draws only if that has come, and never faster than the screen.
#[cfg(test)]
pub(crate) fn alone(f: &mut dyn Face, now: &mut f64, secs: f64) -> Ran {
    const SCREEN: f64 = 1.0 / 144.0;
    let (mut due, mut ran, end, mut free) = (Due::default(), Ran::default(), *now + secs, *now);
    while let Some(t) = due.ask(f, *now).map(|t| t.max(free)).filter(|t| *t < end) {
        // Waking up always takes a little.
        *now = t.max(*now) + 0.0001;
        if !due.is_now(f, *now) {
            continue;
        }
        f.render(*now);
        due.done();
        free = *now + SCREEN;
        if f.damage().is_empty() {
            continue;
        }
        ran.drawn += 1;
        ran.before = ran.last.take();
        ran.last = f.pixmap().cloned();
        if let (Some(a), Some(b)) = (&ran.before, &ran.last) {
            ran.changes += usize::from(a.data() != b.data());
        }
    }
    *now = end;
    ran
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

    fn settle(&mut self, now: f64) {
        App::settle(self, now);
    }

    fn render(&mut self, now: f64) {
        App::render(self, now);
    }

    fn render_to(&mut self, pm: &mut PixmapMut, blank: bool, now: f64) {
        App::render_to(self, pm, blank, now);
    }

    fn drop_image(&mut self) {
        App::drop_image(self);
    }

    fn pixels(&self) -> (u32, u32) {
        App::pixels(self)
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
