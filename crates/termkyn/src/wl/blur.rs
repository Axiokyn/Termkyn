//! Blur of what is behind a surface. The compositor does it, with one of two protocols:
//! `ext-background-effect` (the standard, the only one since Plasma 6.8) or KWin's own, which
//! earlier Plasma versions used.

use smithay_client_toolkit::compositor::{CompositorState, Region};
use wayland_client::globals::GlobalList;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_manager_v1::{
    self as ext_manager, Capability, ExtBackgroundEffectManagerV1,
};
use wayland_protocols::ext::background_effect::v1::client::ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1;
use wayland_protocols_plasma::blur::client::org_kde_kwin_blur::OrgKdeKwinBlur;
use wayland_protocols_plasma::blur::client::org_kde_kwin_blur_manager::OrgKdeKwinBlurManager;

use super::State;

/// x, y, width, height and corner radius.
pub type BlurRect = (i32, i32, i32, i32, i32);

enum Manager {
    /// Tells whether the blur is on, and every time that changes.
    Ext(ExtBackgroundEffectManagerV1, bool),
    Kwin(OrgKdeKwinBlurManager),
}

/// What the compositor offers.
pub struct BlurManager(Option<Manager>);

impl BlurManager {
    pub fn bind(globals: &GlobalList, qh: &QueueHandle<State>) -> BlurManager {
        let ext = globals.bind::<ExtBackgroundEffectManagerV1, State, ()>(qh, 1..=1, ());
        BlurManager(match ext {
            Ok(m) => Some(Manager::Ext(m, false)),
            Err(_) => globals.bind::<OrgKdeKwinBlurManager, State, ()>(qh, 1..=1, ()).ok().map(Manager::Kwin),
        })
    }

    /// Is it being blurred?
    pub fn active(&self) -> bool {
        match &self.0 {
            Some(Manager::Ext(_, on)) => *on,
            Some(Manager::Kwin(_)) => true,
            None => false,
        }
    }
}

enum Effect {
    Ext(ExtBackgroundEffectSurfaceV1),
    Kwin(OrgKdeKwinBlur),
}

/// The blur of a surface. It is a separate object: if it is not released, it stays alive in the
/// compositor (one for each menu that was opened).
#[derive(Default)]
pub struct Blur {
    effect: Option<Effect>,
    rect: Option<BlurRect>,
}

impl Blur {
    /// Requests (or removes) the blur. It is applied with the surface's next frame.
    pub fn set(
        &mut self,
        mgr: &BlurManager,
        compositor: &CompositorState,
        qh: &QueueHandle<State>,
        surface: &WlSurface,
        rect: Option<BlurRect>,
    ) {
        let Some(mgr) = &mgr.0 else { return };
        if rect == self.rect {
            return;
        }
        let Some(r) = rect else {
            self.release();
            if let Manager::Kwin(m) = mgr {
                m.unset(surface);
            }
            return;
        };
        let Ok(region) = Region::new(compositor) else { return };
        for (x, y, w, h) in rounded_strips(r) {
            region.add(x, y, w, h);
        }
        let effect = self.effect.get_or_insert_with(|| match mgr {
            Manager::Ext(m, _) => Effect::Ext(m.get_background_effect(surface, qh, ())),
            Manager::Kwin(m) => Effect::Kwin(m.create(surface, qh, ())),
        });
        match effect {
            Effect::Ext(e) => e.set_blur_region(Some(region.wl_region())),
            Effect::Kwin(e) => {
                e.set_region(Some(region.wl_region()));
                e.commit();
            }
        }
        self.rect = rect;
    }

    pub fn release(&mut self) {
        self.rect = None;
        match self.effect.take() {
            Some(Effect::Ext(e)) => e.destroy(),
            Some(Effect::Kwin(e)) => e.release(),
            None => {}
        }
    }
}

impl Drop for Blur {
    fn drop(&mut self) {
        self.release();
    }
}

/// A rectangle with rounded corners, in strips.
pub fn rounded_strips((x, y, w, h, r): BlurRect) -> Vec<(i32, i32, i32, i32)> {
    let r = r.clamp(0, (w.min(h) / 2).max(0));
    let mut v = vec![(x, y + r, w, (h - 2 * r).max(0))];
    for i in 0..r {
        // Width of the strip according to the circle of the corner.
        let dy = r as f32 - i as f32 - 0.5;
        let inset = (r as f32 - (r as f32 * r as f32 - dy * dy).max(0.0).sqrt()).round() as i32;
        v.push((x + inset, y + i, w - 2 * inset, 1));
        v.push((x + inset, y + h - 1 - i, w - 2 * inset, 1));
    }
    v
}

impl Dispatch<ExtBackgroundEffectManagerV1, ()> for State {
    fn event(
        app: &mut State,
        _: &ExtBackgroundEffectManagerV1,
        event: ext_manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<State>,
    ) {
        if let ext_manager::Event::Capabilities { flags } = event
            && let Some(Manager::Ext(_, on)) = &mut app.blur.0
        {
            *on = matches!(flags, WEnum::Value(f) if f.contains(Capability::Blur));
            app.evs.push(crate::screen::Ev::Blur);
        }
    }
}

// No events that matter.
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

silent!(ExtBackgroundEffectSurfaceV1, OrgKdeKwinBlurManager, OrgKdeKwinBlur);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_inside_without_overlap() {
        for rect in [(8, 8, 300, 60, 20), (0, 0, 1707, 960, 0), (5, 5, 10, 10, 40), (0, 0, 1, 1, 12)] {
            let (x, y, w, h, _) = rect;
            let mut rows = vec![0; h as usize];
            for (sx, sy, sw, sh) in rounded_strips(rect) {
                assert!(sx >= x && sy >= y && sw >= 0 && sx + sw <= x + w && sy + sh <= y + h, "{rect:?}");
                for r in sy..sy + sh {
                    rows[(r - y) as usize] += 1;
                }
            }
            // Each row, only once.
            assert!(rows.iter().all(|n| *n == 1), "{rect:?}: {rows:?}");
        }
    }
}
