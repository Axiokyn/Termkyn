//! X11: the same as Wayland for the desktops that do not have it yet. Also in pure Rust.

mod clip;

use crate::kbd::Kbd;
use crate::screen::{Conf, Ev, Kindw, Ready, Screen, Shape, Spec, WinId};
use crate::util::now;
use kbvm::xkb::x11::KbvmX11Ext;
use rustix::fs::MemfdFlags;
use std::collections::HashMap;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use termkyn_core::app::{Edge as Side, Pointer};
use termkyn_core::chrome::ResizeEdge;
use termkyn_core::config::Edge;
use termkyn_core::face::WindowState;
use termkyn_core::geom::Rect;
use termkyn_core::view::Area;
use termkyn_vt::keys::{Button, Kind};
use tiny_skia::Pixmap;
use x11rb::connection::{Connection, RequestConnection};
use x11rb::cursor::Handle;
use x11rb::errors::{ConnectionError, ReplyOrIdError};
use x11rb::protocol::Event;
use x11rb::protocol::randr::{self, ConnectionExt as _};
use x11rb::protocol::shm::{self, ConnectionExt as _};
use x11rb::protocol::sync::{self, ConnectionExt as _};
use x11rb::protocol::xkb::{self, ConnectionExt as _};
use x11rb::protocol::xproto::*;
use x11rb::resource_manager;
use x11rb::rust_connection::RustConnection;
use x11rb::utils::RawFdContainer;
use x11rb::wrapper::ConnectionExt as _;

x11rb::atom_manager! {
    pub Atoms: AtomsCookie {
        WM_PROTOCOLS,
        WM_DELETE_WINDOW,
        WM_CHANGE_STATE,
        _NET_WM_PING,
        _NET_WM_SYNC_REQUEST,
        _NET_WM_SYNC_REQUEST_COUNTER,
        _NET_WM_NAME,
        _NET_WM_ICON,
        _NET_WM_PID,
        _NET_WM_STATE,
        _NET_WM_STATE_MAXIMIZED_VERT,
        _NET_WM_STATE_MAXIMIZED_HORZ,
        _NET_WM_STATE_FULLSCREEN,
        _NET_WM_STATE_ABOVE,
        _NET_WM_STATE_SKIP_TASKBAR,
        _NET_WM_STATE_SKIP_PAGER,
        _NET_WM_STATE_STICKY,
        _NET_WM_MOVERESIZE,
        _NET_WM_USER_TIME,
        _NET_ACTIVE_WINDOW,
        _NET_STARTUP_ID,
        _NET_SUPPORTED,
        _GTK_FRAME_EXTENTS,
        _MOTIF_WM_HINTS,
        _KDE_NET_WM_BLUR_BEHIND_REGION,
        UTF8_STRING,
        CLIPBOARD,
        TARGETS,
        TIMESTAMP,
        TEXT,
        INCR,
        TERMKYN_PASTE,
        TERMKYN_DROP,
        XdndAware,
        XdndEnter,
        XdndPosition,
        XdndStatus,
        XdndLeave,
        XdndDrop,
        XdndFinished,
        XdndSelection,
        XdndTypeList,
        XdndActionCopy,
        TEXT_PLAIN: b"text/plain",
        TEXT_UTF8: b"text/plain;charset=utf-8",
        TEXT_URIS: b"text/uri-list",
    }
}

struct Win {
    id: WinId,
    xid: Window,
    gc: Gcontext,
    /// Size in pixels, with the shadow.
    size: (u16, u16),
    state: WindowState,
    shape: Option<Shape>,
    mapped: bool,
    pointer: Pointer,
    /// When another frame can be shown, and whether the server is still reading the previous one.
    next: f64,
    busy: Option<f64>,
    shm: Option<Shared>,
    counter: sync::Counter,
    /// The size the desktop asked for, to be confirmed when drawing it.
    sync: Option<sync::Int64>,
}

/// Memory shared with the server.
struct Shared {
    seg: shm::Seg,
    fd: OwnedFd,
    len: usize,
}

pub struct X11 {
    c: RustConnection,
    a: Atoms,
    root: Window,
    visual: Visualid,
    depth: u8,
    cmap: Colormap,
    /// There is someone to blend transparent windows, and the desktop understands custom shadows.
    shadows: bool,
    scale: f32,
    hz: f64,
    shm: bool,
    kbd: Kbd,
    device: Option<xkb::DeviceSpec>,
    xkb_event: bool,
    cursors: Option<Handle>,
    loaded: HashMap<Pointer, Cursor>,
    wins: Vec<Win>,
    evs: Vec<Ev>,
    down: Vec<u8>,
    time: Timestamp,
    /// Where the pointer is on the screen, and which button was clicked.
    at: (i16, i16),
    sel: clip::Selections,
    blank: Option<Cursor>,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl X11 {
    pub fn connect() -> Result<X11, String> {
        let (c, n) = RustConnection::connect(None).map_err(err)?;
        let setup = c.setup();
        let s = setup.roots.get(n).ok_or("no screen")?.clone();
        let a = Atoms::new(&c).map_err(err)?.reply().map_err(err)?;
        // Is there a compositor? It is the owner of a selection with the screen number.
        let name = format!("_NET_WM_CM_S{n}");
        let cm = c.intern_atom(false, name.as_bytes()).map_err(err)?.reply().map_err(err)?.atom;
        let mixes = c.get_selection_owner(cm).map_err(err)?.reply().is_ok_and(|r| r.owner != x11rb::NONE);
        let argb = s.allowed_depths.iter().filter(|d| d.depth == 32).flat_map(|d| &d.visuals);
        let argb =
            argb.filter(|v| v.class == VisualClass::TRUE_COLOR && v.red_mask == 0xff_0000).map(|v| v.visual_id).next();
        let (visual, depth) = match argb.filter(|_| mixes) {
            Some(v) => (v, 32),
            None => (s.root_visual, s.root_depth),
        };
        let cmap = c.generate_id().map_err(err)?;
        c.create_colormap(ColormapAlloc::NONE, cmap, s.root, visual).map_err(err)?;
        let supported = c.get_property(false, s.root, a._NET_SUPPORTED, AtomEnum::ATOM, 0, 4096).map_err(err)?.reply();
        let extents = supported.is_ok_and(|r| r.value32().is_some_and(|mut v| v.any(|x| x == a._GTK_FRAME_EXTENTS)));
        let db = resource_manager::new_from_default(&c).map_err(err)?;
        let dpi: f32 = db.get_value("Xft.dpi", "").ok().flatten().unwrap_or(96.0);
        let cursors = Handle::new(&c, n, &db).ok().and_then(|h| h.reply().ok());
        // With shared files (since version 1.2); over the network there are none.
        let shm = c.extension_information(shm::X11_EXTENSION_NAME).ok().flatten().is_some()
            && c.shm_query_version()
                .ok()
                .and_then(|r| r.reply().ok())
                .is_some_and(|v| (v.major_version, v.minor_version) >= (1, 2));
        let mut x = X11 {
            sel: clip::Selections::new(&c, s.root).map_err(err)?,
            root: s.root,
            visual,
            depth,
            cmap,
            shadows: depth == 32 && extents,
            scale: (dpi / 96.0).clamp(0.75, 5.0),
            hz: 60.0,
            shm,
            kbd: Kbd::default(),
            device: None,
            xkb_event: false,
            cursors,
            loaded: HashMap::new(),
            wins: Vec::new(),
            evs: Vec::new(),
            down: Vec::new(),
            time: x11rb::CURRENT_TIME,
            at: (0, 0),
            blank: None,
            a,
            c,
        };
        x.hz = x.refresh().unwrap_or(60.0);
        x.start_keyboard();
        Ok(x)
    }

    /// The frames per second of the fastest screen.
    fn refresh(&self) -> Option<f64> {
        let r = self.c.randr_get_screen_resources_current(self.root).ok()?.reply().ok()?;
        let mut best: f64 = 0.0;
        for crtc in r.crtcs {
            let i = self.c.randr_get_crtc_info(crtc, r.config_timestamp).ok()?.reply().ok()?;
            if let Some(m) = r.modes.iter().find(|m| m.id == i.mode) {
                best = best.max(f64::from(m.dot_clock) / (f64::from(m.htotal) * f64::from(m.vtotal)).max(1.0));
            }
        }
        (best > 20.0).then_some(best.min(500.0))
    }

    fn start_keyboard(&mut self) {
        if self.c.setup_xkb_extension().is_err() {
            eprintln!("termkyn: X11 without an XKB keyboard");
            return;
        }
        let core = xkb::ID::USE_CORE_KBD.into();
        let auto = xkb::PerClientFlag::DETECTABLE_AUTO_REPEAT;
        let none = xkb::BoolCtrl::default();
        let _ = self.c.xkb_per_client_flags(core, auto, auto, none, none, none);
        let ev = xkb::EventType::NEW_KEYBOARD_NOTIFY | xkb::EventType::MAP_NOTIFY;
        let parts = xkb::MapPart::KEY_TYPES | xkb::MapPart::KEY_SYMS | xkb::MapPart::MODIFIER_MAP;
        let aux = xkb::SelectEventsAux::new();
        let _ = self.c.xkb_select_events(core, xkb::EventType::default(), ev, parts, parts, &aux);
        self.device = self.c.get_xkb_core_device_id().ok();
        self.load_keymap();
    }

    fn load_keymap(&mut self) {
        let Some(d) = self.device else { return };
        match self.c.get_xkb_keymap(d) {
            Ok(m) => self.kbd.keymap(&m),
            Err(e) => eprintln!("termkyn: {e}"),
        }
    }

    fn win(&mut self, id: WinId) -> Option<&mut Win> {
        self.wins.iter_mut().find(|w| w.id == id)
    }

    fn by_xid(&mut self, x: Window) -> Option<&mut Win> {
        self.wins.iter_mut().find(|w| w.xid == x)
    }

    fn conf(&mut self, id: WinId) {
        let (scale, flat) = (self.scale, !self.shadows);
        let Some(w) = self.win(id) else { return };
        w.state.flat = flat;
        let size = (f32::from(w.size.0) / scale, f32::from(w.size.1) / scale);
        let c = Conf { size: Some(size), whole: true, bounds: None, scale, tiled: false, state: w.state };
        self.evs.push(Ev::Configure(id, c));
    }

    fn logical(&self, x: i16, y: i16) -> (f32, f32) {
        (f32::from(x) / self.scale, f32::from(y) / self.scale)
    }

    fn event(&mut self, e: Event) {
        match e {
            Event::ConfigureNotify(e) => {
                if let Some(w) = self.by_xid(e.window)
                    && w.size != (e.width, e.height)
                {
                    w.size = (e.width, e.height);
                    let id = w.id;
                    self.conf(id);
                }
            }
            Event::Expose(e) if e.count == 0 => {
                let (w, h) = (i32::from(e.x + e.width), i32::from(e.y + e.height));
                let _ = (w, h);
                if let Some(id) = self.by_xid(e.window).map(|w| w.id) {
                    self.evs.push(Ev::Expose(id));
                }
            }
            Event::PropertyNotify(e) => {
                self.time = e.time;
                if e.atom == self.a._NET_WM_STATE {
                    self.read_state(e.window);
                } else {
                    self.selection_property(&e);
                }
            }
            Event::ClientMessage(e) => self.message(&e),
            Event::FocusIn(e) if normal_focus(&e) => self.focus(e.event, true),
            Event::FocusOut(e) if normal_focus(&e) => self.focus(e.event, false),
            Event::KeyPress(e) => {
                self.time = e.time;
                self.key(&e, true);
            }
            Event::KeyRelease(e) => {
                self.time = e.time;
                self.key(&e, false);
            }
            Event::ButtonPress(e) => {
                self.time = e.time;
                self.at = (e.root_x, e.root_y);
                let Some(id) = self.by_xid(e.event).map(|w| w.id) else { return };
                let (x, y) = self.logical(e.event_x, e.event_y);
                let wheel = |dx, dy| Ev::Wheel { win: id, dx, dy, exact: false };
                self.evs.push(match e.detail {
                    1 => Ev::Press(id, Button::Left, x, y),
                    2 => Ev::Press(id, Button::Middle, x, y),
                    3 => Ev::Press(id, Button::Right, x, y),
                    4 => wheel(0.0, 1.0),
                    5 => wheel(0.0, -1.0),
                    6 => wheel(1.0, 0.0),
                    7 => wheel(-1.0, 0.0),
                    _ => return,
                });
            }
            Event::ButtonRelease(e) => {
                self.time = e.time;
                let Some(id) = self.by_xid(e.event).map(|w| w.id) else { return };
                let (x, y) = self.logical(e.event_x, e.event_y);
                let b = match e.detail {
                    1 => Button::Left,
                    2 => Button::Middle,
                    3 => Button::Right,
                    _ => return,
                };
                self.evs.push(Ev::Release(id, b, x, y));
            }
            Event::MotionNotify(e) => {
                self.time = e.time;
                self.at = (e.root_x, e.root_y);
                let (x, y) = self.logical(e.event_x, e.event_y);
                let Some(id) = self.by_xid(e.event).map(|w| w.id) else { return };
                if let Some(Ev::Motion(w, a, b)) = self.evs.last_mut()
                    && *w == id
                {
                    (*a, *b) = (x, y);
                } else {
                    self.evs.push(Ev::Motion(id, x, y));
                }
            }
            Event::EnterNotify(e) => {
                let (x, y) = self.logical(e.event_x, e.event_y);
                if let Some(id) = self.by_xid(e.event).map(|w| w.id) {
                    self.evs.push(Ev::Motion(id, x, y));
                }
            }
            // With a button pressed the pointer still belongs to the window even if it leaves: it only
            // goes away when released (`UNGRAB`).
            Event::LeaveNotify(e) if left(&e) => {
                if let Some(id) = self.by_xid(e.event).map(|w| w.id) {
                    self.evs.push(Ev::Leave(id));
                }
            }
            Event::ShmCompletion(e) => {
                if let Some(w) = self.by_xid(e.drawable) {
                    w.busy = None;
                    self.evs.push(Ev::Ready);
                }
            }
            Event::XkbMapNotify(_) | Event::XkbNewKeyboardNotify(_) => self.xkb_event = true,
            Event::SelectionNotify(e) => self.selection_arrived(&e),
            Event::SelectionRequest(e) => self.selection_asked(&e),
            Event::SelectionClear(e) => self.sel.lost(&self.a, e.selection),
            Event::Error(e) if std::env::var_os("TERMKYN_DEBUG").is_some() => eprintln!("termkyn: X11: {e:?}"),
            _ => {}
        }
    }

    fn focus(&mut self, xid: Window, on: bool) {
        self.down.clear();
        self.kbd.cancel();
        if let Some(w) = self.by_xid(xid).filter(|w| w.state.active != on) {
            w.state.active = on;
            let id = w.id;
            self.conf(id);
        }
    }

    fn key(&mut self, e: &KeyPressEvent, press: bool) {
        let Some(id) = self.by_xid(e.event).map(|w| w.id) else { return };
        let state = u32::from(u16::from(e.state));
        self.kbd.set_state(state & 0xff, (state >> 13) & 3);
        let code = u32::from(e.detail).saturating_sub(8);
        // A repeating key arrives pressed several times, without being released.
        let again = self.down.contains(&e.detail);
        self.down.retain(|d| *d != e.detail);
        if press {
            self.down.push(e.detail);
        }
        let kind = match (press, again) {
            (true, false) => Kind::Press,
            (true, true) => Kind::Repeat,
            _ => Kind::Release,
        };
        if let Some(s) = self.kbd.stroke(code, kind) {
            self.evs.push(Ev::Key(id, s, kind));
        }
    }

    fn read_state(&mut self, xid: Window) {
        let r = self.c.get_property(false, xid, self.a._NET_WM_STATE, AtomEnum::ATOM, 0, 64);
        let Some(r) = r.ok().and_then(|r| r.reply().ok()) else { return };
        let all: Vec<Atom> = r.value32().map(Iterator::collect).unwrap_or_default();
        let has = |a: Atom| all.contains(&a);
        let max = has(self.a._NET_WM_STATE_MAXIMIZED_VERT) && has(self.a._NET_WM_STATE_MAXIMIZED_HORZ);
        let full = has(self.a._NET_WM_STATE_FULLSCREEN);
        if let Some(w) = self.by_xid(xid)
            && (w.state.maximized, w.state.fullscreen) != (max, full)
        {
            (w.state.maximized, w.state.fullscreen) = (max, full);
            let id = w.id;
            self.conf(id);
        }
    }

    fn message(&mut self, e: &ClientMessageEvent) {
        let d = e.data.as_data32();
        if e.type_ == self.a.WM_PROTOCOLS {
            if d[0] == self.a.WM_DELETE_WINDOW {
                if let Some(id) = self.by_xid(e.window).map(|w| w.id) {
                    self.evs.push(Ev::Close(id));
                }
            } else if d[0] == self.a._NET_WM_PING {
                let mut back = *e;
                back.window = self.root;
                let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
                let _ = self.c.send_event(false, self.root, mask, back);
            } else if d[0] == self.a._NET_WM_SYNC_REQUEST
                && let Some(w) = self.by_xid(e.window)
            {
                w.sync = Some(sync::Int64 { hi: d[3] as i32, lo: d[2] });
            }
        } else {
            self.dragged(e);
        }
    }

    /// Asks the window manager for something.
    fn ask_wm(&self, xid: Window, kind: Atom, data: [u32; 5]) {
        let e = ClientMessageEvent::new(32, xid, kind, data);
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        let _ = self.c.send_event(false, self.root, mask, e);
    }

    fn drag_window(&self, id: WinId, how: u32) {
        let Some(w) = self.wins.iter().find(|w| w.id == id) else { return };
        let _ = self.c.ungrab_pointer(self.time);
        self.ask_wm(w.xid, self.a._NET_WM_MOVERESIZE, [self.at.0 as u32, self.at.1 as u32, how, 1, 1]);
    }

    fn set_state(&self, id: WinId, on: bool, a: Atom, b: Atom) {
        if let Some(w) = self.wins.iter().find(|w| w.id == id) {
            self.ask_wm(w.xid, self.a._NET_WM_STATE, [u32::from(on), a, b, 1, 0]);
        }
    }

    fn cursor(&mut self, p: Pointer) -> Cursor {
        if let Some(c) = self.loaded.get(&p) {
            return *c;
        }
        let names: &[&str] = match p {
            Pointer::Hidden => {
                let c = self.blank();
                self.loaded.insert(p, c);
                return c;
            }
            Pointer::Arrow => &["default", "left_ptr"],
            Pointer::Text => &["text", "xterm"],
            Pointer::Hand => &["pointer", "hand2"],
            Pointer::Grabbing => &["grabbing", "fleur"],
            Pointer::Cols => &["col-resize", "sb_h_double_arrow"],
            Pointer::Rows => &["row-resize", "sb_v_double_arrow"],
            Pointer::Edge(e) => match e {
                Side::N => &["n-resize", "top_side"],
                Side::S => &["s-resize", "bottom_side"],
                Side::E => &["e-resize", "right_side"],
                Side::W => &["w-resize", "left_side"],
                Side::Ne => &["ne-resize", "top_right_corner"],
                Side::Nw => &["nw-resize", "top_left_corner"],
                Side::Se => &["se-resize", "bottom_right_corner"],
                Side::Sw => &["sw-resize", "bottom_left_corner"],
            },
        };
        let h = self.cursors.as_ref();
        let found = names.iter().filter_map(|n| h?.load_cursor(&self.c, n).ok()).find(|c| *c != x11rb::NONE);
        let c = found.unwrap_or(x11rb::NONE);
        self.loaded.insert(p, c);
        c
    }

    /// An invisible pointer.
    fn blank(&mut self) -> Cursor {
        if let Some(c) = self.blank {
            return c;
        }
        let make = || -> Result<Cursor, ReplyOrIdError> {
            let (pix, cur) = (self.c.generate_id()?, self.c.generate_id()?);
            self.c.create_pixmap(1, pix, self.root, 1, 1)?;
            self.c.create_cursor(cur, pix, pix, 0, 0, 0, 0, 0, 0, 0, 0)?;
            self.c.free_pixmap(pix)?;
            Ok(cur)
        };
        let c = make().unwrap_or(x11rb::NONE);
        self.blank = Some(c);
        c
    }

    /// The monitor the pointer is on.
    fn monitor(&self) -> Option<(i16, i16, u16, u16)> {
        let p = self.c.query_pointer(self.root).ok()?.reply().ok()?;
        let m = self.c.randr_get_monitors(self.root, true).ok()?.reply().ok()?.monitors;
        let inside = |m: &&randr::MonitorInfo| {
            let (x, y) = (i32::from(p.root_x) - i32::from(m.x), i32::from(p.root_y) - i32::from(m.y));
            x >= 0 && y >= 0 && x < i32::from(m.width) && y < i32::from(m.height)
        };
        m.iter().find(inside).or(m.first()).map(|m| (m.x, m.y, m.width, m.height))
    }

    fn create(&mut self, id: WinId, spec: &Spec) -> Result<Win, ReplyOrIdError> {
        let c = &self.c;
        let a = &self.a;
        let s = self.scale;
        let margin = if self.shadows { 2.0 * termkyn_core::chrome::MARGIN } else { 0.0 };
        let px = |v: f32| ((v + margin) * s).round().clamp(1.0, 16000.0) as u16;
        let mut size = (px(spec.size.0), px(spec.size.1));
        let mut pos = None;
        if let (Kindw::DropDown { edge, w, h }, Some((mx, my, mw, mh))) = (spec.kind, self.monitor()) {
            let m = (margin * s).round();
            size = ((f32::from(mw) * w + m) as u16, (f32::from(mh) * h + m) as u16);
            let x = i32::from(mx) + (i32::from(mw) - i32::from(size.0)) / 2;
            let half = (m / 2.0) as i32;
            let y = match edge {
                Edge::Top => i32::from(my) - half,
                Edge::Bottom => i32::from(my) + i32::from(mh) - i32::from(size.1) + half,
            };
            pos = Some((x, y));
        }
        let xid = c.generate_id()?;
        let events = EventMask::EXPOSURE
            | EventMask::STRUCTURE_NOTIFY
            | EventMask::FOCUS_CHANGE
            | EventMask::KEY_PRESS
            | EventMask::KEY_RELEASE
            | EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::POINTER_MOTION
            | EventMask::ENTER_WINDOW
            | EventMask::LEAVE_WINDOW
            | EventMask::PROPERTY_CHANGE;
        let aux = CreateWindowAux::new()
            .border_pixel(0)
            .colormap(self.cmap)
            .bit_gravity(Gravity::NORTH_WEST)
            .event_mask(events);
        let (x, y) = pos.unwrap_or((0, 0));
        c.create_window(
            self.depth,
            xid,
            self.root,
            x as i16,
            y as i16,
            size.0,
            size.1,
            0,
            WindowClass::INPUT_OUTPUT,
            self.visual,
            &aux,
        )?;
        let gc = c.generate_id()?;
        c.create_gc(gc, xid, &CreateGCAux::new().graphics_exposures(0))?;
        let set32 = |p: Atom, t: AtomEnum, v: &[u32]| c.change_property32(PropMode::REPLACE, xid, p, t, v).map(drop);
        c.change_property8(PropMode::REPLACE, xid, AtomEnum::WM_CLASS, AtomEnum::STRING, b"termkyn\0Termkyn\0")?;
        let mut protocols = vec![a.WM_DELETE_WINDOW, a._NET_WM_PING];
        let counter = c.generate_id()?;
        let sync = c.extension_information(sync::X11_EXTENSION_NAME)?.is_some();
        if sync {
            c.sync_initialize(3, 1)?;
            c.sync_create_counter(counter, sync::Int64 { hi: 0, lo: 0 })?;
            set32(a._NET_WM_SYNC_REQUEST_COUNTER, AtomEnum::CARDINAL, &[counter])?;
            protocols.push(a._NET_WM_SYNC_REQUEST);
        }
        set32(a.WM_PROTOCOLS, AtomEnum::ATOM, &protocols)?;
        set32(a._NET_WM_PID, AtomEnum::CARDINAL, &[std::process::id()])?;
        let host = rustix::system::uname().nodename().to_string_lossy().into_owned();
        c.change_property8(PropMode::REPLACE, xid, AtomEnum::WM_CLIENT_MACHINE, AtomEnum::STRING, host.as_bytes())?;
        // Without the desktop's bar: the frame is our own.
        c.change_property32(PropMode::REPLACE, xid, a._MOTIF_WM_HINTS, a._MOTIF_WM_HINTS, &[2, 0, 0, 0, 0])?;
        c.change_property32(PropMode::REPLACE, xid, a.XdndAware, AtomEnum::ATOM, &[5])?;
        let min = (u32::from(px(spec.min.0)), u32::from(px(spec.min.1)));
        // Minimum size, and the position when it is our own.
        let flags = 16 | if pos.is_some() { 1 | 4 } else { 0 };
        let mut hints = [0u32; 18];
        (hints[0], hints[1], hints[2], hints[5], hints[6]) = (flags, x as u32, y as u32, min.0, min.1);
        c.change_property32(PropMode::REPLACE, xid, AtomEnum::WM_NORMAL_HINTS, AtomEnum::WM_SIZE_HINTS, &hints)?;
        if pos.is_some() {
            let st = [
                a._NET_WM_STATE_ABOVE,
                a._NET_WM_STATE_STICKY,
                a._NET_WM_STATE_SKIP_TASKBAR,
                a._NET_WM_STATE_SKIP_PAGER,
            ];
            set32(a._NET_WM_STATE, AtomEnum::ATOM, &st)?;
        } else if spec.maximized {
            let st = [a._NET_WM_STATE_MAXIMIZED_VERT, a._NET_WM_STATE_MAXIMIZED_HORZ];
            set32(a._NET_WM_STATE, AtomEnum::ATOM, &st)?;
        }
        if let Some(t) = &spec.token {
            c.change_property8(PropMode::REPLACE, xid, a._NET_STARTUP_ID, a.UTF8_STRING, t.as_bytes())?;
        }
        let mut icon = Vec::new();
        for n in [16u32, 32, 48, 64, 128] {
            let Some(pm) = termkyn_core::glyphs::render_svg(termkyn_core::glyphs::LOGO.as_bytes(), n, n) else {
                continue;
            };
            icon.extend([n, n]);
            icon.extend(pm.pixels().iter().map(|p| {
                // The blue comes first (see `gfx`).
                let p = p.demultiply();
                u32::from_be_bytes([p.alpha(), p.blue(), p.green(), p.red()])
            }));
        }
        set32(a._NET_WM_ICON, AtomEnum::CARDINAL, &icon)?;
        let state = WindowState { csd: true, flat: !self.shadows, ..WindowState::default() };
        Ok(Win {
            id,
            xid,
            gc,
            size,
            state,
            shape: None,
            mapped: false,
            pointer: Pointer::Hidden,
            next: 0.0,
            busy: None,
            shm: None,
            counter: if sync { counter } else { x11rb::NONE },
            sync: None,
        })
    }

    /// Sends the pixels of those parts.
    fn send(&mut self, i: usize, pm: &Pixmap, damage: &[Area]) -> Result<(), ReplyOrIdError> {
        let full = Area::new(0, 0, pm.width() as i32, pm.height() as i32);
        let parts: Vec<Area> = damage.iter().map(|d| d.meet(&full)).filter(|d| !d.empty()).collect();
        let size = |a: &Area| (a.x1 - a.x0) as usize * (a.y1 - a.y0) as usize * 4;
        let total: usize = parts.iter().map(size).sum();
        // Many small parts that add up to more than the window: the whole window.
        let parts = if total > size(&full) { vec![full] } else { parts };
        let mut data = Vec::with_capacity(total.min(size(&full)));
        for a in &parts {
            for y in a.y0..a.y1 {
                let o = (y * full.x1 + a.x0) as usize * 4;
                data.extend_from_slice(&pm.data()[o..o + (a.x1 - a.x0) as usize * 4]);
            }
        }
        let (c, w) = (&self.c, &mut self.wins[i]);
        if self.shm {
            if w.shm.as_ref().is_none_or(|s| s.len < data.len()) {
                if let Some(s) = w.shm.take() {
                    c.shm_detach(s.seg)?;
                }
                w.shm = share(c, size(&full).max(data.len()));
            }
            if let Some(s) = &w.shm
                && write_all(&s.fd, &data)
            {
                let mut at = 0;
                for (n, a) in parts.iter().enumerate() {
                    let (pw, ph) = ((a.x1 - a.x0) as u16, (a.y1 - a.y0) as u16);
                    let last = n + 1 == parts.len();
                    c.shm_put_image(
                        w.xid,
                        w.gc,
                        pw,
                        ph,
                        0,
                        0,
                        pw,
                        ph,
                        a.x0 as i16,
                        a.y0 as i16,
                        self.depth,
                        2,
                        last,
                        s.seg,
                        at,
                    )?;
                    at += size(a) as u32;
                }
                w.busy = Some(now());
                return Ok(());
            }
            self.shm = false;
        }
        // Over the network, in chunks.
        let max = c.maximum_request_bytes().min(1 << 20) - 64;
        let mut at = 0;
        for a in &parts {
            let row = (a.x1 - a.x0) as usize * 4;
            let rows = (max / row).max(1);
            let mut y = a.y0;
            while y < a.y1 {
                let n = rows.min((a.y1 - y) as usize);
                let part = &data[at..at + n * row];
                c.put_image(
                    ImageFormat::Z_PIXMAP,
                    w.xid,
                    w.gc,
                    (row / 4) as u16,
                    n as u16,
                    a.x0 as i16,
                    y as i16,
                    0,
                    self.depth,
                    part,
                )?;
                at += n * row;
                y += n as i32;
            }
        }
        Ok(())
    }
}

/// The pointer really left the window, not halfway through a drag.
fn left(e: &LeaveNotifyEvent) -> bool {
    let held = KeyButMask::BUTTON1 | KeyButMask::BUTTON2 | KeyButMask::BUTTON3;
    e.mode == NotifyMode::UNGRAB || e.mode == NotifyMode::NORMAL && !e.state.intersects(held)
}

fn normal_focus(e: &FocusInEvent) -> bool {
    let grab = e.mode == NotifyMode::GRAB || e.mode == NotifyMode::UNGRAB;
    let other = [NotifyDetail::INFERIOR, NotifyDetail::POINTER, NotifyDetail::POINTER_ROOT, NotifyDetail::NONE];
    !grab && !other.contains(&e.detail)
}

fn share(c: &RustConnection, len: usize) -> Option<Shared> {
    let fd = rustix::fs::memfd_create("termkyn", MemfdFlags::CLOEXEC).ok()?;
    rustix::fs::ftruncate(&fd, len as u64).ok()?;
    let seg = c.generate_id().ok()?;
    let theirs = RawFdContainer::from(fd.try_clone().ok()?);
    c.shm_attach_fd(seg, theirs, true).ok()?.check().ok()?;
    Some(Shared { seg, fd, len })
}

fn write_all(fd: &OwnedFd, mut data: &[u8]) -> bool {
    let mut at = 0;
    while !data.is_empty() {
        match rustix::io::pwrite(fd, data, at) {
            Ok(n) if n > 0 => {
                data = &data[n..];
                at += n as u64;
            }
            Err(rustix::io::Errno::INTR) => {}
            _ => return false,
        }
    }
    true
}

impl Screen for X11 {
    fn fd(&self) -> BorrowedFd<'_> {
        self.c.stream().as_fd()
    }

    fn before_wait(&mut self) -> Result<bool, String> {
        self.after_wait(true)?;
        self.c.flush().map_err(err)?;
        // Sending may have read something too.
        self.after_wait(true)?;
        Ok(!self.evs.is_empty())
    }

    fn after_wait(&mut self, _: bool) -> Result<(), String> {
        while let Some(e) = self.c.poll_for_event().map_err(|e: ConnectionError| err(e))? {
            self.event(e);
        }
        if std::mem::take(&mut self.xkb_event) {
            self.load_keymap();
        }
        Ok(())
    }

    fn deadline(&self) -> Option<f64> {
        None
    }

    fn events(&mut self, now: f64) -> Vec<Ev> {
        for w in &mut self.wins {
            if w.busy.is_some_and(|t| now - t > 1.0) {
                w.busy = None;
                self.evs.push(Ev::Ready);
            }
        }
        std::mem::take(&mut self.evs)
    }

    fn open(&mut self, id: WinId, spec: &Spec) {
        match self.create(id, spec) {
            Ok(w) => {
                self.wins.push(w);
                self.title(id, &spec.title);
                self.conf(id);
            }
            Err(e) => eprintln!("termkyn: {e}"),
        }
    }

    fn close(&mut self, id: WinId) {
        if let Some(i) = self.wins.iter().position(|w| w.id == id) {
            let w = self.wins.remove(i);
            if let Some(s) = w.shm {
                let _ = self.c.shm_detach(s.seg);
            }
            if w.counter != x11rb::NONE {
                let _ = self.c.sync_destroy_counter(w.counter);
            }
            let _ = self.c.free_gc(w.gc);
            let _ = self.c.destroy_window(w.xid);
            let _ = self.c.flush();
        }
    }

    fn shape(&mut self, id: WinId, sh: Shape) {
        let (s, shadows) = (self.scale, self.shadows);
        let Some(w) = self.wins.iter_mut().find(|w| w.id == id).filter(|w| w.shape != Some(sh)) else { return };
        w.shape = Some(sh);
        let px = |v: f32| (v * s).round().max(0.0) as u32;
        let r = sh.window;
        if shadows {
            let e = [px(r.x), px(sh.size.0 - r.right()), px(r.y), px(sh.size.1 - r.bottom())];
            let _ =
                self.c.change_property32(PropMode::REPLACE, w.xid, self.a._GTK_FRAME_EXTENTS, AtomEnum::CARDINAL, &e);
        }
        // What receives the pointer: the shadow lets clicks through.
        let i = sh.input.unwrap_or(Rect::new(0.0, 0.0, sh.size.0, sh.size.1));
        let rect = Rectangle { x: px(i.x) as i16, y: px(i.y) as i16, width: px(i.w) as u16, height: px(i.h) as u16 };
        use x11rb::protocol::shape::{ConnectionExt as _, SK, SO};
        let _ = self.c.shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, w.xid, 0, 0, &[rect]);
        let b = self.a._KDE_NET_WM_BLUR_BEHIND_REGION;
        if sh.blur && shadows {
            // Not counting the shadow: measurements are from the edge of the visible window.
            let i = |v: f32| px(v) as i32;
            let strips = crate::wl::blur::rounded_strips((0, 0, i(r.w), i(r.h), i(sh.radius)));
            let v: Vec<u32> = strips.iter().flat_map(|s| [s.0, s.1, s.2, s.3]).map(|v| v.max(0) as u32).collect();
            let _ = self.c.change_property32(PropMode::REPLACE, w.xid, b, AtomEnum::CARDINAL, &v);
        } else {
            let _ = self.c.delete_property(w.xid, b);
        }
        if !w.mapped {
            w.mapped = true;
            let _ = self.c.map_window(w.xid);
        }
    }

    fn ready(&self, id: WinId, now: f64) -> Ready {
        match self.wins.iter().find(|w| w.id == id) {
            Some(w) if w.busy.is_some() || !w.mapped => Ready::Later,
            Some(w) if w.next > now => Ready::At(w.next),
            Some(_) => Ready::Now,
            None => Ready::Later,
        }
    }

    fn present(&mut self, id: WinId, pm: &Pixmap, damage: &[Area]) -> bool {
        let Some(i) = self.wins.iter().position(|w| w.id == id) else { return false };
        if let Err(e) = self.send(i, pm, damage) {
            eprintln!("termkyn: {e}");
            return false;
        }
        let w = &mut self.wins[i];
        if let Some(v) = w.sync.take() {
            let _ = self.c.sync_set_counter(w.counter, v);
        }
        w.next = now() + 1.0 / self.hz;
        let _ = self.c.flush();
        true
    }

    fn title(&mut self, id: WinId, t: &str) {
        if let Some(w) = self.wins.iter().find(|w| w.id == id) {
            let t: String = t.chars().take(300).collect();
            let (c, a) = (&self.c, &self.a);
            let _ = c.change_property8(PropMode::REPLACE, w.xid, a._NET_WM_NAME, a.UTF8_STRING, t.as_bytes());
            let _ = c.change_property8(PropMode::REPLACE, w.xid, AtomEnum::WM_NAME, a.UTF8_STRING, t.as_bytes());
        }
    }

    fn pointer(&mut self, id: WinId, p: Pointer) {
        let c = self.cursor(p);
        if let Some(w) = self.wins.iter_mut().find(|w| w.id == id).filter(|w| w.pointer != p) {
            w.pointer = p;
            let _ = self.c.change_window_attributes(w.xid, &ChangeWindowAttributesAux::new().cursor(c));
        }
    }

    fn caret(&mut self, _: WinId, _: Rect) {}

    fn start_move(&mut self, id: WinId) {
        self.drag_window(id, 8);
    }

    fn start_resize(&mut self, id: WinId, e: ResizeEdge) {
        self.drag_window(
            id,
            match e {
                ResizeEdge::TopLeft => 0,
                ResizeEdge::Top => 1,
                ResizeEdge::TopRight => 2,
                ResizeEdge::Right => 3,
                ResizeEdge::BottomRight => 4,
                ResizeEdge::Bottom => 5,
                ResizeEdge::BottomLeft => 6,
                ResizeEdge::Left => 7,
            },
        );
    }

    fn minimize(&mut self, id: WinId) {
        if let Some(w) = self.wins.iter().find(|w| w.id == id) {
            self.ask_wm(w.xid, self.a.WM_CHANGE_STATE, [3, 0, 0, 0, 0]);
        }
    }

    fn maximize(&mut self, id: WinId, on: bool) {
        self.set_state(id, on, self.a._NET_WM_STATE_MAXIMIZED_VERT, self.a._NET_WM_STATE_MAXIMIZED_HORZ);
    }

    fn fullscreen(&mut self, id: WinId, on: bool) {
        self.set_state(id, on, self.a._NET_WM_STATE_FULLSCREEN, 0);
    }

    fn raise(&mut self, id: WinId, _: Option<String>) {
        if let Some(w) = self.wins.iter().find(|w| w.id == id) {
            self.ask_wm(w.xid, self.a._NET_ACTIVE_WINDOW, [1, self.time, 0, 0, 0]);
        }
    }

    fn token(&mut self, _: WinId) -> Option<String> {
        None
    }

    fn copy(&mut self, text: String, primary: bool) {
        self.own_selection(text, primary);
    }

    fn ask(&mut self, id: WinId, primary: bool) {
        self.ask_selection(id, primary);
    }

    fn has_blur(&self) -> bool {
        self.shadows
    }

    fn has_edges(&self) -> bool {
        true
    }
}
