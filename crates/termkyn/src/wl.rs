//! Wayland: windows with their own frame, the drop-down, the keyboard, the mouse and the
//! clipboard.

pub mod blur;
mod clip;
mod handlers;
mod icon;
mod ime;

use crate::kbd::Kbd;
use crate::screen::{Conf, Ev, Kindw, Ready, Screen, Shape, Spec, WinId};
use crate::util::now;
use blur::{Blur, BlurManager};
use smithay_client_toolkit::activation::{ActivationState, RequestData};
use smithay_client_toolkit::compositor::{CompositorState, Region};
use smithay_client_toolkit::data_device_manager::DataDeviceManagerState;
use smithay_client_toolkit::data_device_manager::data_device::DataDevice;
use smithay_client_toolkit::output::OutputState;
use smithay_client_toolkit::primary_selection::PrimarySelectionManagerState;
use smithay_client_toolkit::primary_selection::device::PrimarySelectionDevice;
use smithay_client_toolkit::registry::RegistryState;
use smithay_client_toolkit::seat::SeatState;
use smithay_client_toolkit::seat::pointer::{CursorIcon, ThemedPointer};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerSurface};
use smithay_client_toolkit::shell::xdg::window::{Window, WindowDecorations};
use smithay_client_toolkit::shell::xdg::{XdgShell, XdgSurface};
use smithay_client_toolkit::shm::Shm;
use smithay_client_toolkit::shm::slot::{Buffer, SlotPool};
use std::os::fd::{AsFd, BorrowedFd};
use termkyn_core::app::{Edge as Side, Pointer};
use termkyn_core::chrome::ResizeEdge;
use termkyn_core::config::Edge;
use termkyn_core::face::WindowState;
use termkyn_core::geom::Rect;
use termkyn_core::sheets::{Sheet, Sheets};
use termkyn_core::view::Area;
use termkyn_vt::keys::Kind;
use tiny_skia::{Pixmap, PixmapMut};
use wayland_client::backend::{ReadEventsGuard, WaylandError};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::wl_keyboard::WlKeyboard;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_shm;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, EventQueue, QueueHandle};
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::WpFractionalScaleV1;
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;
use wayland_protocols::xdg::shell::client::xdg_toplevel::ResizeEdge as XdgEdge;

enum Role {
    Window(Window),
    Layer(LayerSurface),
}

/// An image of the window that the compositor reads. Each one in its own piece of memory, so it can be
/// given back.
struct Page {
    pool: SlotPool,
    b: Buffer,
}

impl Page {
    fn new(shm: &Shm, (w, h): (u32, u32)) -> Option<Page> {
        let bytes = w as usize * h as usize * 4;
        let made = SlotPool::new(bytes.next_multiple_of(64), shm).map_err(|e| e.to_string()).and_then(|mut pool| {
            let (w, h) = (w as i32, h as i32);
            // The one every compositor has.
            let b = pool.create_buffer(w, h, w * 4, wl_shm::Format::Argb8888).map_err(|e| e.to_string())?.0;
            Ok(Page { pool, b })
        });
        made.map_err(|e| eprintln!("termkyn: {e}")).ok()
    }

    fn size(&self) -> (i32, i32) {
        (self.b.stride() / 4, self.b.height())
    }
}

impl Sheet for Page {
    fn busy(&self) -> bool {
        self.b.slot().has_active_buffers()
    }

    fn bytes(&mut self) -> &mut [u8] {
        let (w, h) = self.size();
        let all = self.pool.raw_data_mut(&self.b.slot());
        let n = all.len().min(w as usize * h as usize * 4);
        &mut all[..n]
    }
}

struct Win {
    id: WinId,
    kind: Kindw,
    role: Role,
    viewport: Option<WpViewport>,
    fractional: Option<WpFractionalScaleV1>,
    scale120: u32,
    int_scale: i32,
    /// What the compositor said last time (without the shadow).
    size: Option<(f32, f32)>,
    bounds: Option<(f32, f32)>,
    tiled: bool,
    state: WindowState,
    configured: bool,
    shape: Option<Shape>,
    blur: Blur,
    sheets: Sheets<Page>,
    /// A callback was requested for the next frame, and when.
    waiting: Option<f64>,
    pointer: Pointer,
    /// The drop-down first asks how big the screen is.
    measured: bool,
}

impl Win {
    fn surface(&self) -> &WlSurface {
        match &self.role {
            Role::Window(w) => w.wl_surface(),
            Role::Layer(l) => l.wl_surface(),
        }
    }

    fn scale(&self) -> f32 {
        if self.fractional.is_some() { self.scale120 as f32 / 120.0 } else { self.int_scale as f32 }
    }

    fn conf(&self) -> Ev {
        let c = Conf {
            size: self.size,
            whole: false,
            bounds: self.bounds,
            scale: self.scale(),
            tiled: self.tiled,
            state: self.state,
        };
        Ev::Configure(self.id, c)
    }
}

/// A key that repeats while it is held down.
struct Held {
    code: u32,
    next: f64,
}

pub struct State {
    conn: Connection,
    qh: QueueHandle<State>,
    registry: RegistryState,
    compositor: CompositorState,
    outputs: OutputState,
    seats: SeatState,
    shm: Shm,
    xdg: XdgShell,
    layers: Option<LayerShell>,
    activation: Option<ActivationState>,
    viewporter: Option<WpViewporter>,
    fractional: Option<WpFractionalScaleManagerV1>,
    blur: BlurManager,
    icon: icon::Icon,
    data: Option<DataDeviceManagerState>,
    primary: Option<PrimarySelectionManagerState>,
    data_dev: Option<DataDevice>,
    primary_dev: Option<PrimarySelectionDevice>,
    own: clip::Own,
    ime: ime::Ime,
    seat: Option<WlSeat>,
    keyboard: Option<WlKeyboard>,
    mouse: Option<ThemedPointer>,
    touch: handlers::Touching,
    wins: Vec<Win>,
    evs: Vec<Ev>,
    kbd: Kbd,
    /// The window that has the keyboard.
    focus: Option<WinId>,
    over: Option<WinId>,
    serial: u32,
    press_serial: u32,
    /// Delay and pause between repeats, in seconds.
    repeat: (f64, f64),
    held: Option<Held>,
    tokens: Vec<String>,
    dead: Option<String>,
}

pub struct Wayland {
    queue: EventQueue<State>,
    guard: Option<ReadEventsGuard>,
    s: State,
}

impl Wayland {
    pub fn connect() -> Result<Wayland, String> {
        let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
        let (globals, mut queue) = registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
        let qh = queue.handle();
        let text = |e: &dyn std::fmt::Display| e.to_string();
        let mut s = State {
            conn: conn.clone(),
            registry: RegistryState::new(&globals),
            compositor: CompositorState::bind(&globals, &qh).map_err(|e| text(&e))?,
            outputs: OutputState::new(&globals, &qh),
            seats: SeatState::new(&globals, &qh),
            shm: Shm::bind(&globals, &qh).map_err(|e| text(&e))?,
            xdg: XdgShell::bind(&globals, &qh).map_err(|e| text(&e))?,
            layers: LayerShell::bind(&globals, &qh).ok(),
            activation: ActivationState::bind(&globals, &qh).ok(),
            viewporter: globals.bind(&qh, 1..=1, ()).ok(),
            fractional: globals.bind(&qh, 1..=1, ()).ok(),
            blur: BlurManager::bind(&globals, &qh),
            icon: icon::Icon::bind(&globals, &qh),
            data: DataDeviceManagerState::bind(&globals, &qh).ok(),
            primary: PrimarySelectionManagerState::bind(&globals, &qh).ok(),
            data_dev: None,
            primary_dev: None,
            own: clip::Own::default(),
            ime: ime::Ime::bind(&globals, &qh),
            seat: None,
            keyboard: None,
            mouse: None,
            touch: handlers::Touching::default(),
            wins: Vec::new(),
            evs: Vec::new(),
            kbd: Kbd::default(),
            focus: None,
            over: None,
            serial: 0,
            press_serial: 0,
            repeat: (0.4, 1.0 / 30.0),
            held: None,
            tokens: Vec::new(),
            dead: None,
            qh,
        };
        // Have the formats and the keyboard known before the first window.
        queue.roundtrip(&mut s).map_err(|e| text(&e))?;
        Ok(Wayland { queue, guard: None, s })
    }
}

impl State {
    fn win(&mut self, id: WinId) -> Option<&mut Win> {
        self.wins.iter_mut().find(|w| w.id == id)
    }

    fn win_of(&mut self, s: &WlSurface) -> Option<&mut Win> {
        self.wins.iter_mut().find(|w| w.surface() == s)
    }

    fn conf(&mut self, id: WinId) {
        if let Some(w) = self.wins.iter().find(|w| w.id == id && w.configured) {
            self.evs.push(w.conf());
        }
    }

    fn focused(&mut self, id: Option<WinId>) {
        let old = std::mem::replace(&mut self.focus, id);
        if old == id {
            return;
        }
        self.held = None;
        self.kbd.cancel();
        for (w, on) in [(old, false), (id, true)] {
            let Some(w) = w else { continue };
            if let Some(x) = self.win(w) {
                x.state.active = on;
            }
            self.conf(w);
        }
    }

    /// A key pressed, released or repeated.
    fn key(&mut self, code: u32, kind: Kind) {
        let Some(win) = self.focus else { return };
        let stroke = self.kbd.stroke(code, kind);
        match kind {
            Kind::Press if self.kbd.repeats(code) && self.repeat.1 > 0.0 => {
                self.held = Some(Held { code, next: now() + self.repeat.0 });
            }
            Kind::Release if self.held.as_ref().is_some_and(|h| h.code == code) => self.held = None,
            _ => {}
        }
        if let Some(s) = stroke {
            self.evs.push(Ev::Key(win, s, kind));
        }
    }

    fn cursor(&self, p: Pointer) {
        let Some(m) = &self.mouse else { return };
        let icon = match p {
            Pointer::Hidden => {
                let _ = m.hide_cursor();
                return;
            }
            Pointer::Arrow => CursorIcon::Default,
            Pointer::Text => CursorIcon::Text,
            Pointer::Hand => CursorIcon::Pointer,
            Pointer::Grabbing => CursorIcon::Grabbing,
            Pointer::Cols => CursorIcon::ColResize,
            Pointer::Rows => CursorIcon::RowResize,
            Pointer::Edge(e) => match e {
                Side::N => CursorIcon::NResize,
                Side::S => CursorIcon::SResize,
                Side::E => CursorIcon::EResize,
                Side::W => CursorIcon::WResize,
                Side::Ne => CursorIcon::NeResize,
                Side::Nw => CursorIcon::NwResize,
                Side::Se => CursorIcon::SeResize,
                Side::Sw => CursorIcon::SwResize,
            },
        };
        let _ = m.set_cursor(&self.conn, icon);
    }

    /// How big the drop-down is on the screen it landed on.
    fn place_layer(&mut self, id: WinId, screen: (f32, f32)) {
        let Some(w) = self.win(id) else { return };
        let (Kindw::DropDown { edge, w: fw, h: fh }, Role::Layer(l)) = (w.kind, &w.role) else { return };
        let m = termkyn_core::chrome::MARGIN;
        let size = ((screen.0 * fw).round(), (screen.1 * fh).round());
        l.set_anchor(if edge == Edge::Top { Anchor::TOP } else { Anchor::BOTTOM });
        l.set_size((size.0 + 2.0 * m) as u32, (size.1 + 2.0 * m) as u32);
        // Flush with the edge: on that side the shadow stays outside.
        let out = -(m as i32);
        l.set_margin(if edge == Edge::Top { out } else { 0 }, 0, if edge == Edge::Bottom { out } else { 0 }, 0);
        l.commit();
        w.size = Some(size);
        w.measured = true;
    }

    /// Shows in a window the image that `pick` prepares.
    fn put(
        &mut self,
        id: WinId,
        damage: &[Area],
        pick: impl for<'a> FnOnce(&'a mut Sheets<Page>, &Shm) -> Option<&'a Page>,
    ) -> bool {
        let Some(w) = self.wins.iter_mut().find(|w| w.id == id).filter(|w| w.configured) else { return false };
        let surface = w.surface().clone();
        let Some(page) = pick(&mut w.sheets, &self.shm) else { return false };
        let (pw, ph) = page.size();
        if let Err(e) = page.b.attach_to(&surface) {
            eprintln!("termkyn: {e}");
            w.sheets.clear();
            return false;
        }
        if let (Some(v), Some(sh)) = (&w.viewport, &w.shape) {
            surface.set_buffer_scale(1);
            v.set_destination(sh.size.0.round() as i32, sh.size.1.round() as i32);
        } else {
            surface.set_buffer_scale(w.int_scale);
        }
        for d in damage {
            let d = d.meet(&Area::new(0, 0, pw, ph));
            surface.damage_buffer(d.x0, d.y0, d.x1 - d.x0, d.y1 - d.y0);
        }
        surface.frame(&self.qh, surface.clone());
        surface.commit();
        w.waiting = Some(now());
        true
    }
}

impl Screen for Wayland {
    fn fd(&self) -> BorrowedFd<'_> {
        self.s.conn.as_fd()
    }

    fn before_wait(&mut self) -> Result<bool, String> {
        self.queue.dispatch_pending(&mut self.s).map_err(|e| e.to_string())?;
        if let Some(e) = self.s.dead.take() {
            return Err(e);
        }
        match self.s.conn.flush() {
            Ok(()) => {}
            Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(e.to_string()),
        }
        if !self.s.evs.is_empty() {
            return Ok(true);
        }
        self.guard = self.s.conn.prepare_read();
        Ok(self.guard.is_none())
    }

    fn after_wait(&mut self, readable: bool) -> Result<(), String> {
        if let Some(g) = self.guard.take()
            && readable
        {
            match g.read() {
                Ok(_) => {}
                Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        self.queue.dispatch_pending(&mut self.s).map_err(|e| e.to_string())?;
        Ok(())
    }

    fn deadline(&self) -> Option<f64> {
        self.s.held.as_ref().map(|h| h.next)
    }

    fn events(&mut self, now: f64) -> Vec<Ev> {
        // The repeating keys. If several piled up, only one: nobody wants it to run on.
        if let Some(h) = &mut self.s.held
            && now >= h.next
        {
            h.next = (h.next + self.s.repeat.1).max(now);
            let code = h.code;
            self.s.key(code, Kind::Repeat);
        }
        // A compositor that forgot to call back does not leave the window still forever.
        for w in &mut self.s.wins {
            if w.waiting.is_some_and(|t| now - t > 1.0) {
                w.waiting = None;
                self.s.evs.push(Ev::Ready);
            }
        }
        std::mem::take(&mut self.s.evs)
    }

    fn open(&mut self, id: WinId, spec: &Spec) {
        let s = &mut self.s;
        let surface = s.compositor.create_surface(&s.qh);
        let viewport = s.viewporter.as_ref().map(|v| v.get_viewport(&surface, &s.qh, ()));
        let fractional = match (&s.fractional, &viewport) {
            (Some(f), Some(_)) => Some(f.get_fractional_scale(&surface, &s.qh, surface.clone())),
            _ => None,
        };
        let mut measured = true;
        let role = match (spec.kind, &s.layers) {
            (Kindw::DropDown { .. }, Some(layers)) => {
                let l = layers.create_layer_surface(&s.qh, surface, Layer::Top, Some("termkyn"), None);
                // First it takes up everything, drawing nothing: that way it tells how big the screen is.
                l.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
                l.set_size(0, 0);
                l.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
                l.commit();
                // Without this it could end up without the keyboard, and whoever opened it (a dock)
                // does not know that it is already on view.
                if let (Some(a), Some(t)) = (&s.activation, &spec.token) {
                    a.activate::<State>(l.wl_surface(), t.clone());
                }
                measured = false;
                Role::Layer(l)
            }
            _ => {
                let w = s.xdg.create_window(surface, WindowDecorations::RequestClient, &s.qh);
                w.set_title(spec.title.clone());
                w.set_app_id(crate::install::ID);
                w.set_min_size(Some((spec.min.0 as u32, spec.min.1 as u32)));
                if let (Some(a), Some(t)) = (&s.activation, &spec.token) {
                    a.activate::<State>(w.wl_surface(), t.clone());
                }
                s.icon.set(w.xdg_toplevel(), &s.shm, &s.qh);
                if spec.maximized {
                    w.set_maximized();
                }
                w.commit();
                Role::Window(w)
            }
        };
        // With the scale of the window that is already there, so it does not start out blurry.
        let (scale120, int_scale) = s.wins.last().map_or((120, 1), |w| (w.scale120, w.int_scale));
        s.wins.push(Win {
            id,
            kind: spec.kind,
            role,
            viewport,
            fractional,
            scale120,
            int_scale,
            size: None,
            bounds: None,
            tiled: false,
            state: WindowState::default(),
            configured: false,
            shape: None,
            blur: Blur::default(),
            sheets: Sheets::default(),
            waiting: None,
            pointer: Pointer::Arrow,
            measured,
        });
    }

    fn close(&mut self, id: WinId) {
        let s = &mut self.s;
        if s.focus == Some(id) {
            s.focus = None;
            s.held = None;
        }
        if s.over == Some(id) {
            s.over = None;
        }
        if let Some(i) = s.wins.iter().position(|w| w.id == id) {
            let mut w = s.wins.remove(i);
            w.blur.release();
            if let Some(f) = w.fractional.take() {
                f.destroy();
            }
            if let Some(v) = w.viewport.take() {
                v.destroy();
            }
        }
    }

    fn shape(&mut self, id: WinId, sh: Shape) {
        let s = &mut self.s;
        let Some(w) = s.wins.iter_mut().find(|w| w.id == id).filter(|w| w.shape != Some(sh)) else { return };
        w.shape = Some(sh);
        let r = sh.window;
        if let Role::Window(x) = &w.role {
            let geo =
                (r.x.round() as u32, r.y.round() as u32, r.w.round().max(1.0) as u32, r.h.round().max(1.0) as u32);
            x.xdg_surface().set_window_geometry(geo.0 as i32, geo.1 as i32, geo.2 as i32, geo.3 as i32);
        }
        let region = sh.input.and_then(|i| {
            let reg = Region::new(&s.compositor).ok()?;
            reg.add(i.x.floor() as i32, i.y.floor() as i32, i.w.ceil() as i32, i.h.ceil() as i32);
            Some(reg)
        });
        w.surface().set_input_region(region.as_ref().map(Region::wl_region));
        let blur = sh.blur.then(|| {
            let i = |v: f32| v.round() as i32;
            (i(r.x), i(r.y), i(r.w), i(r.h), i(sh.radius))
        });
        let surface = w.surface().clone();
        w.blur.set(&s.blur, &s.compositor, &s.qh, &surface, blur);
    }

    fn ready(&self, id: WinId, _: f64) -> Ready {
        match self.s.wins.iter().find(|w| w.id == id) {
            Some(w) if w.configured && w.waiting.is_none() => Ready::Now,
            _ => Ready::Later,
        }
    }

    fn present(&mut self, id: WinId, pm: &Pixmap, damage: &[Area]) -> bool {
        let size = (pm.width(), pm.height());
        self.s.put(id, damage, |sheets, shm| sheets.give(pm, damage, || Page::new(shm, size)))
    }

    fn lends(&self) -> bool {
        true
    }

    fn lend(&mut self, id: WinId, size: (u32, u32), whole: bool) -> Option<(PixmapMut<'_>, bool)> {
        let shm = &self.s.shm;
        let w = self.s.wins.iter_mut().find(|w| w.id == id)?;
        w.sheets.lend(size, whole, || Page::new(shm, size))
    }

    fn show(&mut self, id: WinId, damage: &[Area]) -> bool {
        self.s.put(id, damage, |sheets, _| sheets.show(damage))
    }

    fn rest(&mut self, id: WinId) {
        if let Some(w) = self.s.win(id) {
            w.sheets.rest();
        }
    }

    fn title(&mut self, id: WinId, t: &str) {
        if let Some(Role::Window(w)) = self.s.win(id).map(|w| &w.role) {
            // The protocol cuts off very long messages.
            w.set_title(t.chars().take(300).collect::<String>());
        }
    }

    fn pointer(&mut self, id: WinId, p: Pointer) {
        let over = self.s.over == Some(id);
        if let Some(w) = self.s.win(id).filter(|w| w.pointer != p) {
            w.pointer = p;
            if over {
                self.s.cursor(p);
            }
        }
    }

    fn caret(&mut self, id: WinId, r: Rect) {
        if self.s.focus == Some(id) {
            self.s.ime.caret(r);
        }
    }

    fn start_move(&mut self, id: WinId) {
        let serial = self.s.press_serial;
        if let (Some(seat), Some(Role::Window(w))) = (self.s.seat.clone(), self.s.win(id).map(|w| &w.role)) {
            w.move_(&seat, serial);
        }
    }

    fn start_resize(&mut self, id: WinId, e: ResizeEdge) {
        let edge = match e {
            ResizeEdge::Top => XdgEdge::Top,
            ResizeEdge::Bottom => XdgEdge::Bottom,
            ResizeEdge::Left => XdgEdge::Left,
            ResizeEdge::Right => XdgEdge::Right,
            ResizeEdge::TopLeft => XdgEdge::TopLeft,
            ResizeEdge::TopRight => XdgEdge::TopRight,
            ResizeEdge::BottomLeft => XdgEdge::BottomLeft,
            ResizeEdge::BottomRight => XdgEdge::BottomRight,
        };
        let serial = self.s.press_serial;
        if let (Some(seat), Some(Role::Window(w))) = (self.s.seat.clone(), self.s.win(id).map(|w| &w.role)) {
            w.resize(&seat, serial, edge);
        }
    }

    fn minimize(&mut self, id: WinId) {
        if let Some(Role::Window(w)) = self.s.win(id).map(|w| &w.role) {
            w.set_minimized();
        }
    }

    fn maximize(&mut self, id: WinId, on: bool) {
        if let Some(Role::Window(w)) = self.s.win(id).map(|w| &w.role) {
            if on { w.set_maximized() } else { w.unset_maximized() }
        }
    }

    fn fullscreen(&mut self, id: WinId, on: bool) {
        if let Some(Role::Window(w)) = self.s.win(id).map(|w| &w.role) {
            if on { w.set_fullscreen(None) } else { w.unset_fullscreen() }
        }
    }

    fn raise(&mut self, id: WinId, token: Option<String>) {
        let s = &self.s;
        let Some(w) = s.wins.iter().find(|w| w.id == id) else { return };
        if let (Some(a), Some(t)) = (&s.activation, token) {
            a.activate::<State>(w.surface(), t);
        }
    }

    fn token(&mut self, id: WinId) -> Option<String> {
        let a = self.s.activation.as_ref()?;
        let surface = self.s.wins.iter().find(|w| w.id == id)?.surface().clone();
        let seat = self.s.seat.clone().map(|s| (s, self.s.serial));
        a.request_token(
            &self.s.qh,
            RequestData { app_id: Some(crate::install::ID.into()), seat_and_serial: seat, surface: Some(surface) },
        );
        self.s.tokens.clear();
        self.queue.roundtrip(&mut self.s).ok()?;
        self.s.tokens.pop()
    }

    fn copy(&mut self, text: String, primary: bool) {
        self.s.copy(text, primary);
    }

    fn ask(&mut self, id: WinId, primary: bool) {
        self.s.ask(id, primary);
    }

    fn has_blur(&self) -> bool {
        self.s.blur.active()
    }

    fn has_edges(&self) -> bool {
        self.s.layers.is_some()
    }
}
