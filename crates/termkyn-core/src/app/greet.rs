//! The welcome of each pane: when it appears, how it comes in and when it is drawn again.

use super::*;
use crate::config::{GreetIn, Greeting};
use crate::pane::Shown;
use crate::welcome::{ENTER, Ink, Sheet};
use crate::zone::Zone;
use std::rc::Rc;
use termkyn_vt::image::Image;

/// The longest the shell waits for the machine's data.
const PATIENCE: f64 = 0.4;
/// Between one frame and the next, while it comes in.
const FRAME: f64 = 0.022;
/// How often the machine is checked if the meters stay live, and how long to wait the first
/// time to know how busy the processor is.
const EVERY: f64 = 2.0;
const FIRST: f64 = 0.35;

impl App {
    /// A newly opened pane gets a welcome, if it is turned on.
    pub(super) fn greet(&mut self, id: PaneId) {
        let w = &self.cfg.welcome;
        if w.style == Greeting::None || w.on == GreetIn::Window && self.greeted {
            return;
        }
        self.greeted = true;
        if let Some(p) = self.panes.get_mut(&id) {
            p.hello = Hello::Waiting(None);
            self.cmds.push(Cmd::Vitals);
        }
    }

    /// What is known about the machine arrived.
    pub fn set_facts(&mut self, f: Arc<Facts>) {
        self.facts = Some(f);
    }

    /// How much is in use arrived.
    pub fn set_vitals(&mut self, v: Vitals) {
        self.vitals = Some(v);
        for p in self.panes.values_mut() {
            if let Hello::Shown(s) = &mut p.hello
                && v.cpu.is_some()
            {
                // Disk and memory, only if they were asked to stay live: otherwise the snapshot remains.
                s.want = if self.cfg.welcome.live { v } else { Vitals { cpu: v.cpu, ..s.want } };
            }
        }
    }

    /// The font or the colors changed.
    pub(super) fn redraw_greetings(&mut self) {
        for p in self.panes.values_mut() {
            if let Hello::Shown(s) = &mut p.hello {
                s.stale = true;
            }
        }
    }

    /// Writes the ones that were waiting for what is known about the machine.
    pub(super) fn write_greetings(&mut self) {
        let now = self.now;
        for p in self.panes.values_mut() {
            let Hello::Waiting(until) = &mut p.hello else { continue };
            if p.told == (0, 0) {
                continue;
            }
            let until = *until.get_or_insert(now + PATIENCE);
            match (&self.facts, self.vitals) {
                (Some(f), Some(v)) => {
                    let hour = self.hour.unwrap_or_else(clock);
                    p.hello = match Sheet::new(&self.cfg.welcome, f, &v, p.told, hour) {
                        Some(sheet) => {
                            p.term.feed(sheet.ansi().as_bytes());
                            Hello::Shown(Box::new(Shown {
                                sheet,
                                key: 0,
                                t0: now,
                                at: 0.0,
                                stale: true,
                                hidden: false,
                                seen: Vitals { cpu: Some(0.0), ..v },
                                want: v,
                                asked: now,
                            }))
                        }
                        None => Hello::No,
                    };
                    self.dirty.text = true;
                }
                // The shell should not be delayed by this.
                _ if now >= until => p.hello = Hello::No,
                _ => continue,
            }
        }
    }

    /// Writes the ones that were waiting and advances the ones that move.
    pub(super) fn greetings(&mut self, dt: f32) {
        self.write_greetings();
        let now = self.now;
        let ids: Vec<PaneId> = self.panes.values().filter(|p| !matches!(p.hello, Hello::No)).map(|p| p.id).collect();
        for id in ids {
            let shown = self.visible().contains(&id);
            let Some(p) = self.panes.get_mut(&id) else { continue };
            let Hello::Shown(s) = &mut p.hello else { continue };
            // Does not fit even squeezed: only the text stays; the drawing returns when there is room.
            let hide = p.term.cols() < s.sheet.cols;
            if s.hidden != hide {
                (s.hidden, s.stale) = (hide, true);
                if hide && s.key != 0 {
                    p.term.repaint(s.key, Rc::new(Image::new(1, 1, vec![0; 4])), (1, 1));
                    self.dirty.text = true;
                }
            }
            if hide {
                continue;
            }
            if s.key != 0 && !(shown && s.seen_in(&p.term)) {
                continue;
            }
            let first = s.want.cpu.is_none() && now - s.t0 > FIRST;
            let again = self.cfg.welcome.live && self.chrome.active && now - s.asked >= EVERY;
            if s.sheet.lively() && (first && s.asked <= s.t0 || again) {
                s.asked = now.max(s.t0 + 0.001);
                self.cmds.push(Cmd::Vitals);
            }
            let anim = self.cfg.general.animations;
            if !s.moving(now) && s.at >= s.t0 + ENTER || !s.stale && now - s.at < FRAME * 0.8 {
                continue;
            }
            s.step(dt, anim);
            let m = self.sizes.of(p.grown).m;
            let ink = Ink { theme: &p.term.theme, accent: self.pal.accent, cell: (m.w, m.h) };
            let t = if anim { now - s.t0 } else { ENTER };
            let Some(im) = s.sheet.draw(&mut self.res, &ink, &s.seen, t) else { continue };
            // The last frame is the one that stays: with everything in place.
            (s.at, s.stale) = (if t >= ENTER { now.max(s.t0 + ENTER) } else { now }, false);
            let size = (s.sheet.cols as u16, s.sheet.rows as u16);
            if s.key == 0 {
                s.key = p.term.underlay(im, (0, 0), size);
            } else if !p.term.repaint(s.key, im, size) {
                p.hello = Hello::No;
            }
            self.dirty.text = true;
        }
    }

    pub(super) fn greetings_next(&self, now: f64) -> Option<f64> {
        let mut at: Option<f64> = None;
        for p in self.visible().iter().filter_map(|id| self.panes.get(id)) {
            let t = match &p.hello {
                Hello::No => continue,
                Hello::Waiting(_) if self.facts.is_some() && self.vitals.is_some() => now,
                Hello::Waiting(until) => until.unwrap_or(now),
                Hello::Shown(s) => {
                    if s.hidden || s.key != 0 && !s.seen_in(&p.term) {
                        continue;
                    }
                    if s.moving(now) || s.at < s.t0 + ENTER {
                        s.at + FRAME
                    } else if s.sheet.lively() && s.want.cpu.is_none() && s.asked <= s.t0 {
                        s.t0 + FIRST
                    } else if s.sheet.lively() && self.cfg.welcome.live && self.chrome.active {
                        s.asked + EVERY
                    } else {
                        continue;
                    }
                }
            };
            at = Some(at.map_or(t, |a: f64| a.min(t)));
        }
        at.map(|t| t.max(now))
    }
}

/// The hour on the clock.
fn clock() -> u32 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    Zone::system().hour(t as i64)
}
