//! The card for an update, a download or something similar: when it appears, how far along it
//! is and how it ends. It belongs to its pane and stays out of the way: under the pointer it
//! turns transparent.

use super::draw::HALO;
use super::input::Spot;
use super::*;
use crate::anim::ease_out_cubic;
use crate::color::Rgba;
use crate::config::{Finish, WorkAt};
use crate::effects::{self, PARTY, Scene};
use crate::geom::{Rect, clamp01, lerp};
use crate::gfx::{HAlign, Painter};
use crate::i18n;
use crate::job::{self, Kind, Reading};
use crate::menu::panel;
use crate::text::Weight;
use crate::view::duration;
use std::time::Duration;
use termkyn_vt::term::Shell;

/// Anything that lasts less than this never gets to show it.
const WAIT: f64 = 0.8;
/// Between one frame and the next.
const FRAME: f64 = 0.033;
/// How often the screen is read again, if something arrived.
const READ: f64 = 0.12;
/// How long the last reading stays valid: between steps, some programs go quiet for a while.
const STALE: f64 = 5.0;
/// How long it stays once finished, and if it went wrong.
const STAY: f64 = 2.8;
const STAY_BAD: f64 = 6.0;
const FADE: f64 = 0.22;
/// How much of it is visible under the pointer.
const VEIL: f32 = 0.13;

const W: f32 = 300.0;
const H: f32 = 108.0;

pub struct Job {
    pub kind: Kind,
    pub name: String,
    /// The command that brought it up; without one, a program that reported its progress.
    command: Option<u32>,
    seed: u32,
    t0: f64,
    /// When it started to show.
    since: Option<f64>,
    pub reading: Reading,
    /// The real value, and the one shown, which follows it.
    pub part: Option<f32>,
    seen: f32,
    part_at: f64,
    /// Where and when this step started, to work out how much is left.
    from: (f64, f32),
    left: Option<f32>,
    /// Something arrived that has not been read yet.
    pub fresh: bool,
    read_at: f64,
    drawn: f64,
    /// It was hidden with the close button.
    hidden: bool,
    alpha: f32,
    end: Option<End>,
}

struct End {
    /// The exit code it ended with.
    code: Option<i32>,
    took: Duration,
    /// When its ending was seen: if it was in another tab, on coming back.
    seen: Option<f64>,
}

impl Job {
    fn new(kind: Kind, name: String, command: Option<u32>, now: f64) -> Job {
        Job {
            kind,
            name,
            command,
            seed: (now * 1000.0) as u64 as u32 ^ command.unwrap_or(7).rotate_left(9),
            t0: now,
            since: None,
            reading: Reading::default(),
            part: None,
            seen: 0.0,
            part_at: now,
            from: (now, 0.0),
            left: None,
            fresh: true,
            read_at: -9.0,
            drawn: -9.0,
            hidden: false,
            alpha: 1.0,
            end: None,
        }
    }

    pub fn running(&self) -> bool {
        self.end.is_none()
    }

    /// It has been running long enough to show something.
    pub fn shown(&self) -> bool {
        self.since.is_some()
    }

    fn bad(&self) -> bool {
        self.end.as_ref().is_some_and(|e| e.code.is_some_and(|c| c != 0))
    }

    /// The last thing known.
    fn take(&mut self, r: Reading, now: f64) {
        match r.part {
            Some(k) => {
                // A new step starts again from zero.
                if self.part.is_none_or(|old| k < old - 0.02) {
                    self.from = (now, k);
                    self.left = None;
                }
                (self.part, self.part_at) = (Some(k), now);
                self.reading = r;
            }
            None if r.asks => self.reading = r,
            None => {
                self.reading.asks = false;
                if now - self.part_at > STALE {
                    (self.part, self.reading, self.left) = (None, r, None);
                }
            }
        }
        // What is left: what the program says, or what is left of this step.
        // With several parts, the program talks about the one it is on and not about the whole.
        self.left = match (self.reading.left.filter(|_| self.reading.count.is_none()), self.part) {
            (Some(s), _) => Some(s as f32),
            (None, Some(k)) => {
                let (t, done) = ((now - self.from.0) as f32, k - self.from.1);
                (t > 5.0 && done > 0.05).then(|| {
                    let new = t / done * (1.0 - k);
                    self.left.map_or(new, |old| lerp(old, new, 0.25))
                })
            }
            _ => None,
        };
    }

    /// What the tab's ring says.
    fn ring(&self) -> Option<Progress> {
        if self.end.is_some() || self.since.is_none() {
            return None;
        }
        let k = self.part.map(|k| (k * 100.0).min(99.0) as u8);
        Some(match k {
            _ if self.reading.asks => Progress::Paused(k.unwrap_or(0)),
            Some(k) => Progress::Percent(k),
            None => Progress::Busy,
        })
    }

    /// The bottom row: on the left how much is done, on the right how much is left.
    fn footer(&self, now: f64) -> (String, String) {
        if let Some(e) = &self.end {
            let took = duration(e.took);
            return match e.code {
                Some(c) if c != 0 => (trf!("Error {}, after {}", c, took), String::new()),
                _ => (trf!("Took {}", took), String::new()),
            };
        }
        if self.reading.asks {
            return (tr("Waiting for your answer").into(), String::new());
        }
        let left = self.left.map(|s| {
            // Rounded: so it doesn't change all the time.
            let step = if s < 60.0 {
                1.0
            } else if s < 600.0 {
                10.0
            } else {
                60.0
            };
            Duration::from_secs(((s / step).round() * step).max(1.0) as u64)
        });
        // Under 10 seconds it has no decimals.
        let short = |d: Duration| if d.as_secs() < 60 { trf!("{} s", d.as_secs()) } else { duration(d) };
        let right = [self.reading.speed.as_deref().map(i18n::decimal), left.map(|d| trf!("{} left", short(d)))];
        let right = right.into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
        let count = self.reading.count.map(|(a, b)| trf!("{} of {}", a, b));
        let left = match (self.part, count) {
            (Some(k), None) => i18n::percent((k * 100.0).floor().min(99.0)),
            (Some(k), Some(c)) => format!("{}  ·  {c}", i18n::percent((k * 100.0).floor().min(99.0))),
            (None, Some(c)) => c,
            (None, None) => trf!("{} so far", short(Duration::from_secs_f64((now - self.t0).max(1.0)))),
        };
        (left, right)
    }
}

impl App {
    /// A command started: is it one of those that take a while?
    pub(super) fn job_started(&mut self, id: PaneId, n: u32, line: &str) {
        let found = if self.cfg.work.card { job::recognize(line) } else { None };
        if let Some(p) = self.panes.get_mut(&id) {
            p.job = found.map(|(kind, name)| Box::new(Job::new(kind, name, Some(n), self.now)));
            self.dirty.over = true;
        }
    }

    pub(super) fn job_done(&mut self, id: PaneId, n: u32) {
        let now = self.now;
        let Some(p) = self.panes.get_mut(&id) else { return };
        let Some(j) = &mut p.job else { return };
        if j.command.is_some_and(|c| c != n) || j.end.is_some() {
            return;
        }
        self.dirty.over = true;
        let c = p.term.command(n);
        // (In another tab it may not have been drawn for a while: the terminal kept the time.)
        let took = c.and_then(|c| c.took).unwrap_or_default().max(Duration::from_secs_f64((now - j.t0).max(0.0)));
        let code = c.and_then(|c| c.exit);
        // The user cut it short, or it never got to show.
        if j.since.is_none() || j.hidden || matches!(code, Some(130 | 143)) {
            p.job = None;
            return;
        }
        j.end = Some(End { code, took, seen: None });
        j.reading = Reading::default();
        if code.is_none_or(|c| c == 0) {
            j.part = Some(1.0);
            self.celebrate(id);
        }
    }

    /// The program said how far along it is (or that it no longer says).
    pub(super) fn job_told(&mut self, id: PaneId, v: Option<Progress>) {
        let now = self.now;
        let Some(p) = self.panes.get_mut(&id).filter(|_| self.cfg.work.card) else { return };
        match (&mut p.job, v) {
            (Some(j), _) if j.end.is_none() => {
                j.fresh = true;
                // It was only that: it is over, even if the program goes on.
                if v.is_none() && j.command.is_none() {
                    let shown = j.since.is_some() && !j.hidden;
                    j.end = shown.then(|| End {
                        code: None,
                        took: Duration::from_secs_f64((now - j.t0).max(0.0)),
                        seen: None,
                    });
                    j.part = Some(1.0);
                    if !shown {
                        p.job = None;
                    }
                }
            }
            (_, Some(_)) => {
                let running = match p.term.shell {
                    Shell::Running(n) => p.term.command(n).map(|c| c.text.as_str()),
                    _ => None,
                };
                let name = running.and_then(|t| t.split_whitespace().next()).map(|w| w.rsplit('/').next().unwrap_or(w));
                let name = name.unwrap_or(&p.proc.name).to_string();
                p.job = Some(Box::new(Job::new(Kind::Other, name, None, now)));
            }
            _ => {}
        }
    }

    /// Reads how far along they are and advances them by one frame.
    pub(super) fn jobs(&mut self, dt: f32) {
        let now = self.now;
        let anim = self.cfg.general.animations;
        let visible = self.visible();
        let ids: Vec<PaneId> = self.panes.values().filter(|p| p.job.is_some()).map(|p| p.id).collect();
        for id in ids {
            let place = self.card_place(id);
            let over = place.is_some_and(|r| self.ui.pos.is_some_and(|(x, y)| r.contains(x, y)))
                && self.hover_spot != Some(Spot::HideJob(id));
            let Some(p) = self.panes.get_mut(&id) else { continue };
            let Some(j) = &mut p.job else { continue };
            if !self.cfg.work.card {
                (p.job, self.dirty.over, self.dirty.bar) = (None, true, true);
                continue;
            }
            let before = (j.ring(), j.since.is_some());
            if j.end.is_none() && !p.term.in_alt() && now - j.t0 >= WAIT * 0.5 {
                j.since = j.since.or((now - j.t0 >= WAIT).then_some(now));
                if j.fresh && now - j.read_at >= READ {
                    (j.fresh, j.read_at) = (false, now);
                    let from = j.command.and_then(|n| p.term.command_lines(n)).map_or(0, |(_, out, _)| out);
                    // For an unknown program, only what it reports counts.
                    let mut r = Reading::default();
                    if j.command.is_some() {
                        let (a, b) = (p.term.grid.top(), p.term.grid.top() + p.term.rows() - 1);
                        let text = p.term.text(from.max(a), 0, b, p.term.cols());
                        r = job::read(&text.lines().map(str::to_string).collect::<Vec<_>>());
                    }
                    // What it reports outranks what is read; the speed and the rest are added.
                    if let Some(Progress::Percent(k) | Progress::Paused(k) | Progress::Error(k)) = p.term.progress {
                        r.part = Some(f32::from(k) / 100.0);
                    }
                    j.take(r, now);
                }
            }
            if before != (j.ring(), j.since.is_some()) {
                (self.dirty.bar, self.dirty.over) = (true, true);
            }
            if !visible.contains(&id) || place.is_none() && j.end.is_none() {
                continue;
            }
            if let Some(e) = &mut j.end {
                let t = now - *e.seen.get_or_insert(now);
                let bad = e.code.is_some_and(|c| c != 0);
                if t > if bad { STAY_BAD } else { STAY } || place.is_none() {
                    (p.job, self.dirty.over) = (None, true);
                    continue;
                }
            }
            if now - j.drawn < FRAME * 0.8 {
                continue;
            }
            let to = if over { VEIL } else { 1.0 };
            let goal = j.part.map_or_else(|| Scene::sway((now - j.t0) as f32), |k| k.min(1.0));
            let ease = |v: f32, to: f32, speed: f32| {
                if anim && (to - v).abs() > 0.001 { lerp(v, to, 1.0 - (-dt.max(0.016) * speed).exp()) } else { to }
            };
            let old = (j.alpha, j.seen);
            let hurry = if j.end.is_some() { 12.0 } else { 5.0 };
            (j.alpha, j.seen) = (ease(j.alpha, to, 14.0), ease(j.seen, goal, hurry));
            if anim || old != (j.alpha, j.seen) || now - j.drawn > 0.5 {
                j.drawn = now;
                self.dirty.over = true;
            }
        }
    }

    pub(super) fn jobs_next(&self, now: f64) -> Option<f64> {
        let mut at: Option<f64> = None;
        let mut sooner = |t: f64| at = Some(at.map_or(t, |a: f64| a.min(t)));
        let visible = self.visible();
        for p in self.panes.values() {
            let Some(j) = &p.job else { continue };
            let (shown, anim) = (visible.contains(&p.id), self.cfg.general.animations);
            if j.end.is_none() && !p.term.in_alt() {
                if j.since.is_none() {
                    sooner(j.t0 + WAIT);
                }
                if j.fresh {
                    // In another tab, only for the ring: less urgent.
                    sooner((j.read_at + if shown { READ } else { 0.5 }).max(j.t0 + WAIT * 0.5));
                }
            }
            let end = j.end.as_ref().map(|e| e.seen.unwrap_or(now) + if j.bad() { STAY_BAD } else { STAY });
            if !shown || j.since.is_none() || j.hidden || self.card_place(p.id).is_none() {
                if shown && let Some(t) = end {
                    sooner(t);
                }
                continue;
            }
            if let Some(t) = end {
                sooner(t + 0.001);
            }
            // Without animations, the elapsed time updates once per second.
            sooner(j.drawn + if anim { FRAME } else { 1.0 });
            let over = self.ui.pos.zip(self.card_place(p.id)).is_some_and(|((x, y), r)| r.contains(x, y))
                && self.hover_spot != Some(Spot::HideJob(p.id));
            if !anim && over == (j.alpha > 0.5) {
                sooner(now);
            }
        }
        at.map(|t| t.max(now))
    }

    /// What the tab shows: what the program said, or what was read.
    pub(super) fn pane_progress(&self, p: &Pane) -> Option<Progress> {
        p.term.progress.or_else(|| p.job.as_ref().and_then(|j| j.ring()))
    }

    /// Where a pane's card goes, if it is visible.
    pub(super) fn card_place(&self, id: PaneId) -> Option<Rect> {
        let p = self.panes.get(&id)?;
        p.job.as_ref().filter(|j| j.since.is_some() && !j.hidden && !p.term.in_alt())?;
        let r = p.rect;
        if r.w < 250.0 || r.h < H + 50.0 {
            return None;
        }
        let w = W.min(r.w - 28.0);
        // Room for whatever is already in that corner.
        let mut top = 10.0;
        if p.term.view > 0 && self.cfg.commands.sticky {
            top += (self.font.m.h as f32 / self.scale + 10.0).max(28.0);
        }
        if self.find.as_ref().is_some_and(|f| f.pane == id) {
            top = top.max(56.0);
        }
        let low = if p.term.view > 0 { 54.0 } else { 12.0 };
        let (x, y) = match self.cfg.work.at {
            WorkAt::Right => (r.right() - w - 16.0, r.y + top),
            WorkAt::Center => (r.cx() - w * 0.5, r.y + top),
            WorkAt::Text => return None,
            WorkAt::Low => (r.right() - w - 16.0, r.bottom() - H - low),
        };
        Some(Rect::new(x.round(), y.round(), w.round(), H))
    }

    pub(super) fn paint_job(&mut self, p: &mut Painter, id: PaneId) {
        let Some(place) = self.card_place(id) else { return };
        let (Some(pane), pal) = (self.panes.get(&id), &self.pal) else { return };
        let Some(j) = &pane.job else { return };
        let (now, anim) = (self.now, self.cfg.general.animations);
        // It comes in from its edge, and when finished it leaves through the same side.
        let from = if self.cfg.work.at == WorkAt::Low { 14.0 } else { -14.0 };
        let age = |t0: f64| if anim { clamp01(((now - t0) / FADE) as f32) } else { 1.0 };
        let ended = j.end.as_ref().map(|e| (now - e.seen.unwrap_or(now)) as f32);
        let stay = if j.bad() { STAY_BAD } else { STAY } as f32;
        let out = ended.map_or(1.0, |t| if anim { clamp01((stay - t) / FADE as f32) } else { 1.0 });
        let show = ease_out_cubic(age(j.since.unwrap_or(now))).min(out);
        let r = place.translate(0.0, (1.0 - show) * from);
        let base = if pal.dark { Rgba::rgb8(0x27, 0x28, 0x2e) } else { Rgba::rgb8(0xfb, 0xfb, 0xfd) };
        let good = ended.is_some() && !j.bad();
        let accent = if j.bad() {
            pal.bad
        } else if j.reading.asks {
            pal.warn
        } else {
            pal.accent
        };
        p.alpha = show * j.alpha;
        panel(p, pal, r, 14.0);
        let ink = pal.fg;
        // In the middle, the animation.
        let band = Rect::new(r.x + 12.0, r.y + 37.0, r.w - 24.0, 38.0);
        let scene = Scene {
            part: j.part.map(|_| j.seen),
            k: j.seen,
            t: if anim { (now - j.t0) as f32 } else { 2.0 },
            accent,
            fg: ink,
            dark: pal.dark,
        };
        effects::draw(p, effects::pick(self.cfg.work.effect, j.seed), band, 9.0, &scene, self.scale);
        // The confetti, behind what has to be read.
        let party = ended.filter(|t| good && anim && self.cfg.work.finish == Finish::Confetti && *t < PARTY);
        let area = Rect::new(r.x - 60.0, r.y - 40.0, r.w + 120.0, r.h + 170.0).intersect(&pane.rect);
        if let (Some(t), Some(area)) = (party, area) {
            p.set_clip(Some(area));
            p.alpha = 1.0;
            effects::confetti(p, r, t, j.seed);
            p.alpha = show * j.alpha;
            p.set_clip(Some(self.chrome.window(self.size.0, self.size.1).inset(1.0)));
            self.over.push(area);
        }
        // At the top: what it is doing and with which program.
        let icon = Rect::new(r.x + 13.0, r.y + 11.0, 18.0, 18.0);
        match ended.filter(|_| good && self.cfg.work.finish != Finish::None) {
            Some(t) => effects::check(p, (icon.cx(), icon.cy()), 9.0, if anim { t } else { 9.0 }, pal.good),
            None => {
                let g = if j.bad() { "warning" } else { j.kind.glyph() };
                p.glyph(g, icon, crate::theme::readable(accent, base, 3.0));
            }
        }
        let title = if j.bad() {
            tr("It did not finish well")
        } else if good {
            j.kind.done()
        } else {
            j.kind.label()
        };
        let row = Rect::new(r.x + 38.0, r.y + 10.0, r.w - 38.0 - 38.0, 20.0);
        let title = p.ellipsize(title, 13.5, Weight::Bold, row.w);
        p.text_in(&title, row, 13.5, Weight::Bold, ink, HAlign::Left);
        let tw = p.measure(&title, 13.5, Weight::Bold) + 8.0;
        if row.w - tw > 24.0 {
            let name = p.ellipsize(&j.name, 12.5, Weight::Regular, row.w - tw);
            let at = Rect::new(row.x + tw, row.y, row.w - tw, row.h);
            p.text_in(&name, at, 12.5, Weight::Regular, pal.fg_dim, HAlign::Left);
        }
        // At the bottom: how much is done and how much is left.
        let foot = Rect::new(r.x + 13.0, band.bottom() + 6.0, r.w - 26.0, 18.0);
        let (left, right) = j.footer(now);
        let right = p.ellipsize(&right, 12.0, Weight::Regular, foot.w * 0.72);
        let rw = p.measure(&right, 12.0, Weight::Regular);
        let left = p.ellipsize(&left, 12.5, Weight::Bold, foot.w - rw - 8.0);
        let strong = if accent == pal.accent { ink } else { crate::theme::readable(accent, base, 4.5) };
        p.text_in(&left, foot, 12.5, Weight::Bold, strong, HAlign::Left);
        p.text_in(&right, foot, 12.0, Weight::Regular, pal.fg_dim, HAlign::Right);
        self.over.push(r.inset(-HALO));
        // The close button is always visible: it is the only thing that can be clicked.
        let close = Rect::new(r.right() - 33.0, r.y + 7.0, 26.0, 26.0);
        p.alpha = show * j.alpha.max(0.75);
        self.round_button(p, close, "close", Spot::HideJob(id), 0.52, 0.6);
        p.alpha = 1.0;
        self.buttons.push((close, Spot::HideJob(id)));
    }

    /// The card at `t` seconds into a made-up update, for the previews.
    pub(super) fn show_job(&mut self, now: f64, t: f32) {
        if self.cfg.work.at == WorkAt::Text {
            return self.show_live(now, t);
        }
        const RUN: f32 = 5.0;
        const TOOK: f32 = 48.0;
        let t = t % (RUN + STAY as f32);
        let k = clamp01(t / RUN);
        let mut j = Job::new(Kind::Update, "dnf".into(), Some(0), now - f64::from(t));
        (j.since, j.fresh, j.drawn, j.seed) = (Some(j.t0), false, now, 5);
        (j.part, j.seen, j.left) = (Some(k), k, Some((1.0 - k) * TOOK));
        j.reading.speed = Some("24.6 MB/s".into());
        j.reading.count = Some(((k * 12.0) as u32 + 1, 12));
        if t > RUN {
            let seen = Some(now - f64::from(t - RUN));
            j.end = Some(End { code: Some(0), took: Duration::from_secs_f32(TOOK), seen });
        }
        if let Some(p) = self.current_mut() {
            p.job = Some(Box::new(j));
        }
        self.dirty.over = true;
    }

    pub(super) fn hide_job(&mut self, id: PaneId) {
        if let Some(p) = self.panes.get_mut(&id)
            && let Some(j) = &mut p.job
        {
            j.hidden = true;
            if j.end.is_some() {
                p.job = None;
            }
            self.dirty.over = true;
        }
    }
}
