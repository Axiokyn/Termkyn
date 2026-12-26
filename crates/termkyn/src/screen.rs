//! What Wayland and X11 share: what they report and what can be asked of them.

use crate::kbd::Stroke;
use std::os::fd::{BorrowedFd, OwnedFd};
use termkyn_core::app::Pointer;
use termkyn_core::chrome::ResizeEdge;
use termkyn_core::config::Edge;
use termkyn_core::face::WindowState;
use termkyn_core::geom::Rect;
use termkyn_core::view::Area;
use termkyn_vt::keys::{Button, Kind};
use tiny_skia::{Pixmap, PixmapMut};

pub type WinId = u64;

/// Something that happened in a window.
#[derive(Debug)]
pub enum Ev {
    /// New size, scale and state. It is drawn even if nothing changed.
    Configure(WinId, Conf),
    Key(WinId, Stroke, Kind),
    /// From an input method.
    Commit(WinId, String),
    Compose(WinId, String),
    Motion(WinId, f32, f32),
    Leave(WinId),
    Press(WinId, Button, f32, f32),
    Release(WinId, Button, f32, f32),
    /// In wheel notches; `exact`: in pixels.
    Wheel {
        win: WinId,
        dx: f32,
        dy: f32,
        exact: bool,
    },
    Close(WinId),
    /// The copied content arrived.
    Paste(WinId, String),
    /// It is going to arrive through here. `files`: they are files dropped on top.
    Pipe {
        win: WinId,
        fd: OwnedFd,
        files: bool,
    },
    /// It can be drawn again.
    Ready,
    /// What was being shown got lost: it has to be sent again.
    Expose(WinId),
    /// The desktop turned the blur on or off.
    Blur,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conf {
    /// `None`: whichever the window wants.
    pub size: Option<(f32, f32)>,
    /// The size already includes the shadow.
    pub whole: bool,
    /// The largest that fits on the screen.
    pub bounds: Option<(f32, f32)>,
    pub scale: f32,
    /// Against an edge of the screen: the desktop chose that size.
    pub tiled: bool,
    pub state: WindowState,
}

/// What a new window has to be like.
#[derive(Clone, Debug)]
pub struct Spec {
    pub title: String,
    pub kind: Kindw,
    /// Width and height, without the shadow; and the minimum.
    pub size: (f32, f32),
    pub min: (f32, f32),
    pub maximized: bool,
    /// Permission to come to the front (it comes from whoever opened it).
    pub token: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kindw {
    Window,
    /// It drops down from an edge of the screen.
    DropDown {
        edge: Edge,
        w: f32,
        h: f32,
    },
}

/// The window's shape for the desktop, in logical points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// Everything, with the shadow.
    pub size: (f32, f32),
    /// Without the shadow.
    pub window: Rect,
    /// What receives the pointer (`None`: everything).
    pub input: Option<Rect>,
    pub radius: f32,
    /// Ask for what is behind to be blurred.
    pub blur: bool,
}

pub trait Screen {
    /// Where the news arrives.
    fn fd(&self) -> BorrowedFd<'_>;
    /// Sends what is pending before waiting. `true`: there are already things to handle.
    fn before_wait(&mut self) -> Result<bool, String>;
    fn after_wait(&mut self, readable: bool) -> Result<(), String>;
    /// When to come back even if nothing happens (key repeat).
    fn deadline(&self) -> Option<f64>;
    fn events(&mut self, now: f64) -> Vec<Ev>;

    fn open(&mut self, id: WinId, spec: &Spec);
    fn close(&mut self, id: WinId);
    fn shape(&mut self, id: WinId, s: Shape);
    /// Can it be drawn now?
    fn ready(&self, id: WinId, now: f64) -> Ready;
    /// Shows a frame. `false`: there is no room yet; try again.
    fn present(&mut self, id: WinId, pm: &Pixmap, damage: &[Area]) -> bool;
    /// Does it lend images to draw on? Then the window does not need one of its own.
    fn lends(&self) -> bool {
        false
    }
    /// One of this size, with the last frame. `true`: it has to be drawn whole, and if that is what was
    /// going to happen anyway (`whole`) nothing is copied. `None`: there is none free yet; try again.
    fn lend(&mut self, _id: WinId, _size: (u32, u32), _whole: bool) -> Option<(PixmapMut<'_>, bool)> {
        None
    }
    /// Shows what was drawn on the one lent. `false`: it could not be, and it has to be drawn again.
    fn show(&mut self, _id: WinId, _damage: &[Area]) -> bool {
        false
    }
    /// Nothing moves in that window: whatever memory is only for drawing the next frame can go.
    fn rest(&mut self, _id: WinId) {}

    fn title(&mut self, id: WinId, t: &str);
    fn pointer(&mut self, id: WinId, p: Pointer);
    fn caret(&mut self, id: WinId, r: Rect);
    fn start_move(&mut self, id: WinId);
    fn start_resize(&mut self, id: WinId, e: ResizeEdge);
    fn minimize(&mut self, id: WinId);
    fn maximize(&mut self, id: WinId, on: bool);
    fn fullscreen(&mut self, id: WinId, on: bool);
    /// Brings it to the front.
    fn raise(&mut self, id: WinId, token: Option<String>);
    /// A permission for another application to come to the front (when opening a link).
    fn token(&mut self, id: WinId) -> Option<String>;

    fn copy(&mut self, text: String, primary: bool);
    /// Asks for the copied content: it arrives with `Ev::Paste` or `Ev::Pipe`.
    fn ask(&mut self, id: WinId, primary: bool);
    fn has_blur(&self) -> bool;
    /// Can it be placed against an edge of the screen?
    fn has_edges(&self) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ready {
    Now,
    /// At this time.
    At(f64),
    /// When it reports with `Ev::Ready`.
    Later,
}
