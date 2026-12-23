//! The dimmed letters that appear after the cursor: how the command being typed could go on.
//! → (or End, or Tab) accepts them; until then they are not part of anything.

use super::*;
use crate::hints::{self, Place};
use termkyn_vt::keys::{Input, Key};

/// How long a new one takes to appear.
const FADE: f64 = 0.14;

/// What is being suggested.
pub(super) struct Ghost {
    pub pane: PaneId,
    /// What has been typed so far, and what is missing.
    typed: String,
    rest: String,
    /// What fits in the row, and how much of it shows.
    pub shown: String,
    pub show: f32,
    t0: f64,
}

/// What was already asked, so as not to search on every frame.
#[derive(Default)]
pub(super) struct Asked {
    shelf: bool,
    /// The folder being read.
    list: Option<String>,
    /// What was last searched with, and what came out.
    key: Option<(PaneId, String, String, u64)>,
    rest: String,
    /// Escape was pressed with this typed.
    off: Option<(PaneId, String)>,
    /// The last key was a Tab that went to the shell. The ones that follow do too: it may be
    /// showing its list, or waiting for the second one to show it.
    tab: bool,
}

impl Asked {
    /// What is known may be from before: it is asked for the next time something is typed.
    pub fn again(&mut self) {
        (self.shelf, self.key) = (false, None);
    }
}

impl App {
    pub fn set_shelf(&mut self, s: Arc<Shelf>) {
        if Arc::ptr_eq(&self.book.shelf, &s) {
            return;
        }
        self.book.set_shelf(s);
        self.share_programs();
    }

    /// Tells each terminal which programs there are, if what is typed takes color. On another machine
    /// there is no knowing.
    pub(super) fn share_programs(&mut self) {
        let all = self.cfg.typing.colors.then(|| self.book.shelf.programs.clone());
        for p in self.panes.values_mut() {
            p.term.programs = all.clone().filter(|_| p.proc.remote.is_none());
        }
        self.dirty.text = true;
    }

    /// Asks for what there is on the computer the first time something is typed.
    fn ask_shelf(&mut self) {
        if !std::mem::replace(&mut self.asked.shelf, true) {
            self.cmds.push(Cmd::Shelf);
        }
    }

    pub fn set_folder(&mut self, f: Folder) {
        if self.asked.list.as_ref() == Some(&f.path) {
            self.asked.list = None;
        }
        self.book.set_folder(f);
        self.dirty.text = true;
    }

    /// What has been typed so far, if it is somewhere suggestions apply, and how much room is left.
    fn typing_now(&self) -> Option<(PaneId, String, usize)> {
        let quiet = self.modal.is_some() || self.find_focused() || !self.preedit.is_empty();
        if !self.cfg.typing.suggest || quiet || !self.chrome.active || self.tab()?.all {
            return None;
        }
        let p = self.current()?;
        // fish already suggests, and on another machine there is no knowing what is there.
        if p.term.view != 0 || p.proc.remote.is_some() || p.proc.name == "fish" || p.ended.is_some() {
            return None;
        }
        let (typed, room) = p.term.typing()?;
        Some((p.id, typed, room))
    }

    /// Looks for how what is being typed goes on.
    pub(super) fn suggest(&mut self) {
        if self.cfg.typing.colors && !self.asked.shelf && self.current().is_some_and(|p| !p.term.ink().is_empty()) {
            self.ask_shelf();
        }
        let old = self.ghost.take();
        self.ghost = self.typing_now().and_then(|(pane, typed, room)| self.think(pane, typed, room, old.as_ref()));
        let seen = |g: &Option<Ghost>| g.as_ref().map(|g| (g.pane, g.shown.clone(), g.show.to_bits()));
        self.dirty.text |= seen(&old) != seen(&self.ghost);
    }

    fn think(&mut self, pane: PaneId, typed: String, room: usize, old: Option<&Ghost>) -> Option<Ghost> {
        let slip = self.panes.get(&pane)?.slip.clone().filter(|_| self.cfg.typing.fix);
        let empty = if slip.is_some() { typed.starts_with(' ') } else { typed.trim().is_empty() };
        if empty || self.asked.off.as_ref().is_some_and(|o| *o == (pane, typed.clone())) {
            return None;
        }
        self.asked.off = None;
        self.ask_shelf();
        let p = self.panes.get(&pane)?;
        let cwd = if p.term.cwd.is_empty() { &p.proc.cwd } else { &p.term.cwd };
        let key = (pane, typed.clone(), cwd.clone(), self.book.rev);
        if self.asked.key.as_ref() != Some(&key) {
            let home = self.home.to_string_lossy();
            let at = Place { cwd, home: &home, files: self.cfg.typing.files, names: p.term.names() };
            // First, what was meant by the one that just failed.
            let fixed = slip.map(|(cmd, exit)| self.book.mend(&cmd, exit, &at)).unwrap_or_default();
            let a = match hints::after(&fixed.rest, &typed) {
                Some(r) => hints::Answer { rest: r.into(), read: None },
                None => {
                    let a = self.book.complete(&typed, &at);
                    hints::Answer { read: a.read.or(fixed.read), ..a }
                }
            };
            // One folder at a time: the next letter may ask for another.
            if let Some(dir) = a.read.filter(|_| self.asked.list.is_none()) {
                self.asked.list = Some(dir.clone());
                self.cmds.push(Cmd::List(dir));
            }
            (self.asked.key, self.asked.rest) = (Some(key), a.rest);
        }
        let rest = self.asked.rest.clone();
        let shown = cut(&rest, room);
        if shown.is_empty() {
            return None;
        }
        // If it is the same one, they kept typing it: it does not fade in again.
        let same = |g: &&Ghost| {
            let (a, b) = (g.typed.len() + g.rest.len(), typed.len() + rest.len());
            g.pane == pane && a == b && g.typed.chars().chain(g.rest.chars()).eq(typed.chars().chain(rest.chars()))
        };
        let t0 = old.filter(same).map_or(self.now, |g| g.t0);
        let age = if self.cfg.general.animations { ((self.now - t0) / FADE).clamp(0.0, 1.0) } else { 1.0 };
        let show = self.cfg.typing.strength * age as f32;
        Some(Ghost { pane, typed, rest, shown, show, t0 })
    }

    /// For the previews: whichever applies, already whole.
    pub(super) fn suggest_still(&mut self) {
        self.suggest();
        self.ghost.iter_mut().for_each(|g| g.t0 = f64::MIN);
    }

    pub(super) fn suggest_next(&self, now: f64) -> Option<f64> {
        let g = self.ghost.as_ref()?;
        (self.cfg.general.animations && now - g.t0 < FADE + 0.02).then_some(now)
    }

    /// The keys that accept the suggestion, whole or word by word. `false`: it was not for that.
    pub(super) fn accept(&mut self, i: &Input) -> bool {
        let again = std::mem::replace(&mut self.asked.tab, i.key == Key::Tab);
        // An empty line: they moved on.
        if i.key == Key::Enter
            && let Some(id) = self.tab().map(|t| t.focus)
            && let Some(p) = self.panes.get_mut(&id)
            && p.slip.take().is_some()
        {
            self.asked.key = None;
        }
        let Some(g) = &self.ghost else { return false };
        let m = i.mods;
        // What is shown may be from before the last thing typed.
        let fresh = self.typing_now().is_some_and(|(pane, typed, _)| pane == g.pane && typed == g.typed);
        if !fresh || m.shift || m.logo {
            return false;
        }
        let text = match i.key {
            Key::Right | Key::End if !m.ctrl && !m.alt => g.rest.as_str(),
            // Without a suggestion in view, or with this off, Tab is the shell's.
            Key::Tab if !m.ctrl && !m.alt && self.cfg.typing.tab && !again => g.rest.as_str(),
            Key::Right if m.ctrl != m.alt => hints::first_word(&g.rest),
            Key::Escape if !m.ctrl && !m.alt => {
                // Escape also belongs to the shell: it just stops being shown.
                self.asked.off = Some((g.pane, g.typed.clone()));
                self.dirty.text = true;
                return false;
            }
            _ => return false,
        };
        let (pane, b) = (g.pane, text.as_bytes().to_vec());
        if let Some(p) = self.panes.get_mut(&pane) {
            p.typed_at = self.now;
            p.selection = None;
        }
        self.cmds.push(Cmd::Write(pane, b));
        self.asked.tab = false;
        self.dirty.text = true;
        true
    }
}

/// What fits of `text` in `room` cells; if there is more, it ends in “…”.
fn cut(text: &str, room: usize) -> String {
    let width = |c: char| termkyn_vt::term::width(c);
    if text.chars().map(width).sum::<usize>() <= room {
        return text.into();
    }
    let mut left = room.saturating_sub(1);
    let mut out: String = text
        .chars()
        .take_while(|c| {
            let fits = width(*c) <= left;
            left = left.saturating_sub(width(*c));
            fits
        })
        .collect();
    if !out.is_empty() {
        out.push('…');
    }
    out
}
