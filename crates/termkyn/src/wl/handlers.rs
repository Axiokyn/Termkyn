//! Responses to Wayland events.

use super::{Role, State};
use crate::screen::Ev;
use crate::util::now;
use rustix::fd::AsFd;
use smithay_client_toolkit::activation::{ActivationHandler, RequestData};
use smithay_client_toolkit::compositor::CompositorHandler;
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler, ThemeSpec};
use smithay_client_toolkit::seat::touch::TouchHandler;
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::wlr_layer::{LayerShellHandler, LayerSurface, LayerSurfaceConfigure};
use smithay_client_toolkit::shell::xdg::window::{DecorationMode, Window, WindowConfigure, WindowHandler};
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{
    delegate_activation, delegate_compositor, delegate_layer, delegate_output, delegate_pointer, delegate_registry,
    delegate_seat, delegate_shm, delegate_touch, delegate_xdg_shell, delegate_xdg_window, registry_handlers,
};
use std::num::NonZeroU32;
use termkyn_vt::keys::{Button, Kind};
use wayland_client::protocol::wl_keyboard::{self, KeyState, KeymapFormat, WlKeyboard};
use wayland_client::protocol::wl_output::{Transform, WlOutput};
use wayland_client::protocol::wl_pointer::{AxisSource, WlPointer};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::protocol::wl_touch::WlTouch;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::{self, WpFractionalScaleV1};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;

impl CompositorHandler for State {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &WlSurface, f: i32) {
        if let Some(w) = self.win_of(surface).filter(|w| w.int_scale != f && f > 0) {
            w.int_scale = f;
            if w.fractional.is_none() {
                let id = w.id;
                self.conf(id);
            }
        }
    }

    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: Transform) {}

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &WlSurface, _: u32) {
        if let Some(w) = self.win_of(surface) {
            w.waiting = None;
            self.evs.push(Ev::Ready);
        }
    }

    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlSurface, _: &WlOutput) {}
}

impl OutputHandler for State {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
}

impl WindowHandler for State {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, window: &Window) {
        let id = self.wins.iter().find(|w| matches!(&w.role, Role::Window(x) if x == window)).map(|w| w.id);
        self.evs.extend(id.map(Ev::Close));
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, window: &Window, c: WindowConfigure, _: u32) {
        let Some(w) = self.wins.iter_mut().find(|w| matches!(&w.role, Role::Window(x) if x == window)) else { return };
        let side = |v: Option<NonZeroU32>| v.map(|v| v.get() as f32);
        w.size = side(c.new_size.0).zip(side(c.new_size.1));
        w.bounds = c.suggested_bounds.map(|(a, b)| (a as f32, b as f32)).filter(|b| b.0 > 0.0 && b.1 > 0.0);
        // `is_tiled` wants the four edges at once.
        w.tiled = c.is_tiled_left() || c.is_tiled_right() || c.is_tiled_top() || c.is_tiled_bottom();
        w.state.maximized = c.is_maximized();
        w.state.fullscreen = c.is_fullscreen();
        w.state.csd = c.decoration_mode == DecorationMode::Client;
        w.configured = true;
        // A new size is shown right away, without waiting for the requested frame.
        w.waiting = None;
        let id = w.id;
        self.conf(id);
    }
}

impl LayerShellHandler for State {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        let id = self.wins.iter().find(|w| matches!(&w.role, Role::Layer(x) if x == layer)).map(|w| w.id);
        self.evs.extend(id.map(Ev::Close));
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        c: LayerSurfaceConfigure,
        _: u32,
    ) {
        let Some(w) = self.wins.iter_mut().find(|w| matches!(&w.role, Role::Layer(x) if x == layer)) else { return };
        let (id, size) = (w.id, (c.new_size.0 as f32, c.new_size.1 as f32));
        if !w.measured {
            self.place_layer(id, size);
            return;
        }
        let m = 2.0 * termkyn_core::chrome::MARGIN;
        if size.0 > m && size.1 > m {
            w.size = Some((size.0 - m, size.1 - m));
        }
        w.configured = true;
        w.waiting = None;
        self.conf(id);
    }
}

impl ActivationHandler for State {
    type RequestData = RequestData;

    fn new_token(&mut self, token: String, _: &RequestData) {
        self.tokens.push(token);
    }
}

impl ShmHandler for State {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl SeatHandler for State {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat) {}

    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: WlSeat, c: Capability) {
        if self.seat.as_ref().is_some_and(|s| *s != seat) {
            return;
        }
        if self.seat.is_none() {
            self.data_dev = self.data.as_ref().map(|d| d.get_data_device(qh, &seat));
            self.primary_dev = self.primary.as_ref().map(|d| d.get_selection_device(qh, &seat));
            self.ime.seat(&seat, qh);
            self.seat = Some(seat.clone());
        }
        match c {
            Capability::Keyboard if self.keyboard.is_none() => self.keyboard = Some(seat.get_keyboard(qh, ())),
            Capability::Pointer if self.mouse.is_none() => {
                let surface = self.compositor.create_surface(qh);
                let p = self.seats.get_pointer_with_theme(qh, &seat, self.shm.wl_shm(), surface, ThemeSpec::System);
                self.mouse = p.map_err(|e| eprintln!("termkyn: {e}")).ok();
            }
            Capability::Touch if self.touch.device.is_none() => {
                self.touch.device = self.seats.get_touch(qh, &seat).ok();
            }
            _ => {}
        }
    }

    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat, c: Capability) {
        match c {
            Capability::Keyboard => {
                if let Some(k) = self.keyboard.take()
                    && k.version() >= 3
                {
                    k.release();
                }
                self.focused(None);
            }
            Capability::Pointer => self.mouse = None,
            Capability::Touch => self.touch.device = None,
            _ => {}
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, seat: WlSeat) {
        if self.seat.as_ref() == Some(&seat) {
            self.seat = None;
            (self.data_dev, self.primary_dev) = (None, None);
            self.ime.gone();
        }
    }
}

impl Dispatch<WlKeyboard, ()> for State {
    fn event(s: &mut State, _: &WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<State>) {
        use wl_keyboard::Event;
        match event {
            Event::Keymap { format: WEnum::Value(KeymapFormat::XkbV1), fd, size } => {
                // It is shared memory: it is read from the start, without moving anything.
                let mut text = vec![0u8; size as usize];
                let mut at = 0;
                while at < text.len() {
                    match rustix::io::pread(fd.as_fd(), &mut text[at..], at as u64) {
                        Ok(n) if n > 0 => at += n,
                        _ => break,
                    }
                }
                if !s.kbd.keymap_text(&text[..at]) {
                    eprintln!("termkyn: the keyboard map makes no sense");
                }
            }
            Event::Enter { serial, surface, .. } => {
                s.serial = serial;
                let id = s.win_of(&surface).map(|w| w.id);
                s.focused(id);
            }
            Event::Leave { surface, .. } => {
                let id = s.win_of(&surface).map(|w| w.id);
                if id == s.focus {
                    s.focused(None);
                }
            }
            Event::Key { serial, key, state, .. } => {
                s.serial = serial;
                if let Some(kind) = key_kind(state) {
                    s.key(key, kind);
                }
            }
            Event::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => {
                s.kbd.set_mods(mods_depressed, mods_latched, mods_locked, group);
            }
            Event::RepeatInfo { rate, delay } => {
                s.repeat = (f64::from(delay.max(50)) / 1000.0, if rate > 0 { 1.0 / f64::from(rate) } else { 0.0 });
                if rate <= 0 {
                    s.held = None;
                }
            }
            _ => {}
        }
    }
}

fn key_kind(state: WEnum<KeyState>) -> Option<Kind> {
    match state {
        WEnum::Value(KeyState::Pressed) => Some(Kind::Press),
        WEnum::Value(KeyState::Released) => Some(Kind::Release),
        // Since version 10 the compositor may do the repeating itself; it announces it with rate 0.
        WEnum::Value(KeyState::Repeated) => Some(Kind::Repeat),
        _ => None,
    }
}

const LEFT: u32 = 0x110;
const RIGHT: u32 = 0x111;
const MIDDLE: u32 = 0x112;

fn button(b: u32) -> Option<Button> {
    Some(match b {
        LEFT => Button::Left,
        RIGHT => Button::Right,
        MIDDLE => Button::Middle,
        _ => return None,
    })
}

impl PointerHandler for State {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlPointer, events: &[PointerEvent]) {
        for e in events {
            let Some(w) = self.win_of(&e.surface) else { continue };
            let (id, look) = (w.id, w.pointer);
            let (x, y) = (e.position.0 as f32, e.position.1 as f32);
            match e.kind {
                PointerEventKind::Enter { .. } => {
                    self.over = Some(id);
                    self.cursor(look);
                    self.evs.push(Ev::Motion(id, x, y));
                }
                PointerEventKind::Leave { .. } => {
                    if self.over == Some(id) {
                        self.over = None;
                    }
                    self.evs.push(Ev::Leave(id));
                }
                PointerEventKind::Motion { .. } => {
                    // Several movements together are one.
                    if let Some(Ev::Motion(w, a, b)) = self.evs.last_mut()
                        && *w == id
                    {
                        (*a, *b) = (x, y);
                    } else {
                        self.evs.push(Ev::Motion(id, x, y));
                    }
                }
                PointerEventKind::Press { button: b, serial, .. } => {
                    (self.serial, self.press_serial) = (serial, serial);
                    self.evs.extend(button(b).map(|b| Ev::Press(id, b, x, y)));
                }
                PointerEventKind::Release { button: b, serial, .. } => {
                    self.serial = serial;
                    self.evs.extend(button(b).map(|b| Ev::Release(id, b, x, y)));
                }
                PointerEventKind::Axis { horizontal: h, vertical: v, source, .. } => {
                    let exact = matches!(source, Some(AxisSource::Finger | AxisSource::Continuous));
                    let steps = |a: &smithay_client_toolkit::seat::pointer::AxisScroll| {
                        if exact {
                            -a.absolute as f32
                        } else if a.value120 != 0 {
                            -a.value120 as f32 / 120.0
                        } else if a.discrete != 0 {
                            -a.discrete as f32
                        } else {
                            -a.absolute as f32 / 15.0
                        }
                    };
                    let (dx, dy) = (steps(&h), steps(&v));
                    if dx != 0.0 || dy != 0.0 {
                        self.evs.push(Ev::Wheel { win: id, dx, dy, exact });
                    }
                }
            }
        }
    }
}

/// Fingers: a tap is a click, dragging scrolls the text and a long press is the right click.
#[derive(Default)]
pub struct Touching {
    pub device: Option<WlTouch>,
    finger: Option<Finger>,
}

struct Finger {
    id: i32,
    win: u64,
    start: (f32, f32),
    at: (f32, f32),
    t0: f64,
    moved: bool,
}

impl TouchHandler for State {
    fn down(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlTouch,
        serial: u32,
        _: u32,
        surface: WlSurface,
        id: i32,
        p: (f64, f64),
    ) {
        (self.serial, self.press_serial) = (serial, serial);
        let Some(win) = self.win_of(&surface).map(|w| w.id) else { return };
        if self.touch.finger.is_none() {
            let at = (p.0 as f32, p.1 as f32);
            self.touch.finger = Some(Finger { id, win, start: at, at, t0: now(), moved: false });
        }
    }

    fn up(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlTouch, _: u32, _: u32, id: i32) {
        let Some(f) = self.touch.finger.take_if(|f| f.id == id) else { return };
        if !f.moved {
            let b = if now() - f.t0 > 0.5 { Button::Right } else { Button::Left };
            let (x, y) = f.at;
            self.evs.extend([Ev::Motion(f.win, x, y), Ev::Press(f.win, b, x, y), Ev::Release(f.win, b, x, y)]);
            self.evs.push(Ev::Leave(f.win));
        }
    }

    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlTouch, _: u32, id: i32, p: (f64, f64)) {
        let Some(f) = self.touch.finger.as_mut().filter(|f| f.id == id) else { return };
        let p = (p.0 as f32, p.1 as f32);
        let was = f.at;
        if !f.moved && (p.0 - f.start.0).hypot(p.1 - f.start.1) < 8.0 {
            return;
        }
        if !f.moved {
            f.moved = true;
            self.evs.push(Ev::Motion(f.win, f.start.0, f.start.1));
        }
        f.at = p;
        self.evs.push(Ev::Wheel { win: f.win, dx: p.0 - was.0, dy: p.1 - was.1, exact: true });
    }

    fn shape(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlTouch, _: i32, _: f64, _: f64) {}
    fn orientation(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlTouch, _: i32, _: f64) {}

    fn cancel(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlTouch) {
        self.touch.finger = None;
    }
}

impl Dispatch<WpFractionalScaleV1, WlSurface> for State {
    fn event(
        s: &mut State,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        surface: &WlSurface,
        _: &Connection,
        _: &QueueHandle<State>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event
            && let Some(w) = s.win_of(surface).filter(|w| w.scale120 != scale && scale > 0)
        {
            w.scale120 = scale;
            let id = w.id;
            s.conf(id);
        }
    }
}

macro_rules! silent {
    ($($t:ty),*) => {$(
        impl Dispatch<$t, ()> for State {
            fn event(
                _: &mut State,
                _: &$t,
                _: <$t as Proxy>::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<State>,
            ) {
            }
        }
    )*};
}

silent!(WpFractionalScaleManagerV1, WpViewporter, WpViewport);

impl ProvidesRegistryState for State {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }

    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(State);
delegate_output!(State);
delegate_shm!(State);
delegate_seat!(State);
delegate_pointer!(State);
delegate_touch!(State);
delegate_xdg_shell!(State);
delegate_xdg_window!(State);
delegate_layer!(State);
delegate_activation!(State);
delegate_registry!(State);

#[cfg(test)]
mod tests {
    use super::*;

    /// A held key keeps going also when it is the compositor (KWin 6.8, for one) that repeats it.
    #[test]
    fn every_key_state_counts() {
        let kinds = [0, 1, 2].map(|n| key_kind(KeyState::try_from(n).map_or(WEnum::Unknown(n), WEnum::Value)));
        assert_eq!(kinds, [Some(Kind::Release), Some(Kind::Press), Some(Kind::Repeat)]);
        assert_eq!(key_kind(WEnum::Unknown(9)), None);
    }
}
