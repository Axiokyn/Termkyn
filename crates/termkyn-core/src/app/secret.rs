//! Passwords. When a program asks for one, what you type does not show; here it is covered with
//! one shape per letter. Only how many letters there are is kept: never which ones.

use super::*;
use crate::color::Rgba;
use crate::config::{Mask, Typing};
use crate::mask::{self, Marks};
use crate::view::{Fill, Shine};
use termkyn_vt::term::Shell;

/// No need to count beyond this.
const MOST: usize = 512;

#[derive(Default)]
pub struct Secret {
    /// The program turned echo off: it is waiting for a password.
    pub on: bool,
    /// When each letter was typed. Which ones they were is not kept.
    born: Vec<f64>,
    /// When it started asking for it, and the last key.
    since: f64,
    beat: f64,
    seed: u64,
    /// How many drawings were made.
    frames: u64,
    /// What is shown, and where the cursor ends up (in pixels from the first cell).
    pub shine: Option<Shine>,
    pub cursor: Option<(f32, f32)>,
    key: Option<Key>,
    /// Still moving.
    moving: bool,
}

/// What the drawing was made with.
type Key = ((usize, usize, usize, bool), Typing, [[u8; 4]; 3], (usize, usize));

impl Secret {
    /// This was sent to the program. It reads it line by line: erasing removes a letter, and Enter
    /// or cancel end it.
    pub fn typed(&mut self, bytes: &[u8], now: f64) {
        if !self.on {
            return;
        }
        for b in bytes {
            match b {
                0x7f => _ = self.born.pop(),
                // Ctrl+U erases everything; Ctrl+W, back to a space, and there is no knowing if there was one.
                b'\r' | b'\n' | 0x03 | 0x04 | 0x15 | 0x17 | 0x1a | 0x1c => self.born.clear(),
                // What follows in a multi-byte letter was already counted.
                0x80..=0xbf => continue,
                _ if self.born.len() < MOST => self.born.push(now),
                _ => {}
            }
            self.seed = mask::mixed(self.seed ^ now.to_bits());
        }
        self.beat = now;
        self.moving = true;
    }

    /// For the previews: `n` letters, the last one `age` seconds ago and one every `each`.
    pub(super) fn show(&mut self, n: usize, now: f64, age: f64, each: f64) {
        self.born = (0..n).rev().map(|i| now - age - i as f64 * each).collect();
        (self.beat, self.since, self.seed) = (now - age, f64::MIN, mask::mixed(n as u64));
        // The cursor, straight to its place.
        (self.cursor, self.moving) = (None, true);
    }

    /// What the program was already showing with its own asterisks.
    fn follow(&mut self, n: usize, now: f64) {
        if self.born.is_empty() {
            self.since = now;
        }
        if n != self.born.len() {
            self.born.resize(n.min(MOST), now);
            (self.beat, self.seed) = (now, mask::mixed(self.seed ^ now.to_bits()));
        }
    }

    fn clear(&mut self) -> bool {
        self.born.clear();
        (self.key, self.cursor, self.moving) = (None, None, false);
        self.shine.take().is_some()
    }
}

/// What is known about the cursor's row: what comes before, how many asterisks the program put,
/// and how many cells are left.
fn prompt(core: &termkyn_vt::term::Core) -> Option<(bool, usize, usize)> {
    let (x, y) = core.cursor();
    let row = core.grid.line(core.grid.top() + y)?;
    let at = |x: usize| row.at(x).char().unwrap_or(' ');
    if (x..core.cols()).any(|x| !row.at(x).is_blank()) {
        return None;
    }
    let own = (0..x).rev().take_while(|x| matches!(at(*x), '*' | '•' | '●')).count();
    let end = (0..x - own).rev().map(at).find(|c| *c != ' ');
    // “Contraseña:”, “Password for ana:”, “PIN?”. With anything else it may not be one: in “>>> **”
    // the asterisks are real.
    Some((end.is_some_and(|c| matches!(c, ':' | '?' | '：')), own, core.cols() - x + own))
}

impl App {
    /// The program stopped showing what is typed, or went back to it.
    pub fn set_secret(&mut self, id: PaneId, on: bool) {
        let now = self.now;
        let Some(p) = self.panes.get_mut(&id).filter(|p| p.secret.on != on) else { return };
        p.secret.clear();
        (p.secret.on, p.secret.since, p.secret.moving) = (on, now, on);
        p.secret.seed = mask::mixed(id ^ now.to_bits());
        self.dirty.text = true;
    }

    /// Builds what covers the passwords of the visible panes.
    pub(super) fn secrets(&mut self, dt: f32) {
        let (now, anim, cfg) = (self.now, self.cfg.general.animations, self.cfg.typing.clone());
        for id in self.visible() {
            let Some(p) = self.panes.get_mut(&id) else { continue };
            // The program's own asterisks are replaced only while one is running.
            let running = matches!(p.term.shell, Shell::Running(_));
            let around = match cfg.mask {
                Mask::None => None,
                _ if p.term.in_alt() || p.ended.is_some() || !(p.secret.on || running) => None,
                _ => prompt(&p.term),
            };
            let Some((asks, own, room)) = around.filter(|(asks, own, _)| p.secret.on || *asks && *own > 0) else {
                self.dirty.text |= p.secret.shine.is_some();
                let had = std::mem::take(&mut p.secret.born);
                p.secret.clear();
                // A half-written row does not lose the count.
                p.secret.born = if p.secret.on { had } else { Vec::new() };
                continue;
            };
            let own = if p.secret.on { 0 } else { own };
            let s = &mut p.secret;
            if !s.on {
                s.follow(own, now);
            }
            let n = s.born.len();
            let lock = cfg.lock && (asks || n > 0);
            // The last spot is for the cursor.
            let room = room.saturating_sub(1);
            let first = n.saturating_sub(mask::fits(cfg.mask, lock, room));
            let kind = if n == 0 { Mask::None } else { cfg.mask };
            let cells = mask::width(kind, lock, n - first).min(room as f32);
            let m = self.sizes.of(p.grown).m;
            let (cw, ch) = (m.w, m.h);
            let (x, y) = p.term.cursor();
            let from = x - own;
            // The cursor goes after the last one.
            let to = (from as f32 + cells) * cw as f32;
            let at = s.cursor.filter(|c| anim && c.1 == (y * ch) as f32).map_or(to, |c| c.0);
            let next = if anim { at + (to - at) * (1.0 - (-dt * 30.0).exp()) } else { to };
            let next = if (next - to).abs() < 0.5 { to } else { next };
            let cursor = Some((next, (y * ch) as f32));
            let slid = s.cursor != cursor;
            s.cursor = cursor;

            let age = |t: f64| if anim { (now - t).clamp(0.0, 60.0) as f32 } else { 60.0 };
            let popping = s.born.last().is_some_and(|t| age(*t) < mask::POP) || age(s.since) < mask::POP;
            let beating = kind == Mask::Pulse && age(s.beat) < mask::BEAT;
            let line = p.term.grid.top() + y;
            let rgb = |c: [u8; 3]| Rgba::rgb8(c[0], c[1], c[2]);
            let (bg, ink) = (rgb(p.term.theme.bg), rgb(p.term.theme.fg));
            let accent = theme::readable(self.pal.accent, bg, 3.0);
            let colors = [bg.premul8(), ink.premul8(), accent.premul8()];
            let look = ((line, from, n, lock), cfg.clone(), colors, (cw, ch));
            // One more frame when it ends: that leaves each one at its exact size.
            let was = std::mem::replace(&mut s.moving, popping || beating || next != to);
            if !was && !s.moving && !slid && s.key.as_ref() == Some(&look) {
                continue;
            }
            self.dirty.text = true;
            let wide = (cells.ceil() as usize).min(room);
            if wide == 0 {
                (s.shine, s.key) = (None, Some(look));
                continue;
            }
            let ages: Vec<f32> = s.born.iter().map(|t| age(*t)).collect();
            let marks = Marks {
                kind,
                color: cfg.mask_color,
                lock,
                ink,
                accent,
                dark: bg.is_dark(),
                seed: s.seed,
                ages: &ages,
                beat: age(s.beat),
                born: age(s.since),
            };
            let pm = marks.draw(self.sizes.of_mut(p.grown), ((wide * cw) as u32, ch as u32), first);
            s.frames += 1;
            let key = s.frames ^ 1 << 62;
            s.shine = pm.map(|pm| Shine { line, from, to: from + wide, fill: Fill::Art { pm, dy: 0, show: 1.0 }, key });
            s.key = Some(look);
        }
    }

    pub(super) fn secrets_next(&self, now: f64) -> Option<f64> {
        self.visible().iter().any(|id| self.panes.get(id).is_some_and(|p| p.secret.moving)).then_some(now)
    }
}
