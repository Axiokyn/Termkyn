//! Input methods (to type Chinese, Japanese, emojis…): `text-input-v3`.

use super::State;
use crate::screen::Ev;
use termkyn_core::geom::Rect;
use wayland_client::globals::GlobalList;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::{self, ZwpTextInputManagerV3};
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::{
    self, ChangeCause, ContentHint, ContentPurpose, ZwpTextInputV3,
};

#[derive(Default)]
pub struct Ime {
    mgr: Option<ZwpTextInputManagerV3>,
    input: Option<ZwpTextInputV3>,
    on: bool,
    caret: Option<(i32, i32, i32, i32)>,
    /// What arrived and has not been applied yet.
    preedit: String,
    commit: String,
    shown: bool,
}

impl Ime {
    pub fn bind(globals: &GlobalList, qh: &QueueHandle<State>) -> Ime {
        Ime { mgr: globals.bind(qh, 1..=1, ()).ok(), ..Ime::default() }
    }

    pub fn seat(&mut self, seat: &WlSeat, qh: &QueueHandle<State>) {
        if self.input.is_none() {
            self.input = self.mgr.as_ref().map(|m| m.get_text_input(seat, qh, ()));
        }
    }

    pub fn gone(&mut self) {
        if let Some(i) = self.input.take() {
            i.destroy();
        }
        self.on = false;
    }

    /// Where the cursor is, so that the little window comes up beside it.
    pub fn caret(&mut self, r: Rect) {
        let new = (r.x.round() as i32, r.y.round() as i32, r.w.ceil().max(1.0) as i32, r.h.ceil().max(1.0) as i32);
        if self.on
            && self.caret.replace(new) != Some(new)
            && let Some(i) = &self.input
        {
            i.set_cursor_rectangle(new.0, new.1, new.2, new.3);
            i.commit();
        }
    }
}

impl Dispatch<ZwpTextInputManagerV3, ()> for State {
    fn event(
        _: &mut State,
        _: &ZwpTextInputManagerV3,
        _: zwp_text_input_manager_v3::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<State>,
    ) {
    }
}

impl Dispatch<ZwpTextInputV3, ()> for State {
    fn event(
        s: &mut State,
        input: &ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<State>,
    ) {
        use zwp_text_input_v3::Event;
        match event {
            Event::Enter { .. } => {
                input.enable();
                input.set_content_type(ContentHint::None, ContentPurpose::Terminal);
                input.set_text_change_cause(ChangeCause::Other);
                if let Some((x, y, w, h)) = s.ime.caret {
                    input.set_cursor_rectangle(x, y, w, h);
                }
                input.commit();
                s.ime.on = true;
            }
            Event::Leave { .. } => {
                input.disable();
                input.commit();
                s.ime.on = false;
            }
            Event::PreeditString { text, .. } => s.ime.preedit = text.unwrap_or_default(),
            Event::CommitString { text } => s.ime.commit = text.unwrap_or_default(),
            Event::Done { .. } => {
                let (pre, com) = (std::mem::take(&mut s.ime.preedit), std::mem::take(&mut s.ime.commit));
                let Some(win) = s.focus else { return };
                if !com.is_empty() {
                    s.evs.push(Ev::Commit(win, com));
                }
                if !pre.is_empty() || std::mem::replace(&mut s.ime.shown, !pre.is_empty()) {
                    s.ime.shown = !pre.is_empty();
                    s.evs.push(Ev::Compose(win, pre));
                }
            }
            _ => {}
        }
    }
}
