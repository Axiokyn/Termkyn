//! The drawings in the settings: next to each option, in small, what it does. Where possible it
//! is the real terminal with that option set (`app::demo`); what happens outside the window
//! goes in diagrams, with what changes in color. Each one is made only once and kept.

use crate::anim::smoothstep;
use crate::app::demo::{self, Shot};
use crate::chrome::{ButtonStyle, Chrome};
use crate::color::Rgba;
use crate::config::*;
use crate::effects::{self, Scene};
use crate::geom::Rect;
use crate::gfx::{HAlign, Painter, Res, arc_path, rrect_path};
use crate::text::{Fonts, Weight};
use crate::theme::{self, Palette, SystemLook};
use crate::ui::Input;
use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};
use tiny_skia::{Mask, PathBuilder, Pixmap, Transform};

/// What is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Art {
    /// The real terminal, in a given situation.
    Shot(Shot),
    Part(Part),
    /// The buttons of a window.
    Buttons,
    /// A greeting in each language.
    Language,
    /// Controls with the accent color.
    Accent,
    /// A few letters in that font.
    Font,
    Glyph(&'static str),
}

/// A diagram that explains a single option.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// Light, dark or half of each.
    Mode,
    SystemAccent,
    Motion,
    Opacity,
    Blur,
    Padding,
    Trail,
    History,
    Wheel,
    SmartCopy,
    HideMouse,
    /// Tab writes what is suggested.
    TabKey,
    Blocks,
    Notify,
    Delay,
    OpenIn,
    Restore,
    DropEdge,
    DropWidth,
    DropHeight,
    DropHide,
    /// The animation of a job, and how it ends.
    Effect,
    Finish,
    /// In which tabs the welcome appears, and the meters that keep running.
    GreetIn,
    Live,
    /// Something the start of each line can have.
    Prompt(Bit),
    /// The color of one of the parts, and its icon.
    PromptColor(&'static str),
    /// The color of the window, with a menu open.
    Tone,
    /// One of your own text colors (its place in `OwnColors::inks`).
    Ink(u8),
}

/// What can be chosen of the start of each line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bit {
    User,
    Git,
    Clock,
    /// Typing goes on the row below.
    Below,
    /// An empty row between commands.
    Gap,
}

/// The drawings that move start by showing the option as it is, and then come and go: 1 and 0 by
/// turns, every `every` seconds, without jumping from one to the other.
pub fn turns(t: f32, every: f32) -> f32 {
    let k = smoothstep(((t % every) / 0.3).min(1.0));
    match (t / every) as u32 {
        0 => 1.0,
        n if n % 2 == 0 => k,
        _ => 1.0 - k,
    }
}

impl Art {
    /// Does it move while the pointer is over it?
    pub fn animated(self) -> bool {
        match self {
            // These are only a look: there is nothing to see happen.
            Art::Shot(s) => !matches!(s, Shot::Window | Shot::Colors | Shot::Bold | Shot::Cursor | Shot::Prompt),
            Art::Part(p) => !matches!(p, Part::Mode | Part::Tone | Part::PromptColor(_) | Part::Ink(_)),
            Art::Accent => true,
            Art::Buttons | Art::Language | Art::Font | Art::Glyph(_) => false,
        }
    }

    /// What the option looks like `t` seconds after the pointer lands on it: it starts as it is and
    /// goes through every value it can have.
    fn sweep(self, label: &str, c: &mut Config, t: f32) {
        let wave = |k0: f32| 0.5 - 0.5 * ((1.0 - 2.0 * k0.clamp(0.0, 1.0)).acos() + t * 1.9).cos();
        let on = (t / 1.1) as u32 % 2 == 0;
        let slide = match (self, label) {
            (Art::Shot(Shot::Letters), _) => Some((&mut c.text.size, 8.0, 22.0)),
            (Art::Shot(Shot::Lines), _) => Some((&mut c.text.line_height, 0.9, 1.7)),
            (Art::Shot(Shot::Shadow), _) => Some((&mut c.look.shadow, 0.0, 1.0)),
            (Art::Shot(Shot::Corner), "Window border") => Some((&mut c.look.border_opacity, 0.0, 1.0)),
            (Art::Shot(Shot::Thickness), _) => Some((&mut c.text.cursor_width, 1.0, 8.0)),
            (Art::Shot(Shot::GhostFaint), _) => Some((&mut c.typing.strength, 0.2, 0.9)),
            (Art::Part(Part::Opacity), _) => Some((&mut c.look.bg_opacity, 0.2, 1.0)),
            (Art::Part(Part::Padding), _) => Some((&mut c.look.padding, 4.0, 40.0)),
            (Art::Part(Part::DropWidth), _) => Some((&mut c.dropdown.width, 0.3, 1.0)),
            (Art::Part(Part::DropHeight), _) => Some((&mut c.dropdown.height, 0.2, 1.0)),
            _ => None,
        };
        if let Some((v, lo, hi)) = slide {
            *v = lo + (hi - lo) * wave((*v - lo) / (hi - lo));
            return;
        }
        match (self, label) {
            (Art::Shot(Shot::Corner), "Border in the accent color") => c.look.border_accent = on,
            (Art::Shot(Shot::Ligatures), _) => c.text.ligatures = on,
            (Art::Shot(Shot::AccentCursor), _) => c.text.cursor_accent = on,
            (Art::Shot(Shot::Faint), _) => c.look.readable = on,
            (Art::Part(Part::Blur), _) => c.look.blur = on,
            _ => {}
        }
    }
}

/// What is asked of [`Thumbs::get`].
pub struct Ask<'a> {
    /// Name of the option (together with the drawing and the size it makes up the key).
    pub label: &'a str,
    pub option: usize,
    pub art: Art,
    pub size: (f32, f32),
    /// Seconds since the pointer landed on it (`None` = still).
    pub play: Option<f32>,
    /// It is the option being changed: it is drawn right away.
    pub urgent: bool,
    /// It is in view, not just about to be.
    pub seen: bool,
}

/// The option number of a page's big preview.
pub const STAGE: usize = 99;

/// The drawings already made. The still ones are made all together between one frame and the next
/// (see [`Thumbs::make`]); the ones that move, right when they are asked for.
pub struct Thumbs {
    map: HashMap<u64, Thumb>,
    rev: u64,
    seen: Option<(Config, SystemLook, f32)>,
    /// The ones that were asked for and are not there yet.
    jobs: Vec<Job>,
    /// How long a frame waits for the ones in view.
    pub patience: Duration,
    /// A control is being dragged: only what is urgent is redone.
    pub paused: bool,
    /// When off, their places stay empty (to test the controls quickly).
    pub on: bool,
    /// The big previews do not move on their own (for the tests).
    pub still: bool,
    /// The big preview that is running.
    reel: RefCell<Option<demo::Reel>>,
    /// Likewise, the small one with the pointer over it.
    mini: RefCell<Option<demo::Reel>>,
    /// The wallpaper of the big one: painting it again for each frame cost more than the preview.
    wall: Wall,
    /// Everything that was drawn: for which option and how it turned out.
    #[cfg(test)]
    pub log: Vec<(String, usize, Rc<Pixmap>)>,
    /// Likewise, the ones that move with the pointer over them.
    #[cfg(test)]
    pub played: Vec<(String, usize, Rc<Pixmap>)>,
}

struct Thumb {
    pix: Rc<Pixmap>,
    rev: u64,
    /// The instant it shows, if it was moving.
    at: Option<f32>,
}

/// A still drawing to be made.
struct Job {
    key: u64,
    #[cfg(test)]
    label: String,
    #[cfg(test)]
    option: usize,
    art: Art,
    cfg: Config,
    size: (f32, f32),
    seen: bool,
}

/// How long a frame can wait for the drawings in view, and for the ones about to come into view.
const IN_VIEW: Duration = Duration::from_millis(60);
const AHEAD: Duration = Duration::from_millis(3);
/// How many are made at the same time, at most.
const HANDS: usize = 8;

impl Default for Thumbs {
    fn default() -> Self {
        Thumbs {
            map: HashMap::new(),
            rev: 0,
            seen: None,
            jobs: Vec::new(),
            patience: IN_VIEW,
            paused: false,
            on: true,
            still: false,
            reel: RefCell::new(None),
            mini: RefCell::new(None),
            wall: RefCell::new(None),
            #[cfg(test)]
            log: Vec::new(),
            #[cfg(test)]
            played: Vec::new(),
        }
    }
}

impl Thumbs {
    /// Starts a frame with this configuration.
    pub fn begin(&mut self, cfg: &Config, sys: &SystemLook, scale: f32) {
        self.jobs.clear();
        // The shortcuts do not show in the drawings.
        let same = |(c, s, k): &(Config, SystemLook, f32)| {
            let mut c = c.clone();
            c.keys.clone_from(&cfg.keys);
            c == *cfg && s == sys && *k == scale
        };
        if !self.seen.as_ref().is_some_and(same) {
            self.rev += 1;
            self.seen = Some((cfg.clone(), sys.clone(), scale));
        }
    }

    /// Drops the drawings (when changing section).
    pub fn clear(&mut self) {
        self.map.clear();
        self.jobs.clear();
        self.reel.take();
        self.mini.take();
        self.wall.take();
    }

    /// Changes when something that is drawn changes.
    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// They have to be made again: the machine's data arrived.
    pub fn renew(&mut self) {
        self.seen = None;
    }

    /// Some are still to be made.
    pub fn waiting(&self) -> bool {
        !self.jobs.is_empty()
    }

    /// The drawing of an option, or the one there was if it has to be made. `set` applies the option
    /// to the configuration being drawn.
    pub fn get(&mut self, res: &mut Res, ask: &Ask, set: impl FnOnce(&mut Config)) -> Option<Rc<Pixmap>> {
        if !self.on {
            return None;
        }
        let (cfg, sys, scale) = self.seen.as_ref()?;
        let mut h = DefaultHasher::new();
        (ask.label, ask.option, ask.art, ask.size.0.to_bits(), ask.size.1.to_bits()).hash(&mut h);
        let key = h.finish();
        let old = self.map.get(&key);
        let play = ask.play.filter(|_| ask.art.animated());
        if let Some(t) = old
            && t.rev == self.rev
            && t.at == play
        {
            return Some(t.pix.clone());
        }
        let now = play.is_some() || ask.urgent;
        if !now && self.paused {
            return old.map(|t| t.pix.clone());
        }
        let mut cfg = cfg.clone();
        set(&mut cfg);
        if !now {
            self.jobs.push(Job {
                key,
                #[cfg(test)]
                label: ask.label.to_string(),
                #[cfg(test)]
                option: ask.option,
                art: ask.art,
                cfg,
                size: ask.size,
                seen: ask.seen,
            });
            return old.map(|t| t.pix.clone());
        }
        if let Some(t) = play {
            ask.art.sweep(ask.label, &mut cfg, t);
        }
        // The one that was running is dropped when this one goes still.
        if ask.option == STAGE && play.is_none() {
            self.reel.take();
            self.wall.take();
        }
        let big = ask.option == STAGE;
        let env = Env {
            cfg: &cfg,
            sys,
            reel: match ask.art {
                _ if big => Some((&self.reel, self.rev)),
                // (Each option has its own configuration.)
                Art::Shot(Shot::Hello | Shot::Work) if play.is_some() => Some((&self.mini, self.rev ^ key)),
                _ => None,
            },
            wall: (big && play.is_some()).then_some(&self.wall),
        };
        let pix = Rc::new(draw(res, ask.art, &env, ask.size, *scale, play)?);
        #[cfg(test)]
        {
            let made = (ask.label.to_string(), ask.option, pix.clone());
            if play.is_none() { self.log.push(made) } else { self.played.push(made) }
        }
        self.map.insert(key, Thumb { pix: pix.clone(), rev: self.rev, at: play });
        Some(pix)
    }

    /// Makes the still drawings that were asked for, several at a time and first the ones in view.
    /// The ones that do not fit in the time stay for later. Returns whether any in view was made.
    pub fn make(&mut self, fonts: &Fonts) -> bool {
        let Some((_, sys, scale)) = self.seen.as_ref().filter(|_| !self.jobs.is_empty()) else { return false };
        self.jobs.sort_by_key(|j| !j.seen);
        let (jobs, next, t0, lang) = (&self.jobs, AtomicUsize::new(0), Instant::now(), crate::i18n::current());
        let patience = self.patience;
        let work = || {
            let (mut res, mut out) = (Res::new(fonts.clone()), Vec::new());
            loop {
                let i = next.fetch_add(1, Relaxed);
                let Some(j) = jobs.get(i) else { break };
                // The first one always gets made: that way it always ends.
                if i > 0 && t0.elapsed() > if j.seen { patience } else { AHEAD } {
                    break;
                }
                let env = Env { cfg: &j.cfg, sys, reel: None, wall: None };
                out.push((i, draw(&mut res, j.art, &env, j.size, *scale, None)));
            }
            out
        };
        let hands = std::thread::available_parallelism().map_or(1, usize::from).min(HANDS).min(jobs.len());
        let made = std::thread::scope(|s| {
            let others: Vec<_> = (1..hands)
                .filter_map(|_| std::thread::Builder::new().spawn_scoped(s, || crate::i18n::in_lang(lang, work)).ok())
                .collect();
            let mut all = work();
            others.into_iter().filter_map(|h| h.join().ok()).for_each(|v| all.extend(v));
            all
        });
        let (mut left, mut any) = (vec![true; self.jobs.len()], false);
        for (i, pix) in made {
            let j = &self.jobs[i];
            (left[i], any) = (false, any || j.seen);
            let Some(pix) = pix.map(Rc::new) else { continue };
            #[cfg(test)]
            self.log.push((j.label.clone(), j.option, pix.clone()));
            self.map.insert(j.key, Thumb { pix, rev: self.rev, at: None });
        }
        let mut left = left.into_iter();
        self.jobs.retain(|_| left.next().unwrap_or(false));
        any
    }
}

/// A wallpaper already painted: dark or light, and at which scale.
type Wall = RefCell<Option<(bool, f32, Pixmap)>>;

struct Env<'a> {
    cfg: &'a Config,
    sys: &'a SystemLook,
    /// Where a running preview is kept from one frame to the next, and with which version of the
    /// configuration.
    reel: Option<(&'a RefCell<Option<demo::Reel>>, u64)>,
    wall: Option<&'a Wall>,
}

impl Env<'_> {
    fn pal(&self) -> Palette {
        Palette::resolve(self.cfg, self.sys)
    }
}

struct Canvas<'a> {
    pm: Pixmap,
    w: f32,
    h: f32,
    scale: f32,
    res: &'a mut Res,
}

impl Canvas<'_> {
    /// Paints with the content shrunk `zoom` times.
    fn at<T>(&mut self, zoom: f32, f: impl FnOnce(&mut Painter) -> T) -> T {
        let mut p = Painter::new(self.pm.as_mut(), self.scale * zoom, self.res);
        f(&mut p)
    }
}

/// Corner rounding of the thumbnails.
pub const THUMB_RADIUS: f32 = 7.0;

fn draw(res: &mut Res, art: Art, env: &Env, (w, h): (f32, f32), scale: f32, play: Option<f32>) -> Option<Pixmap> {
    let (pw, ph) = ((w * scale).round().max(1.0) as u32, (h * scale).round().max(1.0) as u32);
    let pm = Pixmap::new(pw, ph)?;
    let mut c = Canvas { pm, w, h, scale, res };
    crate::ui::unrecorded(|| match art {
        Art::Shot(s) => shot(&mut c, s, env, play),
        Art::Part(p) => part(&mut c, p, env, play),
        Art::Buttons => buttons(&mut c, env),
        Art::Language => language(&mut c, env),
        Art::Accent => accent(&mut c, env, play),
        Art::Font => font(&mut c, env),
        Art::Glyph(g) => {
            let pal = env.pal();
            plain(&mut c, &pal);
            c.at(1.0, |p| p.glyph(g, icon(w, h), pal.accent_text(pal.panel)));
        }
    });
    let mut pm = c.pm;
    round(&mut pm, THUMB_RADIUS * scale)?;
    Some(pm)
}

/// Rounds the corners. Only they are touched: the rest is most of the drawing and stays the same.
fn round(pm: &mut Pixmap, radius: f32) -> Option<()> {
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    let side = 2 * (radius.ceil() as usize + 1);
    let (tw, th) = (side.min(w), side.min(h));
    // The four together, as if they were a drawing with nothing in between.
    let mut mask = Mask::new(tw as u32, th as u32)?;
    let path = rrect_path(Rect::new(0.0, 0.0, tw as f32, th as f32), radius)?;
    mask.fill_path(&path, tiny_skia::FillRule::Winding, true, Transform::identity());
    let mut tile = Pixmap::new(tw as u32, th as u32)?;
    let far = |i: usize, t: usize, all: usize| if i < t / 2 { i } else { all - t + i };
    for y in 0..th {
        for x in 0..tw {
            tile.pixels_mut()[y * tw + x] = pm.pixels()[far(y, th, h) * w + far(x, tw, w)];
        }
    }
    tile.apply_mask(&mask);
    for y in 0..th {
        for x in 0..tw {
            pm.pixels_mut()[far(y, th, h) * w + far(x, tw, w)] = tile.pixels()[y * tw + x];
        }
    }
    Some(())
}

/// Where the icon goes in the drawings that are only that.
fn icon(w: f32, h: f32) -> Rect {
    Rect::centered(w * 0.5, h * 0.5, h * 0.56, h * 0.56)
}

/// That icon on its way to `to`, its place in the drawing.
fn shrinking(w: f32, h: f32, to: Rect, k: f32) -> Rect {
    let (from, at) = (icon(w, h), |a: f32, b: f32| a + (b - a) * k);
    Rect::centered(at(from.cx(), to.cx()), at(from.cy(), to.cy()), at(from.w, to.w), at(from.h, to.h))
}

// ---------------------------------------------------------------- the real terminal

/// Pastes the drawn terminal over the background, and returns where the important part ended
/// up.
fn paste_shot(c: &mut Canvas, s: Shot, env: &Env, play: Option<f32>) -> (f32, f32) {
    let fonts = c.res.fonts.clone();
    let size = (c.w, c.h);
    let shot = match (env.reel, play) {
        (Some((kept, rev)), Some(t)) => {
            demo::reel(&mut kept.borrow_mut(), s, (env.cfg, rev), env.sys, &fonts, size, c.scale, t)
        }
        // The big one ends where it got to.
        (Some(_), None) if s == Shot::Work => demo::shot(Shot::Done, env.cfg, env.sys, &fonts, size, c.scale, None),
        _ => demo::shot(s, env.cfg, env.sys, &fonts, size, c.scale, play),
    };
    let Some((d, k)) = shot else { return (0.0, 0.0) };
    let z = c.scale * k;
    let (x, y) = ((-d.from.0 * z).round() as i32, (-d.from.1 * z).round() as i32);
    // Detached: in the middle.
    let (x, y) = if d.from.1 > 0.0 {
        (x, y)
    } else {
        ((c.pm.width() as i32 - d.pix.width() as i32) / 2, (c.pm.height() as i32 - d.pix.height() as i32) / 2)
    };
    crate::gfx::blit_over(&mut c.pm.as_mut(), &d.pix, x, y, 1.0);
    (d.spot.0 * k, d.spot.1 * k)
}

fn shot(c: &mut Canvas, s: Shot, env: &Env, play: Option<f32>) {
    let pal = env.pal();
    match env.wall {
        Some(kept) => {
            let old = kept.take().filter(|(dark, k, pm)| {
                (*dark, *k, pm.width(), pm.height()) == (pal.dark, c.scale, c.pm.width(), c.pm.height())
            });
            if let Some((.., pm)) = &old {
                c.pm.data_mut().copy_from_slice(pm.data());
            } else {
                backdrop(c, pal.dark);
            }
            kept.replace(Some(old.unwrap_or_else(|| (pal.dark, c.scale, c.pm.clone()))));
        }
        None => backdrop(c, pal.dark),
    }
    let at = paste_shot(c, s, env, play);
    let h = c.h;
    match s {
        // Copied once the selection is done.
        Shot::Selected if play.is_none_or(|t| demo::selecting(t) >= 1.0) => badge(c, "copy", &pal),
        Shot::Toolbar => c.at(1.0, |p| cursor(p, at.0, at.1, h / 60.0)),
        Shot::Scrollbar if env.cfg.r#use.scrollbar == SideBar::Auto => badge(c, "mouse", &pal),
        Shot::Blink => badge(c, "clock", &pal),
        _ => {}
    }
}

// ---------------------------------------------------------------- backgrounds and details

fn hex(v: u32) -> Rgba {
    Rgba::rgb8((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// The wallpaper of the drawings: hills with a sun, with hard edges so that the blur is
/// noticeable.
fn wallpaper(p: &mut Painter, r: Rect, dark: bool) {
    let (sky, sun, back, front) = if dark {
        ([0x2b3384, 0x7c4fc0, 0xe58aa6], 0xffc08a, 0x6a56c8, 0x3f6fc4)
    } else {
        ([0x7cc4f5, 0xb9dcf7, 0xfbe3cf], 0xffc46b, 0x7fb7a2, 0x4f9488)
    };
    if let (Some(path), Some(g)) =
        (rrect_path(r, 0.0), p.vgrad(r.y, r.bottom(), &[(0.0, hex(sky[0])), (0.55, hex(sky[1])), (1.0, hex(sky[2]))]))
    {
        p.fill_path_grad(&path, &g);
    }
    let u = r.h;
    p.fill_circle(r.x + r.w * 0.7, r.y + u * 0.46, u * 0.15, hex(sun));
    for (x0, top, c) in [(0.1, 0.62, back), (-0.25, 0.78, front)] {
        let mut pb = PathBuilder::new();
        pb.move_to(r.x, r.bottom());
        pb.line_to(r.x, r.y + u * (top + 0.06));
        let (x1, x2) = (r.x + r.w * (x0 + 0.3), r.x + r.w * (x0 + 0.75));
        pb.cubic_to(x1, r.y + u * (top - 0.16), x2, r.y + u * (top + 0.2), r.right(), r.y + u * (top - 0.04));
        pb.line_to(r.right(), r.bottom());
        pb.close();
        if let Some(path) = pb.finish() {
            p.fill_path(&path, hex(c));
        }
    }
}

fn backdrop(c: &mut Canvas, dark: bool) {
    let r = Rect::new(0.0, 0.0, c.w, c.h);
    c.at(1.0, |p| wallpaper(p, r, dark));
}

/// Plain background of the diagrams.
fn plain(c: &mut Canvas, pal: &Palette) {
    let (top, bottom) = if pal.dark { (hex(0x343642), hex(0x272831)) } else { (hex(0xe9ecf4), hex(0xd9dde8)) };
    let r = Rect::new(0.0, 0.0, c.w, c.h);
    c.at(1.0, |p| p.fill_rrect_vgrad(r, 0.0, top, bottom));
}

/// The mouse pointer with its tip at (`x`, `y`).
fn cursor(p: &mut Painter, x: f32, y: f32, k: f32) {
    let mut pb = PathBuilder::new();
    let pts = [(0.0, 0.0), (0.0, 11.0), (2.7, 8.6), (4.6, 12.6), (6.5, 11.7), (4.6, 7.9), (8.0, 7.6)];
    pb.move_to(x, y);
    for (dx, dy) in &pts[1..] {
        pb.line_to(x + dx * k, y + dy * k);
    }
    pb.close();
    if let Some(path) = pb.finish() {
        p.stroke_path_round(&path, 2.2 * k, hex(0x14141a));
        p.fill_path(&path, Rgba::WHITE);
    }
}

/// A little bubble with a glyph, at the bottom right.
fn badge(c: &mut Canvas, glyph: &str, pal: &Palette) {
    let s = (c.h * 0.38).clamp(13.0, 22.0);
    let q = Rect::new(c.w - s - 3.0, c.h - s - 3.0, s, s);
    c.at(1.0, |p| {
        p.fill_circle(q.cx(), q.cy(), s * 0.5 + 1.0, Rgba::BLACK.with_alpha(0.3));
        p.fill_circle(q.cx(), q.cy(), s * 0.5, pal.accent);
        p.glyph(glyph, Rect::centered(q.cx(), q.cy(), s * 0.62, s * 0.62), pal.on_accent);
    });
}

fn buttons(c: &mut Canvas, env: &Env) {
    let pal = env.pal();
    backdrop(c, pal.dark);
    let style = ButtonStyle::of(env.cfg.general.window_buttons);
    let chrome = Chrome { style, ..Chrome::default() };
    let zoom = c.w / 178.0;
    let (w, h) = (c.w / zoom, c.h / zoom);
    c.at(zoom, |p| {
        let win = Rect::new(12.0, 14.0, w - 24.0, h);
        p.shadow(win, 10.0, 9.0, Rgba::BLACK.with_alpha(0.4), 2.0);
        p.fill_rrect(win, 10.0, if pal.dark { hex(0x2c2e36) } else { hex(0xeeeef3) });
        chrome.paint_buttons(p, win, &pal, &Input::default());
        let y = win.y + crate::chrome::TOP_H;
        p.fill_rect(Rect::new(win.x, y, win.w, 1.0), pal.separator);
        p.glyph("chevron-right", Rect::new(win.x + 14.0, y + 10.0, 16.0, 16.0), pal.accent);
        p.fill_rrect(Rect::new(win.x + 34.0, y + 14.0, win.w * 0.4, 7.0), 3.5, pal.fg.with_alpha(0.2));
    });
}

/// A little bubble that says hello in that language; on automatic, the world.
fn language(c: &mut Canvas, env: &Env) {
    let pal = env.pal();
    plain(c, &pal);
    let (w, h) = (c.w, c.h);
    let hello = match env.cfg.general.language {
        Language::Auto => "",
        Language::Es => "¡Hola!",
        Language::En => "Hello!",
        Language::Pt => "Olá!",
        Language::Fr => "Bonjour !",
        Language::De => "Hallo!",
        Language::It => "Ciao!",
    };
    c.at(1.0, |p| {
        if hello.is_empty() {
            p.glyph("globe", Rect::centered(w * 0.5, h * 0.5, h * 0.62, h * 0.62), pal.accent);
            return;
        }
        let r = Rect::new(w * 0.12, h * 0.18, w * 0.76, h * 0.5);
        let mut pb = PathBuilder::new();
        pb.move_to(w * 0.26, r.bottom() - 1.0);
        pb.line_to(w * 0.24, h * 0.86);
        pb.line_to(w * 0.42, r.bottom() - 1.0);
        pb.close();
        if let Some(tail) = pb.finish() {
            p.fill_path(&tail, pal.accent);
        }
        p.fill_rrect(r, r.h * 0.34, pal.accent);
        let one = p.measure(hello, 10.0, Weight::Bold) / 10.0;
        let size = (h * 0.28).min(r.w * 0.84 / one);
        p.text_in(hello, r, size, Weight::Bold, pal.on_accent, HAlign::Center);
    });
}

fn accent(c: &mut Canvas, env: &Env, play: Option<f32>) {
    let pal = env.pal();
    plain(c, &pal);
    let (w, h) = (c.w, c.h);
    let (on, k) = play.map_or((1.0, 0.6), |t| (turns(t, 1.1), 0.6 + 0.3 * (t * 1.9).sin()));
    c.at(1.0, |p| {
        let u = h / 44.0;
        let tr = Rect::new(w * 0.14, h * 0.2, 22.0 * u, 12.0 * u);
        p.fill_rrect(tr, tr.h * 0.5, pal.fg.with_alpha(0.2));
        p.fill_rrect(tr, tr.h * 0.5, pal.accent.fade(on));
        p.fill_circle(tr.x + tr.h * 0.5 + (tr.w - tr.h) * on, tr.cy(), tr.h * 0.38, Rgba::WHITE);
        p.fill_circle(w * 0.74, tr.cy(), 7.0 * u, pal.accent);
        p.glyph("check", Rect::centered(w * 0.74, tr.cy(), 9.0 * u, 9.0 * u), pal.on_accent);
        let bar = Rect::new(w * 0.14, h * 0.7, w * 0.72, 3.0 * u);
        p.fill_rrect(bar, bar.h * 0.5, pal.fg.with_alpha(0.18));
        p.fill_rrect(Rect::new(bar.x, bar.y, bar.w * k, bar.h), bar.h * 0.5, pal.accent);
        p.fill_circle(bar.x + bar.w * k, bar.cy(), 4.5 * u, Rgba::WHITE);
        p.fill_circle(bar.x + bar.w * k, bar.cy(), 2.0 * u, pal.accent);
    });
}

/// Letters that are easy to mix up, in that font.
fn font(c: &mut Canvas, env: &Env) {
    let pal = env.pal();
    let bg = theme::background(env.cfg, env.sys);
    let (w, h) = (c.w, c.h);
    c.at(1.0, |p| p.fill_all(bg));
    let mut text = env.cfg.text.clone();
    (text.size, text.line_height, text.ligatures) = (12.0, 1.0, false);
    let size = h * 0.2;
    let mut f = crate::termfont::TermFont::new(&text, size, c.scale, None);
    let fg = if pal.dark { hex(0xe6e6ee) } else { hex(0x24252c) };
    for (y, line) in ["Aa Gg 0O", "{1lI} =>"].iter().enumerate() {
        let wide = line.chars().count() as f32 * f.m.w as f32;
        let x0 = ((w * c.scale - wide) * 0.5).max(2.0) as i32;
        let y0 = (h * c.scale * 0.5) as i32 + (y as i32 - 1) * f.m.h as i32;
        crate::view::plain_text(&mut c.pm, &mut f, line, (x0, y0), fg);
    }
}

// ---------------------------------------------------------------- diagrams

/// The colors of the diagrams: what changes goes in the accent color and the rest in gray.
struct Ink {
    paper: Rgba,
    edge: Rgba,
    ghost: Rgba,
    text: Rgba,
    mark: Rgba,
    fill: Rgba,
}

impl Ink {
    fn new(pal: &Palette) -> Ink {
        let paper = if pal.dark { hex(0x15161c) } else { Rgba::WHITE };
        let mark = pal.accent_text(paper);
        Ink {
            paper,
            edge: if pal.dark { Rgba::WHITE.with_alpha(0.16) } else { Rgba::BLACK.with_alpha(0.14) },
            ghost: if pal.dark { hex(0x6d7286) } else { hex(0xa9afc0) },
            text: pal.fg,
            mark,
            fill: mark.with_alpha(0.42),
        }
    }

    fn card(&self, p: &mut Painter, r: Rect, rad: f32) {
        p.fill_rrect(r, rad, self.paper);
        p.stroke_rrect(r, rad, 1.0, self.edge);
    }

    /// A row of text, as a little bar.
    fn line(&self, p: &mut Painter, x: f32, y: f32, w: f32, u: f32, c: Rgba) {
        p.fill_rrect(Rect::new(x, y, w, 3.2 * u), 1.6 * u, c);
    }
}

/// A double-headed arrow, horizontal or vertical.
fn arrow(p: &mut Painter, flat: bool, (a, b): (f32, f32), c: f32, u: f32, ink: Rgba) {
    let tip = 4.0 * u;
    let at = |l: f32, v: f32| if flat { (l, v) } else { (v, l) };
    for (end, dir) in [(a, -1.0), (b, 1.0)] {
        let mut pb = PathBuilder::new();
        for (i, (dl, dv)) in [(0.0, 0.0), (-tip * dir, -tip * 0.72), (-tip * dir, tip * 0.72)].iter().enumerate() {
            let (x, y) = at(end + dl, c + dv);
            if i == 0 { pb.move_to(x, y) } else { pb.line_to(x, y) }
        }
        pb.close();
        if let Some(path) = pb.finish() {
            p.fill_path(&path, ink);
        }
    }
    let ((x0, y0), (x1, y1)) = (at(a + tip * 0.8, c), at(b - tip * 0.8, c));
    p.line(x0, y0, x1, y1, 1.6 * u, ink);
}

fn key_cap(p: &mut Painter, text: &str, r: Rect, u: f32, ink: &Ink) {
    p.fill_rrect(r.translate(0.0, 1.5 * u), 3.5 * u, ink.edge);
    ink.card(p, r, 3.5 * u);
    p.text_in(text, r, 9.5 * u, Weight::Bold, ink.text, HAlign::Center);
}

/// The left half light and the right half dark.
fn half_and_half(c: &mut Canvas, env: &Env) {
    let mut cfg = env.cfg.clone();
    for (mode, right) in [(ThemeMode::Light, false), (ThemeMode::Dark, true)] {
        cfg.general.theme_mode = mode;
        let Some(pm) = Pixmap::new(c.pm.width(), c.pm.height()) else { return };
        let mut side = Canvas { pm, w: c.w, h: c.h, scale: c.scale, res: c.res };
        shot(&mut side, Shot::Window, &Env { cfg: &cfg, sys: env.sys, reel: None, wall: None }, None);
        let (w, half) = (side.pm.width() as usize * 4, side.pm.width() as usize * 2 & !3);
        for (to, from) in c.pm.data_mut().chunks_exact_mut(w).zip(side.pm.data().chunks_exact(w)) {
            let r = if right { half..w } else { 0..half };
            to[r.clone()].copy_from_slice(&from[r]);
        }
    }
}

/// What is behind the window: a text and a photo, sharp or not.
fn page_behind(c: &mut Canvas, light: bool, blur: bool) {
    let (paper, ink) = if light { (0xf7f8fc, 0x2c3142) } else { (0x20253a, 0xe9ecf6) };
    let (w, h) = (c.w, c.h);
    c.at(1.0, |p| {
        p.fill_all(hex(paper));
        for (i, k) in [0.5, 0.62, 0.4, 0.58, 0.5, 0.62, 0.36].iter().enumerate() {
            let y = h * (0.06 + 0.14 * i as f32);
            p.fill_rrect(Rect::new(w * 0.06, y, w * k, h * 0.065), h * 0.026, hex(ink));
        }
        p.fill_circle(w * 0.82, h * 0.34, h * 0.2, hex(0xffa03a));
        p.fill_rrect(Rect::new(w * 0.7, h * 0.62, w * 0.24, h * 0.3), h * 0.05, hex(0x3b6ad8));
    });
    if blur {
        let (pw, ph) = (c.pm.width() as usize, c.pm.height() as usize);
        let r = ((h * c.scale * 0.11) as usize).max(1);
        let soft = |mut a: Vec<u8>| {
            for _ in 0..3 {
                crate::gfx::box_blur(&mut a, pw, ph, r);
            }
            a
        };
        // Near the edge the average picks up what is outside, which is nothing: it is discounted.
        let part = soft(vec![255u8; pw * ph]);
        for ch in 0..3 {
            let a = soft(c.pm.data().chunks_exact(4).map(|p| p[ch]).collect());
            for ((p, v), k) in c.pm.data_mut().chunks_exact_mut(4).zip(&a).zip(&part) {
                p[ch] = (u32::from(*v) * 255 / u32::from(*k).max(1)).min(255) as u8;
            }
        }
    }
}

/// The start of a line, with something that comes and goes. Still, it is only its icon, which then
/// shrinks to its place.
fn prompt_bit(p: &mut Painter, bit: Bit, pal: &Palette, ink: &Ink, (w, h, u): (f32, f32, f32), play: Option<f32>) {
    let glyph = match bit {
        Bit::User => "user",
        Bit::Git => "branch",
        Bit::Clock => "clock",
        Bit::Below => "edit",
        Bit::Gap => "layers",
    };
    let (k, on) = play.map_or((0.0, 1.0), |t| (smoothstep(t / 0.4), turns(t, 1.2)));
    let r = Rect::new(5.0 * u, h * 0.13, w - 10.0 * u, h * 0.74);
    p.fill_rrect(r, 5.0 * u, ink.paper.fade(k));
    p.stroke_rrect(r, 5.0 * u, 1.0, ink.edge.fade(k));
    let (mark, ghost) = (ink.mark.fade(k), ink.ghost.fade(k));
    let small = |x: f32, y: f32| Rect::centered(x, y, 11.0 * u, 11.0 * u);
    let (mut x, y) = (r.x + 6.0 * u, r.y + 13.0 * u);
    // Its place, and how much of it is seen once there.
    let to = match bit {
        Bit::User | Bit::Git | Bit::Clock => {
            let mut to = small(0.0, 0.0);
            let mut pill = |p: &mut Painter, own: bool| {
                let full = if own { 18.0 * u } else { 26.0 * u };
                let wide = if own { full * on } else { full };
                let q = Rect::new(x, y - 7.5 * u, wide, 15.0 * u);
                if own {
                    p.fill_rrect(q, (4.0 * u).min(wide * 0.5), ink.fill.fade(k));
                    to = small(q.cx(), y);
                } else {
                    p.fill_rrect(q, 4.0 * u, ghost.fade(0.45));
                    p.glyph("folder", small(q.x + 8.0 * u, y), ink.text.fade(0.8 * k));
                    ink.line(p, q.x + 15.0 * u, y - 1.6 * u, 7.0 * u, u, ink.text.fade(0.5 * k));
                }
                x += wide + 3.0 * u * if own { on } else { 1.0 };
            };
            let first = bit == Bit::User;
            pill(p, first);
            pill(p, !first);
            p.glyph("chevron-right", small(x + 4.0 * u, y), ghost);
            ink.line(p, x + 11.0 * u, y - 1.6 * u, 15.0 * u, u, ghost);
            ink.line(p, r.x + 7.0 * u, y + 13.0 * u, 34.0 * u, u, ghost.fade(0.5));
            ink.line(p, r.x + 7.0 * u, y + 20.0 * u, 24.0 * u, u, ghost.fade(0.5));
            to
        }
        Bit::Below => {
            p.fill_rrect(Rect::new(x, y - 7.5 * u, 28.0 * u, 15.0 * u), 4.0 * u, ghost.fade(0.45));
            p.glyph("folder", small(x + 8.0 * u, y), ink.text.fade(0.8 * k));
            ink.line(p, x + 15.0 * u, y - 1.6 * u, 9.0 * u, u, ink.text.fade(0.5 * k));
            // From beside it to the row below, with all the width.
            let (tx, ty) = (x + 34.0 * u * (1.0 - on), y + 18.0 * u * on);
            let long = (22.0 + 24.0 * on) * u;
            p.glyph("chevron-right", small(tx + 4.0 * u, ty), mark);
            ink.line(p, tx + 11.0 * u, ty - 1.6 * u, long, u, mark);
            small(tx + long + 19.0 * u, ty)
        }
        Bit::Gap => {
            let gap = 13.0 * u * on;
            let band = Rect::new(r.x + 5.0 * u, r.y + 18.5 * u, r.w - 10.0 * u, gap);
            p.fill_rrect(band, (3.0 * u).min(gap * 0.5), ink.fill.fade(k * on));
            for y in [r.y + 5.0 * u, r.y + 19.5 * u + gap] {
                p.glyph("chevron-right", Rect::centered(x + 3.0 * u, y + 1.6 * u, 8.0 * u, 8.0 * u), ghost);
                ink.line(p, x + 9.0 * u, y, 26.0 * u, u, ink.text.fade(0.7 * k));
                ink.line(p, x, y + 7.0 * u, 44.0 * u, u, ghost.fade(0.6));
            }
            small(band.cx(), band.cy())
        }
    };
    // The pencil stays with what is typed; the others go away with their place.
    let seen = if bit == Bit::Below { 1.0 } else { on };
    let size = shrinking(w, h, to, k);
    let size = Rect::centered(size.cx(), size.cy(), size.w * (0.4 + 0.6 * seen), size.h * (0.4 + 0.6 * seen));
    p.glyph(glyph, size, pal.accent_text(pal.panel).fade(seen));
}

fn part(c: &mut Canvas, part: Part, env: &Env, play: Option<f32>) {
    let (cfg, pal) = (env.cfg, env.pal());
    let ink = Ink::new(&pal);
    let t = play.unwrap_or(0.0);
    let (w, h) = (c.w, c.h);
    let u = h / 60.0;
    let wave = |speed: f32| 0.5 - 0.5 * (t * speed).cos();
    match part {
        Part::Mode if cfg.general.theme_mode == ThemeMode::Auto => return half_and_half(c, env),
        Part::Mode => return shot(c, Shot::Window, env, None),
        Part::Opacity | Part::Blur => {
            let bg = theme::background(cfg, env.sys);
            let k = if part == Part::Blur { cfg.look.bg_opacity.min(0.5) } else { cfg.look.bg_opacity };
            page_behind(c, bg.is_dark(), part == Part::Blur && cfg.look.blur);
            c.at(1.0, |p| {
                let r = Rect::new(w * 0.14, h * 0.16, w * 0.72, h * 0.9);
                p.fill_rrect(r, 5.0 * u, bg.with_alpha(k));
                p.stroke_rrect(r, 5.0 * u, 1.0, ink.edge);
                p.glyph("chevron-right", Rect::new(r.x + 5.0 * u, r.y + 6.0 * u, 12.0 * u, 12.0 * u), pal.accent);
                ink.line(p, r.x + 20.0 * u, r.y + 10.5 * u, 22.0 * u, u, pal.fg);
                ink.line(p, r.x + 8.0 * u, r.y + 23.0 * u, 38.0 * u, u, pal.fg.with_alpha(0.7));
            });
            return;
        }
        Part::Tone | Part::DropEdge | Part::DropWidth | Part::DropHeight | Part::DropHide => backdrop(c, pal.dark),
        _ => plain(c, &pal),
    }
    let scale = c.scale;
    c.at(1.0, |p| match part {
        Part::Mode | Part::Opacity | Part::Blur => {}
        Part::Effect | Part::Finish => {
            let r = Rect::new(5.0 * u, h * 0.13, w - 10.0 * u, h * 0.74);
            ink.card(p, r, 5.0 * u);
            let band = Rect::new(r.x + 4.0 * u, r.y + 12.0 * u, r.w - 8.0 * u, r.h - 16.0 * u);
            // It goes to the end and starts over.
            let k = match play {
                Some(t) if part == Part::Effect => (t / 5.0 % 1.12).min(1.0),
                _ if part == Part::Finish => 1.0,
                _ => 0.62,
            };
            let at = play.map_or(3.4, |t| 3.4 + t);
            let scene = Scene { part: Some(k), k, t: at, accent: pal.accent, fg: pal.fg, dark: pal.dark };
            let head = (r.x + 9.0 * u, r.y + 6.4 * u);
            let done = part == Part::Finish && cfg.work.finish != Finish::None;
            let t = play.map_or(0.62, |t| t % 2.6);
            match cfg.work.effect {
                Effect::Surprise if part == Part::Effect => match play {
                    Some(t) => effects::draw(
                        p,
                        effects::pick(Effect::Surprise, 40 + (t / 1.3) as u32),
                        band,
                        4.0 * u,
                        &scene,
                        scale,
                    ),
                    None => {
                        // A piece of each one.
                        let list = [Effect::Cat, Effect::Blocks, Effect::Water, Effect::Train, Effect::Muncher];
                        for (i, e) in list.into_iter().enumerate() {
                            let w = band.w / list.len() as f32;
                            p.set_clip(Some(Rect::new(band.x + i as f32 * w, band.y, w - 1.0, band.h)));
                            effects::draw(p, e, band, 4.0 * u, &scene, scale);
                        }
                        p.set_clip(None);
                    }
                },
                e => effects::draw(p, e, band, 4.0 * u, &scene, scale),
            }
            if done {
                effects::check(p, head, 4.4 * u, t, pal.good);
            } else {
                p.fill_circle(head.0, head.1, 2.6 * u, ink.mark);
            }
            ink.line(p, r.x + 17.0 * u, r.y + 4.8 * u, r.w * 0.36, u, ink.text);
            if part == Part::Finish && cfg.work.finish == Finish::Confetti {
                effects::confetti(p, r, t, 5);
            }
        }
        Part::SystemAccent => {
            let cy = 20.0 * u;
            // Another one is chosen on the desktop, and the window follows.
            const OTHERS: [u32; 4] = [0xe5484d, 0x3cb371, 0, 0xf58a1f];
            let color = |i: usize| if i == 2 { ink.mark } else { hex(OTHERS[i]) };
            let (now, since) = (2 + (t / 1.1) as usize, t % 1.1);
            let before = color((now + 3) % 4);
            let (now, fade) = (now % 4, if t < 1.1 { 1.0 } else { smoothstep((since / 0.35).min(1.0)) });
            for i in 0..4 {
                let x = w * 0.5 + (i as f32 - 1.5) * 18.0 * u;
                if i == now {
                    p.fill_circle(x, cy, 8.2 * u, ink.text.with_alpha(0.85));
                    p.fill_circle(x, cy, 6.4 * u, color(i));
                } else {
                    p.fill_circle(x, cy, 5.6 * u, ink.ghost.with_alpha(0.6));
                }
            }
            let bar = Rect::new(w * 0.2, h - 22.0 * u, w * 0.6, 14.0 * u);
            ink.card(p, bar, 4.0 * u);
            ink.line(
                p,
                bar.x + 8.0 * u,
                bar.cy() - 1.6 * u,
                bar.w * 0.5,
                u,
                if cfg.general.accent_from_system { before.mix(color(now), fade) } else { ink.ghost },
            );
        }
        Part::Motion => {
            // A menu that appears gradually, with its in-between frames.
            let k = if play.is_some() { wave(3.0) } else { 1.0 };
            for (i, a) in [(2.0, 0.18), (1.0, 0.4), (0.0, 1.0)] {
                let r = Rect::new(w * 0.3 - i * 7.0 * u * k, h * 0.2 + i * 4.0 * u * k, w * 0.46, h * 0.6);
                p.fill_rrect(r, 4.0 * u, ink.paper.with_alpha(a));
                p.stroke_rrect(r, 4.0 * u, 1.2, ink.mark.with_alpha(a));
                if i == 0.0 {
                    for n in 0..3 {
                        ink.line(
                            p,
                            r.x + 7.0 * u,
                            r.y + (7.0 + 10.0 * n as f32) * u,
                            r.w * [0.6, 0.45, 0.55][n],
                            u,
                            ink.ghost,
                        );
                    }
                }
            }
        }
        Part::GreetIn => {
            // Three tabs in a row: which ones have it. They open one by one.
            for i in 0..3 {
                let k = play.map_or(1.0, |t| smoothstep((t % 3.2 - 0.6 * i as f32) / 0.3));
                if i > 0 && k <= 0.0 {
                    continue;
                }
                let drop = if i > 0 { (1.0 - k) * 10.0 * u } else { 0.0 };
                let x = (9.0 + 29.0 * i as f32) * u + (w - 96.0 * u) * 0.5;
                let r = Rect::new(x, 14.0 * u + drop, 26.0 * u, 34.0 * u);
                ink.card(p, r, 3.5 * u);
                let (x, y) = (r.x + 4.0 * u, r.y + 5.0 * u);
                if i == 0 || cfg.welcome.on == GreetIn::Tab {
                    p.fill_rrect(Rect::new(x, y, r.w - 8.0 * u, 15.0 * u), 2.5 * u, ink.fill);
                    p.fill_circle(x + 5.5 * u, y + 7.5 * u, 3.4 * u, ink.mark);
                    ink.line(p, x + 11.0 * u, y + 5.9 * u, 5.0 * u, u, ink.mark);
                    ink.line(p, x, y + 19.0 * u, 10.0 * u, u, ink.ghost);
                } else {
                    ink.line(p, x, y, 10.0 * u, u, ink.ghost);
                }
            }
        }
        Part::PromptColor(glyph) => {
            let c = &cfg.prompt;
            let color = match glyph {
                "user" => c.user_color,
                "folder" => c.folder_color,
                "branch" => c.git_color,
                "code" => c.env_color,
                _ => c.clock_color,
            };
            // The same way it is going to look on the window.
            let paper = theme::background(cfg, env.sys);
            let color = theme::readable(color, paper, crate::prompt::OWN_CONTRAST);
            let r = Rect::centered(w * 0.5, h * 0.5, 62.0 * u, 26.0 * u);
            p.fill_rrect(r, 6.0 * u, color);
            p.glyph(glyph, Rect::centered(r.x + 15.0 * u, r.cy(), 15.0 * u, 15.0 * u), paper);
            ink.line(p, r.x + 27.0 * u, r.cy() - 1.6 * u, 25.0 * u, u, paper.with_alpha(0.75));
        }
        Part::Prompt(bit) => prompt_bit(p, bit, &pal, &ink, (w, h, u), play),
        Part::Tone => {
            let (bg, over) = (theme::background(cfg, env.sys), Palette::over_terminal(cfg, env.sys));
            let r = Rect::new(w * 0.1, h * 0.13, w * 0.8, h);
            p.fill_rrect(r, 5.0 * u, bg);
            p.stroke_rrect(r, 5.0 * u, 1.0, ink.edge);
            p.fill_rrect(Rect::new(r.x + 5.0 * u, r.y + 4.0 * u, 26.0 * u, 8.0 * u), 3.0 * u, over.fg.with_alpha(0.14));
            ink.line(p, r.x + 9.0 * u, r.y + 6.4 * u, 14.0 * u, u, over.fg);
            // Where the color comes from, or two rows of text.
            let mark = match cfg.look.window {
                WindowColors::Text => Some("text"),
                WindowColors::Own => Some("palette"),
                _ => None,
            };
            if let Some(g) = mark {
                p.glyph(g, Rect::new(r.x + 9.0 * u, r.y + 18.0 * u, 18.0 * u, 18.0 * u), over.fg);
            } else {
                ink.line(p, r.x + 6.0 * u, r.y + 18.0 * u, 24.0 * u, u, over.fg.with_alpha(0.7));
                ink.line(p, r.x + 6.0 * u, r.y + 26.0 * u, 17.0 * u, u, over.fg.with_alpha(0.7));
            }
            // A menu, in its own shade, with the accent color.
            let q = Rect::new(r.right() - 40.0 * u, r.y + 10.0 * u, 34.0 * u, 29.0 * u);
            p.shadow(q, 4.0 * u, 4.0 * u, Rgba::BLACK.with_alpha(0.3), 1.0);
            p.fill_rrect(q, 4.0 * u, pal.panel);
            p.stroke_rrect(q, 4.0 * u, 1.0, pal.panel_border);
            p.fill_rrect(Rect::new(q.x + 3.0 * u, q.y + 3.0 * u, q.w - 6.0 * u, 8.0 * u), 2.5 * u, pal.accent);
            for (i, c) in [pal.on_accent, pal.fg, pal.fg].into_iter().enumerate() {
                let y = q.y + (5.4 + i as f32 * 8.0) * u;
                ink.line(p, q.x + 6.0 * u, y, [18.0, 14.0, 20.0][i] * u, u, c.with_alpha(0.85));
            }
        }
        Part::Ink(i) => {
            // On the window's background, the way it is going to look.
            let (t, bold) = (theme::terminal(cfg, env.sys), Palette::over_terminal(cfg, env.sys).bold);
            let c = match i {
                0 => t.fg,
                1 => bold.bytes(),
                _ => t.palette[usize::from(i - 1).min(15)],
            };
            let c = Rgba::rgb8(c[0], c[1], c[2]);
            let r = Rect::centered(w * 0.5, h * 0.5, 82.0 * u, 34.0 * u);
            p.fill_rrect(r, 6.0 * u, theme::background(cfg, env.sys));
            p.stroke_rrect(r, 6.0 * u, 1.0, ink.edge);
            let glyph = ["text", "star", "close", "check", "warning", "folder", "image", "link"][usize::from(i).min(7)];
            p.glyph(glyph, Rect::centered(r.x + 18.0 * u, r.cy(), 17.0 * u, 17.0 * u), c);
            let k = if i == 1 { 1.5 } else { 1.0 };
            for (row, len) in [(-4.5, 38.0), (4.5, 26.0)] {
                let line = Rect::centered(r.x + (34.0 + len * 0.5) * u, r.cy() + row * u, len * u, 3.2 * k * u);
                p.fill_rrect(line, line.h * 0.5, c);
            }
        }
        Part::Live => {
            for (i, (k, speed)) in [(0.35, 2.1), (0.62, 0.7), (0.5, 1.3)].into_iter().enumerate() {
                let x = w * 0.5 + (i as f32 - 1.0) * 28.0 * u;
                let k = k + if play.is_some() { 0.22 * (t * speed).sin() } else { 0.0 };
                p.arc(x, h * 0.5, 9.5 * u, 0.0, TAU, 4.0 * u, ink.edge);
                p.arc(x, h * 0.5, 9.5 * u, 0.0, TAU * k, 4.0 * u, ink.mark);
            }
        }
        Part::Padding => {
            let r = Rect::new(w * 0.16, h * 0.14, w * 0.68, h * 0.94);
            ink.card(p, r, 5.0 * u);
            let d = (cfg.look.padding / 48.0 * 20.0 + 2.0) * u;
            p.fill_rrect(r.inset(1.0), 4.5 * u, ink.fill);
            p.fill_rrect(Rect::new(r.x + d, r.y + d, r.w - 2.0 * d, r.h), 2.0 * u, ink.paper);
            for n in 0..4 {
                let y = r.y + d + (3.0 + 8.0 * n as f32) * u;
                ink.line(p, r.x + d + 3.0 * u, y, (r.w - 2.0 * d - 6.0 * u) * [0.8, 0.5, 0.7, 0.6][n], u, ink.ghost);
            }
        }
        Part::Trail => {
            let (x0, x1, y) = (w * 0.2, w * 0.68, h * 0.5);
            // The trail is where it was a moment ago: coming back, it stays on the other side.
            let at = |t: f32| x0 + (x1 - x0) * (0.5 - 0.5 * (t * 2.4).cos());
            ink.line(p, x0 - 6.0 * u, y + 14.0 * u, w * 0.66, u, ink.ghost.with_alpha(0.6));
            let x = if play.is_some() { at(t) } else { x1 };
            for i in (1..=5).rev() {
                let gx = if play.is_some() { at(t - i as f32 * 0.06) } else { x - (x - x0) * i as f32 / 5.5 };
                p.fill_rrect(
                    Rect::new(gx, y - 11.0 * u, 10.0 * u, 20.0 * u),
                    1.5 * u,
                    ink.mark.with_alpha(0.36 / i as f32),
                );
            }
            p.fill_rrect(Rect::new(x, y - 11.0 * u, 10.0 * u, 20.0 * u), 1.5 * u, ink.mark);
        }
        Part::History => {
            // What is seen, and everything kept above it.
            let k = ((cfg.r#use.history as f32 / 1000.0).max(0.5).log10() / 2.2 + 0.25).clamp(0.12, 1.0);
            let x = w * 0.26;
            let n = (k * 8.0).ceil() as i32;
            for i in 0..n {
                let y = h * 0.5 - (6.0 + 6.2 * i as f32) * u + if play.is_some() { wave(2.0) * 3.0 * u } else { 0.0 };
                let a = 0.85 - 0.09 * i as f32;
                ink.line(p, x + 6.0 * u, y, w * [0.3, 0.38, 0.26, 0.34][i as usize % 4], u, ink.mark.with_alpha(a));
            }
            let r = Rect::new(x, h * 0.54, w * 0.48, h * 0.36);
            ink.card(p, r, 3.0 * u);
            for i in 0..3 {
                ink.line(p, r.x + 6.0 * u, r.y + (4.0 + 6.2 * i as f32) * u, w * [0.3, 0.22, 0.34][i], u, ink.ghost);
            }
        }
        Part::Wheel => {
            let m = Rect::new(w * 0.14, h * 0.2, 22.0 * u, 36.0 * u);
            ink.card(p, m, 11.0 * u);
            let roll = if play.is_some() { (t * 2.0).fract() * 6.0 * u } else { 2.0 * u };
            p.fill_rrect(Rect::new(m.cx() - 2.0 * u, m.y + 5.0 * u + roll, 4.0 * u, 9.0 * u), 2.0 * u, ink.mark);
            let n = cfg.r#use.wheel_lines.round() as usize;
            let step = (44.0 / 12.0 * u).max(2.6 * u);
            for i in 0..12 {
                let y = 8.0 * u + i as f32 * step;
                let c = if i < n { ink.mark } else { ink.ghost.with_alpha(0.5) };
                p.fill_rrect(Rect::new(w * 0.46, y, w * [0.36, 0.28, 0.4][i % 3], 2.0 * u), u, c);
            }
        }
        Part::SmartCopy => {
            let y = h * 0.3 + if play.is_some() && (t * 1.2).fract() < 0.35 { 2.0 * u } else { 0.0 };
            key_cap(p, "Ctrl", Rect::new(w * 0.1, y, 27.0 * u, 21.0 * u), u, &ink);
            key_cap(p, "C", Rect::new(w * 0.1 + 31.0 * u, y, 20.0 * u, 21.0 * u), u, &ink);
            p.glyph("copy", Rect::new(w * 0.7, h * 0.29, 22.0 * u, 22.0 * u), ink.mark);
        }
        Part::TabKey => {
            // Pressing it turns what was dimmed into text.
            let on = play.map_or(1.0, |t| turns(t, 1.1));
            let y = h * 0.17 + if play.is_some() { 2.0 * u * on } else { 0.0 };
            key_cap(p, "Tab", Rect::new(w * 0.5 - 18.0 * u, y, 36.0 * u, 21.0 * u), u, &ink);
            let (x, y) = (w * 0.5 - 34.0 * u, h * 0.74);
            ink.line(p, x, y, 20.0 * u, u, ink.text);
            ink.line(p, x + 24.0 * u, y, 44.0 * u, u, ink.ghost.with_alpha(0.5).mix(ink.mark, on));
        }
        Part::HideMouse => {
            ink.line(p, w * 0.16, h * 0.4, w * 0.36, u, ink.ghost);
            p.fill_rect(Rect::new(w * 0.55, h * 0.34, 2.0 * u, 11.0 * u), ink.mark);
            let a = if play.is_some() { 1.0 - wave(2.5) } else { 0.28 };
            let mut pb = PathBuilder::new();
            let (x, y, k) = (w * 0.62, h * 0.42, 1.7 * u);
            let pts = [(0.0, 0.0), (0.0, 11.0), (2.7, 8.6), (4.6, 12.6), (6.5, 11.7), (4.6, 7.9), (8.0, 7.6)];
            pb.move_to(x, y);
            for (dx, dy) in &pts[1..] {
                pb.line_to(x + dx * k, y + dy * k);
            }
            pb.close();
            if let Some(path) = pb.finish() {
                p.fill_path(&path, ink.text.with_alpha(0.16 + 0.5 * a));
                p.stroke_path_round(&path, 1.2 * u, ink.text.with_alpha(0.25 + 0.6 * a));
            }
        }
        Part::Blocks => {
            // Where each command starts and where it ends.
            for (i, hot) in [(0, false), (1, true), (2, false)] {
                let r = Rect::new(w * 0.16, (5.0 + 18.0 * i as f32) * u, w * 0.68, 15.0 * u);
                let lit = if play.is_some() { (t * 1.5) as i32 % 3 == i } else { hot };
                p.fill_rrect(r, 3.0 * u, ink.paper);
                p.stroke_rrect(r, 3.0 * u, if lit { 1.6 } else { 1.0 }, if lit { ink.mark } else { ink.edge });
                p.glyph(
                    "chevron-right",
                    Rect::new(r.x + 3.0 * u, r.y + 1.0 * u, 7.0 * u, 7.0 * u),
                    if lit { ink.mark } else { ink.ghost },
                );
                ink.line(p, r.x + 12.0 * u, r.y + 3.0 * u, r.w * 0.36, u, if lit { ink.mark } else { ink.ghost });
                ink.line(p, r.x + 5.0 * u, r.y + 9.5 * u, r.w * 0.7, u, ink.ghost.with_alpha(0.5));
            }
        }
        Part::Notify => {
            let x = if play.is_some() { (1.0 - wave(2.0)) * w * 0.14 } else { 0.0 };
            let r = Rect::new(w * 0.14 + x, h * 0.24, w * 0.72, h * 0.5);
            p.shadow(r, 6.0 * u, 5.0 * u, Rgba::BLACK.with_alpha(0.35), 1.5 * u);
            ink.card(p, r, 6.0 * u);
            p.fill_circle(r.x + 14.0 * u, r.cy(), 8.0 * u, pal.good);
            p.glyph("check", Rect::centered(r.x + 14.0 * u, r.cy(), 10.0 * u, 10.0 * u), Rgba::WHITE);
            ink.line(p, r.x + 28.0 * u, r.cy() - 6.5 * u, r.w * 0.42, u, ink.text);
            ink.line(p, r.x + 28.0 * u, r.cy() + 2.5 * u, r.w * 0.3, u, ink.ghost);
        }
        Part::Delay => {
            let k = ((cfg.commands.notify_secs - 3.0) / 117.0).clamp(0.0, 1.0).sqrt();
            let k = if play.is_some() { (t * 0.5).fract() * k.max(0.04) } else { k.max(0.04) };
            let (rad, x, y) = (h * 0.29, w * 0.3, h * 0.54);
            p.fill_rrect(Rect::centered(x, y - rad - 3.0, 5.0, 3.0), 1.0, ink.text.with_alpha(0.6));
            p.fill_circle(x, y, rad, ink.paper);
            if let Some(path) = arc_path(x, y, rad * 0.46, 0.0, k * TAU) {
                p.stroke_path(&path, rad * 0.92, ink.fill);
            }
            p.stroke_rrect(Rect::centered(x, y, rad * 2.0, rad * 2.0), rad, 1.8, ink.text.with_alpha(0.65));
            let ang = k * TAU;
            p.line_round(x, y, x + ang.sin() * rad * 0.8, y - ang.cos() * rad * 0.8, 1.8, ink.mark);
            p.glyph("bell", Rect::centered(w * 0.74, h * 0.5, h * 0.4, h * 0.4), ink.mark);
        }
        Part::OpenIn => {
            let same = cfg.tabs.open_in == OpenWith::Same;
            // The new one comes out of the one that was there.
            let k = play.map_or(1.0, |t| smoothstep((t % 2.4 - 0.3) / 0.4));
            for (i, x) in [w * 0.1, w * (0.1 + 0.43 * k)].into_iter().enumerate() {
                if i == 1 && k <= 0.0 {
                    continue;
                }
                let r = Rect::new(x, h * 0.2, w * 0.37, h * 0.62);
                ink.card(p, r, 4.0 * u);
                if i == 1 {
                    p.stroke_rrect(r, 4.0 * u, 1.5, ink.mark);
                }
                let g = if i == 1 && !same { "home" } else { "folder" };
                let c = if i == 1 { ink.mark } else { ink.ghost };
                p.glyph(g, Rect::centered(r.cx(), r.cy(), h * 0.34, h * 0.34), c);
            }
        }
        Part::Restore => {
            let k = if play.is_some() { ((t * 1.4) % 4.0) as i32 } else { 3 };
            let r = Rect::new(w * 0.1, h * 0.16, w * 0.8, h * 0.94);
            ink.card(p, r, 5.0 * u);
            for i in 0..3 {
                let tab = Rect::new(r.x + (5.0 + 25.0 * i as f32) * u, r.y + 5.0 * u, 22.0 * u, 11.0 * u);
                if i < k {
                    p.fill_rrect(tab, 3.0 * u, if i == 0 { ink.mark } else { ink.fill });
                }
            }
            p.glyph("history", Rect::centered(r.cx(), r.y + 33.0 * u, 20.0 * u, 20.0 * u), ink.ghost);
        }
        Part::DropEdge | Part::DropWidth | Part::DropHeight | Part::DropHide => {
            let d = &cfg.dropdown;
            let mut r = Rect::new(w * (1.0 - d.width) * 0.5, 0.0, w * d.width, h * d.height);
            if d.edge == Edge::Bottom {
                r.y = h - r.h;
            }
            if part == Part::DropEdge && play.is_some() {
                r.y += r.h * wave(2.4) * if d.edge == Edge::Bottom { 1.0 } else { -1.0 };
            }
            if part == Part::DropHide {
                // It goes away when another window is clicked.
                let k = if play.is_some() { wave(2.2) } else { 0.55 };
                let other = Rect::new(w * 0.5, h * 0.42, w * 0.42, h * 0.5);
                r = Rect::new(w * 0.12, 0.0, w * 0.6, h * 0.5);
                r.y = if d.edge == Edge::Bottom { h - r.h * (1.0 - k) } else { -r.h * k };
                ink.card(p, other, 3.0 * u);
                ink.line(p, other.x + 5.0 * u, other.y + 6.0 * u, other.w * 0.6, u, ink.ghost);
                ink.line(p, other.x + 5.0 * u, other.y + 13.0 * u, other.w * 0.4, u, ink.ghost);
                cursor(p, other.cx(), other.cy(), u);
            }
            p.shadow(r, 3.0 * u, 4.0 * u, Rgba::BLACK.with_alpha(0.4), u);
            p.fill_rrect(r, 3.0 * u, ink.paper);
            p.stroke_rrect(r, 3.0 * u, 1.5, ink.mark);
            if r.h > 14.0 * u {
                let y = r.y + 5.0 * u;
                p.glyph("chevron-right", Rect::new(r.x + 4.0 * u, y, 9.0 * u, 9.0 * u), ink.mark);
                ink.line(p, r.x + 15.0 * u, y + 3.0 * u, (r.w * 0.4).min(24.0 * u), u, ink.ghost);
            }
            match part {
                Part::DropWidth => arrow(p, true, (r.x + 2.0 * u, r.right() - 2.0 * u), r.y + r.h * 0.72, u, ink.mark),
                Part::DropHeight => {
                    arrow(p, false, (r.y + 2.0 * u, r.bottom() - 2.0 * u), r.x + r.w * 0.8, u, ink.mark)
                }
                _ => {}
            }
        }
    });
}
