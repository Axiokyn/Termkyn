//! Copy and paste on Wayland: the clipboard and the selection (the middle button).

use super::State;
use crate::screen::{Ev, WinId};
use smithay_client_toolkit::data_device_manager::WritePipe;
use smithay_client_toolkit::data_device_manager::data_device::DataDeviceHandler;
use smithay_client_toolkit::data_device_manager::data_offer::{DataOfferHandler, DragOffer};
use smithay_client_toolkit::data_device_manager::data_source::{CopyPasteSource, DataSourceHandler};
use smithay_client_toolkit::primary_selection::device::PrimarySelectionDeviceHandler;
use smithay_client_toolkit::primary_selection::selection::{PrimarySelectionSource, PrimarySelectionSourceHandler};
use smithay_client_toolkit::{delegate_data_device, delegate_primary_selection};
use std::io::Write;
use std::os::fd::OwnedFd;
use std::sync::Arc;
use wayland_client::protocol::wl_data_device::WlDataDevice;
use wayland_client::protocol::wl_data_device_manager::DndAction;
use wayland_client::protocol::wl_data_source::WlDataSource;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, QueueHandle};
use wayland_protocols::wp::primary_selection::zv1::client::zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1;
use wayland_protocols::wp::primary_selection::zv1::client::zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1;

/// What Termkyn copied, as long as nobody copies something else.
#[derive(Default)]
pub struct Own {
    text: Option<(CopyPasteSource, Arc<str>)>,
    primary: Option<(PrimarySelectionSource, Arc<str>)>,
    /// Where something is about to be dropped.
    drop: Option<WinId>,
}

const MIMES: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT", "STRING"];
const FILES: &str = "text/uri-list";

/// The best text format on offer.
fn text_mime(all: &[String]) -> Option<String> {
    MIMES.iter().find(|m| all.iter().any(|a| a.eq_ignore_ascii_case(m))).map(|m| m.to_string())
}

impl State {
    pub fn copy(&mut self, text: String, primary: bool) {
        let text: Arc<str> = text.into();
        if primary {
            if let (Some(m), Some(d)) = (&self.primary, &self.primary_dev) {
                let src = m.create_selection_source(&self.qh, MIMES);
                src.set_selection(d, self.serial);
                self.own.primary = Some((src, text));
            }
        } else if let (Some(m), Some(d)) = (&self.data, &self.data_dev) {
            let src = m.create_copy_paste_source(&self.qh, MIMES);
            src.set_selection(d, self.serial);
            self.own.text = Some((src, text));
        }
    }

    pub fn ask(&mut self, win: WinId, primary: bool) {
        // Our own, directly: asking the compositor for it would be talking to ourselves.
        let own = if primary { self.own.primary.as_ref().map(|o| &o.1) } else { self.own.text.as_ref().map(|o| &o.1) };
        if let Some(t) = own {
            self.evs.push(Ev::Paste(win, t.to_string()));
            return;
        }
        let pipe = if primary {
            let offer = self.primary_dev.as_ref().and_then(|d| d.data().selection_offer());
            offer.and_then(|o| o.with_mime_types(text_mime).and_then(|m| o.receive(m).ok()))
        } else {
            let offer = self.data_dev.as_ref().and_then(|d| d.data().selection_offer());
            offer.and_then(|o| o.with_mime_types(text_mime).and_then(|m| o.receive(m).ok()))
        };
        if let Some(p) = pipe {
            self.evs.push(Ev::Pipe { win, fd: OwnedFd::from(p), files: false });
        }
    }
}

/// In another thread: whoever pastes may read slowly.
fn send(pipe: WritePipe, text: Arc<str>) {
    let _ = std::thread::Builder::new().name("termkyn-paste".into()).stack_size(64 << 10).spawn(move || {
        let _ = std::fs::File::from(OwnedFd::from(pipe)).write_all(text.as_bytes());
    });
}

impl DataSourceHandler for State {
    fn accept_mime(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: Option<String>) {}

    fn send_request(&mut self, _: &Connection, _: &QueueHandle<Self>, s: &WlDataSource, _: String, fd: WritePipe) {
        if let Some((_, t)) = self.own.text.as_ref().filter(|(o, _)| o.inner() == s) {
            send(fd, t.clone());
        }
    }

    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, s: &WlDataSource) {
        if self.own.text.as_ref().is_some_and(|(o, _)| o.inner() == s) {
            self.own.text = None;
        }
    }

    fn dnd_dropped(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}
    fn dnd_finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}
    fn action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: DndAction) {}
}

impl DataOfferHandler for State {
    fn source_actions(&mut self, _: &Connection, _: &QueueHandle<Self>, offer: &mut DragOffer, _: DndAction) {
        offer.set_actions(DndAction::Copy, DndAction::Copy);
    }

    fn selected_action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &mut DragOffer, _: DndAction) {}
}

/// Files, if there are any; if not, text.
fn drop_mime(all: &[String]) -> Option<String> {
    all.iter().find(|m| *m == FILES).cloned().or_else(|| text_mime(all))
}

impl State {
    fn drag(&self) -> Option<DragOffer> {
        self.data_dev.as_ref()?.data().drag_offer()
    }
}

impl DataDeviceHandler for State {
    fn enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, _: f64, _: f64, surface: &WlSurface) {
        self.own.drop = self.win_of(surface).map(|w| w.id);
        if let Some(o) = self.drag() {
            o.accept_mime_type(o.serial, o.with_mime_types(drop_mime));
            o.set_actions(DndAction::Copy, DndAction::Copy);
        }
    }

    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        self.own.drop = None;
    }

    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, x: f64, y: f64) {
        if let Some(win) = self.own.drop {
            self.evs.push(Ev::Motion(win, x as f32, y as f32));
        }
    }

    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}

    fn drop_performed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        let (Some(win), Some(o)) = (self.own.drop.take(), self.drag()) else { return };
        if let Some(m) = o.with_mime_types(drop_mime) {
            let files = m == FILES;
            if let Ok(p) = o.receive(m) {
                self.evs.push(Ev::Pipe { win, fd: OwnedFd::from(p), files });
            }
        }
        o.finish();
        o.destroy();
    }
}

impl PrimarySelectionDeviceHandler for State {
    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &ZwpPrimarySelectionDeviceV1) {}
}

impl PrimarySelectionSourceHandler for State {
    fn send_request(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        s: &ZwpPrimarySelectionSourceV1,
        _: String,
        fd: WritePipe,
    ) {
        if let Some((_, t)) = self.own.primary.as_ref().filter(|(o, _)| o.inner() == s) {
            send(fd, t.clone());
        }
    }

    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, s: &ZwpPrimarySelectionSourceV1) {
        if self.own.primary.as_ref().is_some_and(|(o, _)| o.inner() == s) {
            self.own.primary = None;
        }
    }
}

delegate_data_device!(State);
delegate_primary_selection!(State);
