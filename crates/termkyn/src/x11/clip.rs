//! Copying, pasting and dropping files on X11.

use super::{Atoms, X11};
use crate::screen::{Ev, WinId};
use std::sync::Arc;
use x11rb::connection::{Connection, RequestConnection};
use x11rb::errors::ReplyOrIdError;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// From here on, what is copied is sent in chunks.
const CHUNK: usize = 200 << 10;
const MAX: usize = 64 << 20;

pub struct Selections {
    /// A window that is not visible: it owns what was copied and receives what is pasted.
    owner: Window,
    clipboard: Option<Arc<str>>,
    primary: Option<Arc<str>>,
    /// What was requested, and what is arriving.
    wanted: Option<(WinId, bool)>,
    incoming: Option<Vec<u8>>,
    sending: Vec<Sending>,
    drag: Option<Drag>,
}

/// Something long being sent to another program.
struct Sending {
    to: Window,
    prop: Atom,
    kind: Atom,
    text: Arc<str>,
    at: usize,
}

/// Something being dragged over a window.
struct Drag {
    from: Window,
    win: Window,
    kind: Atom,
}

impl Selections {
    pub fn new(c: &RustConnection, root: Window) -> Result<Selections, ReplyOrIdError> {
        let owner = c.generate_id()?;
        let aux = CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        c.create_window(0, owner, root, -10, -10, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &aux)?;
        Ok(Selections {
            owner,
            clipboard: None,
            primary: None,
            wanted: None,
            incoming: None,
            sending: Vec::new(),
            drag: None,
        })
    }

    pub fn lost(&mut self, a: &Atoms, s: Atom) {
        if s == a.CLIPBOARD { self.clipboard = None } else { self.primary = None }
    }
}

impl X11 {
    pub fn own_selection(&mut self, text: String, primary: bool) {
        let s = if primary { Atom::from(AtomEnum::PRIMARY) } else { self.a.CLIPBOARD };
        let text: Arc<str> = text.into();
        if primary {
            self.sel.primary = Some(text)
        } else {
            self.sel.clipboard = Some(text)
        }
        let _ = self.c.set_selection_owner(self.sel.owner, s, self.time);
    }

    pub fn ask_selection(&mut self, id: WinId, primary: bool) {
        let own = if primary { &self.sel.primary } else { &self.sel.clipboard };
        if let Some(t) = own {
            self.evs.push(Ev::Paste(id, t.to_string()));
            return;
        }
        let s = if primary { Atom::from(AtomEnum::PRIMARY) } else { self.a.CLIPBOARD };
        (self.sel.wanted, self.sel.incoming) = (Some((id, false)), None);
        let _ = self.c.convert_selection(self.sel.owner, s, self.a.UTF8_STRING, self.a.TERMKYN_PASTE, self.time);
    }

    fn take_property(&self, prop: Atom) -> Option<(Atom, Vec<u8>)> {
        let r =
            self.c.get_property(true, self.sel.owner, prop, AtomEnum::ANY, 0, (MAX / 4) as u32).ok()?.reply().ok()?;
        Some((r.type_, r.value))
    }

    /// What was requested arrived (or the notice that it comes in chunks).
    pub fn selection_arrived(&mut self, e: &SelectionNotifyEvent) {
        if e.property == x11rb::NONE {
            // They don't have it in that format: the older one.
            if e.target == self.a.UTF8_STRING && self.sel.wanted.is_some() {
                let latin = Atom::from(AtomEnum::STRING);
                let _ = self.c.convert_selection(self.sel.owner, e.selection, latin, self.a.TERMKYN_PASTE, e.time);
            } else {
                self.sel.wanted = None;
            }
            return;
        }
        let Some((kind, data)) = self.take_property(e.property) else { return };
        if kind == self.a.INCR {
            self.sel.incoming = Some(Vec::new());
            return;
        }
        let latin = kind == Atom::from(AtomEnum::STRING);
        self.pasted(data, latin);
    }

    fn pasted(&mut self, data: Vec<u8>, latin: bool) {
        let Some((id, files)) = self.sel.wanted.take() else { return };
        let text =
            if latin { data.iter().map(|b| *b as char).collect() } else { String::from_utf8_lossy(&data).into_owned() };
        let text = if files { crate::out::dropped(&text) } else { text };
        self.evs.push(Ev::Paste(id, text));
        if let Some(d) = self.sel.drag.take() {
            let m = [d.win, 1, self.a.XdndActionCopy, 0, 0];
            self.tell(d.from, self.a.XdndFinished, m);
        }
    }

    pub fn selection_property(&mut self, e: &PropertyNotifyEvent) {
        if e.window == self.sel.owner && e.state == Property::NEW_VALUE {
            if self.sel.incoming.is_none() || ![self.a.TERMKYN_PASTE, self.a.TERMKYN_DROP].contains(&e.atom) {
                return;
            }
            let Some((_, part)) = self.take_property(e.atom) else { return };
            let over = part.is_empty();
            if let Some(v) = self.sel.incoming.as_mut().filter(|v| v.len() + part.len() <= MAX) {
                v.extend(part);
            }
            if over && let Some(all) = self.sel.incoming.take() {
                self.pasted(all, false);
            }
        } else if e.state == Property::DELETE
            && let Some(i) = self.sel.sending.iter().position(|s| s.to == e.window && s.prop == e.atom)
        {
            // It already read the previous chunk: here goes the next one. An empty one says it is over.
            let s = &mut self.sel.sending[i];
            let end = (s.at + CHUNK).min(s.text.len());
            let part = &s.text.as_bytes()[s.at..end];
            let _ = self.c.change_property8(PropMode::REPLACE, s.to, s.prop, s.kind, part);
            if part.is_empty() {
                self.sel.sending.remove(i);
            } else {
                s.at = end;
            }
        }
    }

    /// Another program wants what was copied.
    pub fn selection_asked(&mut self, e: &SelectionRequestEvent) {
        let a = &self.a;
        let text = if e.selection == a.CLIPBOARD { &self.sel.clipboard } else { &self.sel.primary };
        let prop = if e.property == x11rb::NONE { e.target } else { e.property };
        let string = Atom::from(AtomEnum::STRING);
        let kinds = [a.UTF8_STRING, a.TEXT_UTF8, a.TEXT_PLAIN, a.TEXT, string];
        let mut answer = x11rb::NONE;
        if let Some(t) = text.clone() {
            if e.target == a.TARGETS {
                let mut all = vec![a.TARGETS, a.TIMESTAMP];
                all.extend(kinds);
                let _ = self.c.change_property32(PropMode::REPLACE, e.requestor, prop, AtomEnum::ATOM, &all);
                answer = prop;
            } else if kinds.contains(&e.target) {
                let kind = if e.target == a.TEXT { a.UTF8_STRING } else { e.target };
                if t.len() > CHUNK.min(self.c.maximum_request_bytes() - 64) {
                    let watch = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
                    let _ = self.c.change_window_attributes(e.requestor, &watch);
                    let _ = self.c.change_property32(PropMode::REPLACE, e.requestor, prop, a.INCR, &[t.len() as u32]);
                    self.sel.sending.retain(|s| s.to != e.requestor || s.prop != prop);
                    self.sel.sending.truncate(16);
                    self.sel.sending.push(Sending { to: e.requestor, prop, kind, text: t, at: 0 });
                } else {
                    let _ = self.c.change_property8(PropMode::REPLACE, e.requestor, prop, kind, t.as_bytes());
                }
                answer = prop;
            }
        }
        let n = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: e.time,
            requestor: e.requestor,
            selection: e.selection,
            target: e.target,
            property: answer,
        };
        let _ = self.c.send_event(false, e.requestor, EventMask::NO_EVENT, n);
    }

    // ------------------------------------------------------------ dropping files

    fn tell(&self, to: Window, kind: Atom, data: [u32; 5]) {
        let _ = self.c.send_event(false, to, EventMask::NO_EVENT, ClientMessageEvent::new(32, to, kind, data));
    }

    pub fn dragged(&mut self, e: &ClientMessageEvent) {
        let d = e.data.as_data32();
        let a = &self.a;
        if e.type_ == a.XdndEnter {
            let mut kinds = vec![d[2], d[3], d[4]];
            if d[1] & 1 != 0 {
                let r = self.c.get_property(false, d[0], a.XdndTypeList, AtomEnum::ATOM, 0, 256);
                let r = r.ok().and_then(|r| r.reply().ok());
                kinds = r.and_then(|r| r.value32().map(Iterator::collect)).unwrap_or_default();
            }
            let order = [a.TEXT_URIS, a.UTF8_STRING, a.TEXT_UTF8, a.TEXT_PLAIN];
            let kind = order.into_iter().find(|k| kinds.contains(k));
            self.sel.drag = kind.map(|kind| Drag { from: d[0], win: e.window, kind });
        } else if e.type_ == a.XdndPosition {
            let ok = u32::from(self.sel.drag.is_some());
            self.tell(d[0], a.XdndStatus, [e.window, ok, 0, 0, a.XdndActionCopy]);
        } else if e.type_ == a.XdndLeave {
            self.sel.drag = None;
        } else if e.type_ == a.XdndDrop {
            let id = self.wins.iter().find(|w| w.xid == e.window).map(|w| w.id);
            match (&self.sel.drag, id) {
                (Some(g), Some(id)) => {
                    self.sel.wanted = Some((id, g.kind == a.TEXT_URIS));
                    self.sel.incoming = None;
                    let _ = self.c.convert_selection(self.sel.owner, a.XdndSelection, g.kind, a.TERMKYN_DROP, d[2]);
                }
                _ => self.tell(d[0], a.XdndFinished, [e.window, 0, 0, 0, 0]),
            }
        }
    }
}
