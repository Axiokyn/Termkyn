//! Progress inside the text. Where the program draws a bar, the animation goes in those same
//! cells; where it only writes a percentage, the letters fill with color. The real text is not
//! touched: copying and searching use what the program wrote, and it shows again at the end.

use super::*;
use crate::color::Rgba;
use crate::config::{Finish, WorkAt};
use crate::effects::{self, PARTY, Scene, Strip};
use crate::geom::{Rect, clamp01, lerp};
use crate::gfx::Painter;
use crate::job;
use crate::theme;
use crate::view::{Fill, Shine};
use std::time::Duration;
use termkyn_vt::Attr;
use termkyn_vt::grid::Row;
use termkyn_vt::term::Shell;

/// Between one frame and the next.
const FRAME: f64 = 0.033;
const FADE: f32 = 0.22;
/// How long it stays once finished.
const STAY: f32 = 0.9;
/// With no changes for this long, it is no longer progressing.
const STALE: f64 = 12.0;
/// Some programs erase the row and write it again: nothing went away in between.
const GRACE: f64 = 0.2;
/// For an unknown program, how many times a bar has to advance in place.
const SURE: u32 = 2;
/// Already complete.
const WHOLE: f32 = 0.9995;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    Good,
    Bad,
    /// It was cut short or we lost track: the text comes back and that's it.
    Cut,
}

/// Progress seen on a row.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Find {
    line: usize,
    seq: u64,
    /// The columns of the bar, or of the whole text.
    from: usize,
    to: usize,
    bar: bool,
    part: f32,
}

/// One being tracked.
#[derive(Clone, Debug)]
struct Streak {
    f: Find,
    /// What is shown, which follows the real value.
    seen: f32,
    t0: f64,
    /// When it last advanced, and how many times it did so without changing rows.
    at: f64,
    turns: u32,
    seed: u32,
    shown: Option<f64>,
    gone: Option<f64>,
    end: Option<(f64, How)>,
}

struct Party {
    line: usize,
    t0: f64,
    seed: u32,
}

#[derive(Default)]
pub struct Live {
    /// Something arrived that has not been read yet.
    pub fresh: bool,
    /// The first row of the screen the last time it was read.
    top: usize,
    drawn: f64,
    size: (usize, usize),
    /// The last command seen running.
    command: Option<u32>,
    list: Vec<Streak>,
    /// The row that shines while it is not known how much is left.
    wait: Option<usize>,
    party: Option<Party>,
    /// What gets drawn.
    pub shines: Vec<Shine>,
    drawings: u64,
}

impl Live {
    /// Stops tracking everything. `true`: something was being shown.
    fn clear(&mut self) -> bool {
        self.list.clear();
        self.wait = None;
        self.party = None;
        let seen = !self.shines.is_empty();
        self.shines.clear();
        seen
    }

    /// Did what was drawn end up somewhere else?
    fn shifted(&self) -> bool {
        let here = |l: usize, a: usize, b: usize| {
            let own = self.list.iter().any(|s| (s.f.line, s.f.from, s.f.to) == (l, a, b));
            own || self.wait == Some(l)
        };
        !self.shines.iter().all(|s| here(s.line, s.from, s.to))
    }

    fn moving(&self) -> bool {
        self.wait.is_some() || self.list.iter().any(|s| s.shown.is_some())
    }

    /// Merges what was just read with what was being tracked. `known`: it is one of the commands
    /// that take a while. `blank`: that row is empty.
    fn update(
        &mut self,
        finds: &[Find],
        top: usize,
        (known, idle): (bool, bool),
        now: f64,
        blank: impl Fn(usize) -> bool,
    ) {
        let was = std::mem::replace(&mut self.top, top);
        let last = finds.iter().map(|f| f.line).max();
        self.list.retain_mut(|s| {
            // A bar fixed at the bottom (apt) stays in the same place on screen, even if the rest scrolls.
            let fixed = |f: &&Find| {
                let place = f.bar && s.f.bar && (f.from, f.to) == (s.f.from, s.f.to) && f.part + 0.02 >= s.f.part;
                place && top != was && f.line + was == s.f.line + top
            };
            let Some(f) = finds.iter().find(|f| f.line == s.f.line).or_else(|| finds.iter().find(fixed)) else {
                return blank(s.f.line) && now - *s.gone.get_or_insert(now) < GRACE;
            };
            s.gone = None;
            if f.seq != s.f.seq {
                if (f.part - s.f.part).abs() > 0.0004 {
                    s.at = now;
                    s.turns += 1;
                }
                // Something else on the same row: start over.
                if f.part < s.f.part - 0.02 {
                    (s.seen, s.end) = (f.part, None);
                }
            }
            s.f = *f;
            if f.part >= WHOLE && s.end.is_none() {
                s.end = Some((now, How::Good));
            }
            s.end.is_none() || s.shown.is_some()
        });
        for f in finds.iter().filter(|f| f.part < WHOLE && !idle) {
            if self.list.iter().any(|s| s.f.line == f.line) {
                continue;
            }
            // Those that write a new row per step (“[ 45%] Building…”): it is still the same one.
            let old = self.list.iter_mut().find(|s| {
                let same = s.f.bar == f.bar && s.f.from == f.from && s.f.line < f.line;
                same && s.shown.is_some() && s.end.is_none() && s.turns == 0 && f.part + 0.02 >= s.f.part
            });
            if let Some(s) = old {
                (s.f, s.at) = (*f, now);
                continue;
            }
            self.list.push(Streak {
                f: *f,
                seen: 0.0,
                t0: now,
                at: now,
                turns: 0,
                seed: (now * 1000.0) as u64 as u32 ^ (f.line as u32).rotate_left(9),
                shown: None,
                gone: None,
                end: None,
            });
        }
        for s in self.list.iter_mut().filter(|s| s.end.is_none()) {
            let here =
                if known { s.f.bar || s.turns > 0 || Some(s.f.line) == last } else { s.f.bar && s.turns >= SURE };
            match (here, s.shown) {
                (true, None) => s.shown = Some(now),
                (false, Some(_)) => s.end = Some((now, How::Cut)),
                _ => {}
            }
        }
    }

    /// Drops what no longer advances and what ended with its command. Advances what is shown.
    fn step(&mut self, known: bool, over: Option<How>, now: f64, dt: f32, anim: bool) {
        let last = self.list.iter().map(|s| s.f.line).max();
        self.list.retain_mut(|s| {
            let quiet = now - s.at > STALE && !(known && Some(s.f.line) == last);
            if s.end.is_none()
                && let Some(how) = over.or(quiet.then_some(How::Cut))
            {
                s.end = Some((now, how));
            }
            let goal = if s.end.is_some_and(|e| e.1 == How::Good) { 1.0 } else { s.f.part };
            let speed = if s.end.is_some() { 16.0 } else { 7.0 };
            s.seen = if anim && (goal - s.seen).abs() > 0.0005 {
                lerp(s.seen, goal, 1.0 - (-dt.max(0.016) * speed).exp())
            } else {
                goal
            };
            s.end.is_none_or(|(t, how)| s.shown.is_some() && anim && ((now - t) as f32) < stay(how) + FADE)
        });
    }
}

fn stay(how: How) -> f32 {
    if how == How::Cut { 0.0 } else { STAY }
}

/// What a row says about how much is left.
fn look(line: usize, r: &Row) -> Option<Find> {
    let used = r.occupied().min(600);
    let cells = &r.cells[..used.min(r.cells.len())];
    // Almost none of them talk about that: they are discarded without building anything.
    let hint = |c: char| matches!(c, '%' | '/' | '━' | '█' | '▰' | '■' | '⣿' | '[' | '▕');
    // The curl table is all numbers, with none of those.
    let table = || {
        used >= 60 && cells.iter().find(|c| !c.is_blank()).is_some_and(|c| c.char().is_some_and(|c| c.is_ascii_digit()))
    };
    if !cells.iter().any(|c| c.char().is_some_and(hint)) && !table() {
        return None;
    }
    let half = |c: &termkyn_vt::Cell| c.attr.has(Attr::SPACER);
    let row: Vec<char> = cells.iter().map(|c| if half(c) { '\0' } else { c.char().unwrap_or('\u{fffd}') }).collect();
    let ink: Vec<u64> = cells.iter().map(|c| u64::from(c.fg.bits()) << 8 | u64::from(c.attr.has(Attr::DIM))).collect();
    let text: String = row.iter().filter(|c| **c != '\0').collect();
    let (bar, own) = (job::bar(&row, &ink), job::alone(&text));
    let find = |from, to, bar, part| Some(Find { line, seq: r.seq, from, to, bar, part });
    match (bar, own) {
        // The number is finer than the drawing, if they are about the same thing.
        (Some(b), Some(k)) => {
            let part = b.part.filter(|p| (p - k).abs() > 0.12).unwrap_or(k);
            find(b.from, b.to, true, part)
        }
        (Some(b), None) => find(b.from, b.to, true, b.part?),
        (None, Some(k)) => {
            let from = row.iter().position(|c| *c != ' ')?;
            find(from, used, false, k)
        }
        _ => None,
    }
}

impl App {
    fn in_text(&self) -> bool {
        self.cfg.work.card && self.cfg.work.at == WorkAt::Text
    }

    /// Reads what arrived and advances what is being shown by one frame.
    pub(super) fn lives(&mut self, dt: f32) {
        let (now, anim, on) = (self.now, self.cfg.general.animations, self.in_text());
        for id in self.visible() {
            let Some(p) = self.panes.get_mut(&id) else { continue };
            let size = (p.term.cols(), p.term.rows());
            if !on || p.term.in_alt() || p.live.size != size {
                self.dirty.text |= p.live.clear();
                p.live.size = size;
                if !on || p.term.in_alt() {
                    continue;
                }
            }
            let run = match p.term.shell {
                Shell::Running(n) => Some(n),
                _ => None,
            };
            let idle = matches!(p.term.shell, Shell::Prompt | Shell::Input(..) | Shell::Idle);
            let job = p.job.as_deref().filter(|j| !idle && j.running());
            let known = job.is_some();
            let long = job.is_some_and(|j| j.shown() && !j.reading.asks);
            p.live.command = run.or(p.live.command);
            let (top, rows) = (p.term.grid.top(), p.term.rows());
            let mid = p.term.sync.is_some_and(|t| t.elapsed() < Duration::from_millis(150));
            if p.live.fresh && !mid {
                p.live.fresh = false;
                if !idle || !p.live.list.is_empty() {
                    let first = output_start(&p.term, run);
                    let grid = &p.term.grid;
                    let finds: Vec<Find> = (first..top + rows).filter_map(|l| look(l, &*grid.line(l)?)).collect();
                    let blank = |l: usize| grid.line(l).is_some_and(|r| r.text_len() == 0);
                    p.live.update(&finds, top, (known, idle), now, blank);
                }
            }
            let over = idle.then(|| match p.live.command.and_then(|n| p.term.command(n)).and_then(|c| c.exit) {
                Some(0) => How::Good,
                Some(130 | 143) | None => How::Cut,
                Some(_) => How::Bad,
            });
            if p.live.moving() || !p.live.shines.is_empty() {
                p.live.step(known, over, now, dt, anim);
            }
            // Without knowing how much is left, a light sweeps over the last thing it wrote.
            let sure = p.live.list.iter().any(|s| s.shown.is_some());
            p.live.wait = if long && !sure && anim {
                let first = output_start(&p.term, run);
                (first..top + rows).rev().find(|l| p.term.grid.line(*l).is_some_and(|r| r.text_len() > 2))
            } else {
                None
            };
            if p.live.party.as_ref().is_some_and(|y| now - y.t0 > f64::from(PARTY)) {
                (p.live.party, self.dirty.over) = (None, true);
            }
            self.dirty.over |= p.live.party.is_some();
            // If something moved, don't wait: it would end up on top of something else.
            let due = now - p.live.drawn >= FRAME * 0.8 || !anim || p.live.shifted();
            if due && (p.live.moving() || !p.live.shines.is_empty()) {
                p.live.drawn = now;
                self.shine(id);
                self.dirty.text = true;
            }
        }
    }

    /// Builds what is drawn on the visible rows.
    fn shine(&mut self, id: PaneId) {
        let (now, anim, work) = (self.now, self.cfg.general.animations, self.cfg.work.clone());
        let Some(p) = self.panes.get_mut(&id) else { return };
        let m = self.sizes.of(p.grown).m;
        let (cw, ch, scale) = (m.w, m.h, self.scale);
        let top = p.term.view_top();
        let view = top.saturating_sub(1)..top + p.term.rows() + 1;
        let bg = p.term.theme.bg;
        let bg = Rgba::rgb8(bg[0], bg[1], bg[2]);
        let ink = |c: Rgba| theme::readable(c, bg, 4.5);
        let glow = if bg.is_dark() { Rgba::WHITE } else { self.pal.accent.darken(0.45) };
        let live = &mut p.live;
        let mut out = Vec::new();
        for s in live.list.iter().filter(|s| view.contains(&s.f.line)) {
            let Some(since) = s.shown else { continue };
            let age = |t: f64| (now - t) as f32;
            let mut show = if anim { clamp01(age(since) / FADE) } else { 1.0 };
            let how = s.end.map(|e| e.1);
            let ended = s.end.map(|e| age(e.0));
            if let (Some(t), Some(how)) = (ended, how) {
                show = show.min(1.0 - clamp01((t - stay(how)) / FADE));
            }
            let color = match how {
                Some(How::Bad) => self.pal.bad,
                Some(How::Good) => self.pal.good,
                _ => self.pal.accent,
            };
            let t = if anim { age(s.t0) } else { 2.0 };
            let wide = s.f.to - s.f.from;
            let fill = if s.f.bar {
                let dy = (ch / 10).max(1);
                let good = how == Some(How::Good);
                let part = Scene {
                    part: Some(s.seen),
                    k: s.seen,
                    t,
                    // When it ends well it keeps its colors: the flash says so, or the check mark.
                    accent: if good { self.pal.accent } else { color },
                    fg: self.pal.fg,
                    dark: self.pal.dark,
                };
                let strip = Strip {
                    effect: effects::pick(work.effect, s.seed),
                    flash: ended.filter(|_| good && anim),
                    check: ended.filter(|_| good && work.finish == Finish::Check).map(|t| (t, self.pal.good)),
                };
                let size = ((wide * cw) as u32, (ch - 2 * dy) as u32);
                match effects::strip(&mut self.res, &strip, &part, size, 4.0, scale) {
                    Some(pm) => Fill::Art { pm, dy: dy as i32, show },
                    None => continue,
                }
            } else {
                let front = s.seen * wide as f32;
                // It sweeps and starts over: it takes the same time whether the row is long or short.
                let light = -6.0 + (t * 0.75).fract() * (front + 14.0);
                Fill::Ink {
                    front: Some(front),
                    light: if anim { light } else { -99.0 },
                    t,
                    tint: ink(color),
                    glow,
                    show,
                }
            };
            out.push(Shine { line: s.f.line, from: s.f.from, to: s.f.to, fill, key: 0 });
        }
        if let Some(l) = live.wait.filter(|l| view.contains(l))
            && let Some(r) = p.term.grid.line(l)
        {
            let to = r.occupied();
            let from = r.cells.iter().position(|c| !c.is_blank()).unwrap_or(0);
            let t = (now % 3600.0) as f32;
            let light = -8.0 + (t * 0.6).fract() * ((to - from.min(to)) as f32 + 16.0);
            let fill = Fill::Ink { front: None, light, t, tint: ink(self.pal.accent), glow, show: 1.0 };
            out.push(Shine { line: l, from, to, fill, key: 0 });
        }
        for s in &mut out {
            live.drawings += 1;
            s.key = live.drawings;
        }
        live.shines = out;
    }

    pub(super) fn lives_next(&self, now: f64) -> Option<f64> {
        if !self.in_text() {
            return None;
        }
        let mut at: Option<f64> = None;
        let mut sooner = |t: f64| at = Some(at.map_or(t, |a: f64| a.min(t)));
        for id in self.visible() {
            let Some(p) = self.panes.get(&id).filter(|p| !p.term.in_alt()) else { continue };
            let l = &p.live;
            let idle = matches!(p.term.shell, Shell::Prompt | Shell::Input(..) | Shell::Idle);
            if l.fresh && (!idle || !l.list.is_empty()) {
                sooner(if p.term.sync.is_some() { now + 0.03 } else { now });
            }
            if l.party.is_some() {
                sooner(now + FRAME);
            }
            if !l.moving() && l.shines.is_empty() {
                continue;
            }
            let top = p.term.view_top();
            let view = top.saturating_sub(1)..top + p.term.rows() + 1;
            let seen = l.wait.iter().chain(l.list.iter().map(|s| &s.f.line)).any(|l| view.contains(l));
            if !self.cfg.general.animations {
                // Still: until something changes, or it is considered finished.
                l.list.iter().for_each(|s| sooner(s.at + STALE + 0.01));
                if idle {
                    sooner(now);
                }
            } else if seen || !l.shines.is_empty() {
                sooner(l.drawn + FRAME);
            } else {
                l.list.iter().filter_map(|s| s.end).for_each(|e| sooner(e.0 + f64::from(STAY + FADE) + 0.01));
            }
        }
        at.map(|t| t.max(now))
    }

    /// A made-up update at `t` seconds, for the previews: with a bar and without one.
    pub(super) fn show_live(&mut self, now: f64, t: f32) {
        const RUN: f32 = 5.0;
        let t = t % (RUN + STAY + FADE + 0.9);
        let k = clamp01(t / RUN);
        let n = (k * 100.0).floor();
        let Some((id, cols)) = self.current().map(|p| (p.id, p.term.cols())) else { return };
        let row = show_row(3, "firefox", k, cols);
        let text = format!("\x1b[?25l\r\x1b[1A{row}\r\n      Total        {n:3}%  24.6 MB/s\x1b[K");
        self.output(id, text.as_bytes());
        let Some(p) = self.panes.get_mut(&id) else { return };
        let end = p.term.grid.top() + p.term.cursor().1 + 1;
        let t0 = now - f64::from(t);
        let done = t - RUN;
        let one = |f: Find| Streak {
            f: Find { part: k, ..f },
            seen: k,
            t0,
            at: now,
            turns: 9,
            seed: 5,
            shown: Some(t0 - 1.0),
            gone: None,
            // It stays finished until it starts over.
            end: (done > 0.0).then_some((now - f64::from(done.min(STAY - 0.05)), How::Good)),
        };
        let grid = &p.term.grid;
        p.live.list = (end.saturating_sub(2)..end).filter_map(|l| look(l, &*grid.line(l)?)).map(one).collect();
        p.live.party = (done > 0.0 && self.cfg.work.finish == Finish::Confetti && self.cfg.general.animations)
            .then_some(Party { line: end - 1, t0: now - f64::from(done), seed: 5 });
        // The real job created when simulating the command does not count.
        p.job = None;
        (p.live.fresh, p.live.drawn, p.live.size) = (false, -9.0, (p.term.cols(), p.term.rows()));
        (self.dirty.text, self.dirty.over) = (true, true);
    }

    /// A long-running job ended well: the confetti comes out of the last thing it wrote.
    pub(super) fn celebrate(&mut self, id: PaneId) {
        let on = self.in_text() && self.cfg.work.finish == Finish::Confetti && self.cfg.general.animations;
        if !on || !self.visible().contains(&id) {
            return;
        }
        let now = self.now;
        let Some(p) = self.panes.get_mut(&id).filter(|p| !p.term.in_alt()) else { return };
        let (top, end) = (p.term.grid.top(), p.term.grid.top() + p.term.rows());
        if let Some(line) = (top..end).rev().find(|l| p.term.grid.line(*l).is_some_and(|r| r.text_len() > 0)) {
            p.live.party = Some(Party { line, t0: now, seed: (now * 1000.0) as u64 as u32 });
            self.dirty.over = true;
        }
    }

    pub(super) fn paint_party(&mut self, p: &mut Painter, id: PaneId) {
        let Some(pane) = self.panes.get(&id) else { return };
        let Some(y) = &pane.live.party else { return };
        let top = pane.term.view_top();
        if !(top..top + pane.term.rows()).contains(&y.line) {
            return;
        }
        let (m, s) = (self.sizes.of(pane.grown).m, self.scale);
        let (cw, ch) = (m.w as f32, m.h as f32);
        let used = pane.term.grid.line(y.line).map_or(0, |r| r.occupied()) as f32 * cw;
        let (x, mid) = (pane.text.x0 as f32 + used * 0.5, pane.text.y0 as f32 + ((y.line - top) as f32 + 0.5) * ch);
        let r = Rect::centered(x / s, mid / s, (used / s).clamp(160.0, 320.0), 108.0);
        let Some(area) = Rect::new(r.x - 60.0, r.y - 40.0, r.w + 120.0, r.h + 170.0).intersect(&pane.rect) else {
            return;
        };
        p.set_clip(Some(area));
        effects::confetti(p, r, (self.now - y.t0) as f32, y.seed);
        p.set_clip(Some(self.chrome.window(self.size.0, self.size.1).inset(1.0)));
        self.over.push(area);
    }
}

/// A row of the made-up update, sized to fit in `cols` columns.
pub(super) fn show_row(i: usize, name: &str, k: f32, cols: usize) -> String {
    let w = cols.saturating_sub(27).clamp(5, 20);
    let full = (k * w as f32).round() as usize;
    let (a, b, n) = ("#".repeat(full), "-".repeat(w.saturating_sub(full)), (k * 100.0).floor());
    format!("[{i}/3] {name:<12} [{a}{b}] {n:3}%")
}

/// The screen row from which the output of the running command starts.
fn output_start(t: &termkyn_vt::Term, run: Option<u32>) -> usize {
    let (top, end) = (t.grid.top(), t.grid.top() + t.rows());
    let Some(n) = run else { return top };
    let own = |l: usize| {
        let r = t.grid.head(l)?;
        if r.output == n { Some(l) } else { (r.prompt == n).then_some(l + 1) }
    };
    (top..end).rev().find_map(own).unwrap_or(top)
}
