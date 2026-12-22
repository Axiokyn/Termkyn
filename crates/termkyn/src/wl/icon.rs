//! The window icon. Without installing there is no `.desktop` for the desktop to take it from,
//! and the taskbar showed some generic one: the drawing is sent with `xdg-toplevel-icon`.

use super::State;
use smithay_client_toolkit::shm::Shm;
use smithay_client_toolkit::shm::slot::{Buffer, SlotPool};
use termkyn_core::{gfx, glyphs};
use wayland_client::globals::GlobalList;
use wayland_client::protocol::wl_shm::Format;
use wayland_client::{QueueHandle, delegate_noop};
use wayland_protocols::xdg::shell::client::xdg_toplevel::XdgToplevel;
use wayland_protocols::xdg::toplevel_icon::v1::client::xdg_toplevel_icon_manager_v1::XdgToplevelIconManagerV1;
use wayland_protocols::xdg::toplevel_icon::v1::client::xdg_toplevel_icon_v1::XdgToplevelIconV1;

/// From a list to a large preview.
const SIZES: [u32; 6] = [16, 24, 32, 48, 64, 128];

pub struct Icon {
    manager: Option<XdgToplevelIconManagerV1>,
    /// The same one for every window. The drawings have to last as long as the icon does.
    made: Option<(XdgToplevelIconV1, Vec<Buffer>, SlotPool)>,
}

impl Icon {
    pub fn bind(globals: &GlobalList, qh: &QueueHandle<State>) -> Icon {
        Icon { manager: globals.bind(qh, 1..=1, ()).ok(), made: None }
    }

    pub fn set(&mut self, top: &XdgToplevel, shm: &Shm, qh: &QueueHandle<State>) {
        let Some(m) = &self.manager else { return };
        if self.made.is_none() {
            let bytes: u32 = SIZES.iter().map(|n| n * n * 4).sum();
            let Ok(mut pool) = SlotPool::new(bytes as usize, shm) else { return };
            let bufs: Vec<Buffer> = SIZES.iter().filter_map(|n| draw(&mut pool, *n)).collect();
            let icon = m.create_icon(qh, ());
            bufs.iter().for_each(|b| icon.add_buffer(b.wl_buffer(), 1));
            self.made = Some((icon, bufs, pool));
        }
        m.set_icon(top, self.made.as_ref().map(|i| &i.0));
    }
}

fn draw(pool: &mut SlotPool, n: u32) -> Option<Buffer> {
    let pm = glyphs::render_svg(glyphs::LOGO.as_bytes(), n, n)?;
    let side = n as i32;
    let (b, to) = pool.create_buffer(side, side, side * 4, Format::Argb8888).ok()?;
    to.copy_from_slice(pm.data());
    gfx::rgba_to_bgra(to);
    Some(b)
}

delegate_noop!(State: ignore XdgToplevelIconManagerV1);
delegate_noop!(State: ignore XdgToplevelIconV1);
