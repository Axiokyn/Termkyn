//! The settings window for the program: it receives the mouse and the keyboard, draws itself
//! and asks for things.

use super::*;
use crate::app::{Edge as Side, Pointer};
use crate::chrome::{Hit, ResizeEdge};
use crate::face::{Face, WindowState};
use crate::gfx::{Res, again};
use crate::text::Fonts;
use crate::view::Area;
use termkyn_vt::keys::{self as vt, Button, Kind};
use tiny_skia::{Pixmap, PixmapMut};

/// Its size when opened, and the minimum (without the shadow).
pub const SIZE: (f32, f32) = (980.0, 700.0);
pub const MIN: (f32, f32) = (640.0, 420.0);

pub struct SettingsWin {
    pub ui: Settings,
    pub cfg: Config,
    sys: SystemLook,
    info: Info,
    res: Res,
    pm: Option<Pixmap>,
    size: (f32, f32),
    scale: f32,
    dirty: bool,
    /// When it was last drawn.
    drawn: f64,
    damage: Vec<Area>,
    pub cmds: Vec<Cmd>,
    pointer: Pointer,
    /// The top bar was pressed: if it moves, the window is dragged.
    grab: Option<(f32, f32)>,
    last_click: (f64, f32, f32),
}

impl SettingsWin {
    pub fn new(cfg: Config, sys: SystemLook, info: Info, fonts: Fonts) -> SettingsWin {
        let mut ui = Settings::new();
        ui.chrome.style = chrome::ButtonStyle::of(cfg.general.window_buttons);
        SettingsWin {
            ui,
            cfg,
            sys,
            info,
            res: Res::new(fonts),
            pm: None,
            size: (0.0, 0.0),
            scale: 1.0,
            dirty: true,
            drawn: 0.0,
            damage: Vec::new(),
            cmds: Vec::new(),
            pointer: Pointer::Arrow,
            grab: None,
            last_click: (f64::MIN, 0.0, 0.0),
        }
    }

    pub fn take(&mut self) -> Vec<Cmd> {
        std::mem::take(&mut self.cmds)
    }

    pub fn set_config(&mut self, cfg: Config, sys: SystemLook) {
        self.dirty |= self.cfg != cfg || self.sys != sys;
        (self.cfg, self.sys) = (cfg, sys);
    }

    /// A slider is being held.
    pub fn dragging(&self) -> bool {
        self.ui.dragging() && self.ui.input.down
    }

    pub fn set_info(&mut self, info: Info) {
        self.dirty |= self.info != info;
        self.info = info;
    }

    /// The machine's data arrived: the previews of the welcome are of this one.
    pub fn renew(&mut self) {
        self.ui.thumbs.renew();
        self.dirty = true;
    }

    /// The new keys of an action.
    fn record(&mut self, a: Action, i: &vt::Input) {
        use vt::Key as K;
        let plain = !(i.mods.ctrl || i.mods.alt || i.mods.logo);
        let k = &mut self.ui.keys_ui;
        match i.key {
            K::Modifier(_) => return,
            K::Escape if plain => {
                *k = KeysUi::default();
                return;
            }
            K::Backspace if plain => {
                *k = KeysUi::default();
                self.cfg.keys.insert(a.id().into(), String::new());
                self.changed();
                return;
            }
            // Alone, or with Shift, it is for typing.
            K::F(_) | K::Insert | K::PageUp | K::PageDown | K::Pause | K::PrintScreen | K::Menu => {}
            _ if plain => {
                k.note = Some((a, tr("That key is for typing: add Ctrl or Alt").into()));
                return;
            }
            _ => {}
        }
        let Some(c) = Combo::of(i) else { return };
        let owner = Keymap::new(&self.cfg).owner(&c).filter(|o| *o != a);
        if let Some(o) = owner {
            // It is taken from the one that had it; if that one had another left, it keeps it.
            let keep = self.combos(o).into_iter().filter(|x| *x != c).map(|x| x.text()).collect::<Vec<_>>().join(" ");
            self.cfg.keys.insert(o.id().into(), keep);
        }
        self.cfg.keys.insert(a.id().into(), c.text());
        if a.defaults().len() == 1 && Combo::parse(a.defaults()[0]) == Some(c) {
            self.cfg.keys.remove(a.id());
        }
        let k = &mut self.ui.keys_ui;
        k.waiting = None;
        k.note = owner.map(|o| (a, trf!("It belonged to “{}”, which no longer has it", o.label())));
        self.changed();
    }

    /// All the shortcuts an action has.
    fn combos(&self, a: Action) -> Vec<Combo> {
        match self.cfg.keys.get(a.id()) {
            Some(s) => s.split_whitespace().filter_map(Combo::parse).collect(),
            None => a.defaults().iter().filter_map(|s| Combo::parse(s)).collect(),
        }
    }

    fn changed(&mut self) {
        self.dirty = true;
        self.cmds.push(Cmd::Config(Box::new(self.cfg.clone())));
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        self.ui.chrome.hit(self.size.0, self.size.1, x, y)
    }
}

/// How often a drawing that moves is redone. A hair less than a screen frame, so as not to miss it.
const FRAME: f64 = 1.0 / 62.0;

/// How long passes between the two clicks of a double click.
const DOUBLE_S: f64 = 0.4;

fn side(e: ResizeEdge) -> Side {
    match e {
        ResizeEdge::Top => Side::N,
        ResizeEdge::Bottom => Side::S,
        ResizeEdge::Left => Side::W,
        ResizeEdge::Right => Side::E,
        ResizeEdge::TopLeft => Side::Nw,
        ResizeEdge::TopRight => Side::Ne,
        ResizeEdge::BottomLeft => Side::Sw,
        ResizeEdge::BottomRight => Side::Se,
    }
}

impl Face for SettingsWin {
    fn chrome(&self) -> &Chrome {
        &self.ui.chrome
    }

    fn set_window(&mut self, w: WindowState) {
        self.dirty |= self.ui.chrome.set(w) || self.ui.chrome.active != w.active;
        self.ui.chrome.active = w.active;
    }

    fn resize(&mut self, w: f32, h: f32, scale: f32) {
        self.dirty |= self.size != (w, h) || self.scale != scale;
        (self.size, self.scale) = ((w, h), scale);
    }

    fn key(&mut self, i: &vt::Input, _: f64) {
        use vt::Key as K;
        if i.kind == Kind::Release {
            return;
        }
        self.dirty = true;
        if let Some(a) = self.ui.keys_ui.waiting {
            self.record(a, i);
            return;
        }
        if i.mods.ctrl && matches!(i.key, K::Char('w' | 'q')) {
            self.cmds.push(Cmd::Close);
            return;
        }
        let k = match i.key {
            K::Up => Key::Up,
            K::Down => Key::Down,
            K::Left => Key::Left,
            K::Right => Key::Right,
            K::Enter => Key::Enter,
            K::Escape => Key::Escape,
            K::Tab if i.mods.shift => Key::BackTab,
            K::Tab => Key::Tab,
            K::Home => Key::Home,
            K::End => Key::End,
            K::PageUp => Key::PageUp,
            K::PageDown => Key::PageDown,
            _ => {
                self.ui.input.type_str(i.text);
                return;
            }
        };
        self.ui.input.press(k);
    }

    fn commit(&mut self, _: &str, _: f64) {}

    fn compose(&mut self, _: &str) {}

    fn motion(&mut self, x: f32, y: f32, _: f64) {
        self.ui.input.pos = Some((x, y));
        self.ui.input.motion = true;
        self.dirty = true;
        if let Some((gx, gy)) = self.grab
            && (x - gx).hypot(y - gy) > 4.0
        {
            self.grab = None;
            self.ui.input.down = false;
            self.cmds.push(Cmd::Move);
        }
        self.pointer = match self.hit(x, y) {
            Hit::Resize(e) if !self.ui.dragging() => Pointer::Edge(side(e)),
            _ => Pointer::Arrow,
        };
    }

    fn leave(&mut self, _: f64) {
        self.ui.input.pos = None;
        self.ui.input.down = false;
        self.grab = None;
        self.dirty = true;
    }

    fn press(&mut self, b: Button, x: f32, y: f32, now: f64) {
        if b != Button::Left {
            return;
        }
        self.dirty = true;
        match self.hit(x, y) {
            Hit::Resize(e) => {
                self.cmds.push(Cmd::Resizing(e));
                return;
            }
            Hit::TitleBar => {
                let (t, lx, ly) = self.last_click;
                if now - t < DOUBLE_S && (x - lx).hypot(y - ly) < 6.0 {
                    self.last_click.0 = f64::MIN;
                    self.cmds.push(Cmd::Maximize);
                    return;
                }
                self.last_click = (now, x, y);
                self.grab = Some((x, y));
            }
            _ => {}
        }
        // A click anywhere else leaves the shortcut as it was.
        let input = &mut self.ui.input;
        (input.pos, input.press_pos) = (Some((x, y)), Some((x, y)));
        (input.down, input.just_pressed) = (true, true);
    }

    fn release(&mut self, b: Button, x: f32, y: f32, _: f64) {
        if b != Button::Left {
            return;
        }
        self.dirty = true;
        self.grab = None;
        let input = &mut self.ui.input;
        input.pos = Some((x, y));
        input.release((x, y));
    }

    fn wheel(&mut self, _: f32, dy: f32, exact: bool, _: f64) {
        self.ui.input.scroll -= if exact { dy / 2.6 } else { dy * 22.0 };
        self.dirty = true;
    }

    fn render(&mut self, now: f64) {
        let (w, h) = self.pixels();
        let kept = self.pm.take().filter(|p| (p.width(), p.height()) == (w, h));
        let blank = kept.is_none();
        let Some(mut pm) = kept.or_else(|| Pixmap::new(w, h)) else { return };
        self.render_to(&mut pm.as_mut(), blank, now);
        self.pm = Some(pm);
    }

    fn render_to(&mut self, pm: &mut PixmapMut, blank: bool, now: f64) {
        if !self.dirty && !blank && !self.ui.needs_frame() || self.size.0 <= 0.0 {
            return;
        }
        (self.dirty, self.drawn) = (false, now);
        let pal = Palette::resolve(&self.cfg, &self.sys);
        self.ui.chrome.style = chrome::ButtonStyle::of(self.cfg.general.window_buttons);
        // Twice if drawings were missing: they get made in between, and the page never shows without
        // them.
        let mut late = false;
        for _ in 0..2 {
            self.ui.tick(now);
            let mut p = Painter::new(again(pm), self.scale, &mut self.res);
            let (changed, cmds) = self.ui.frame(&mut p, &mut self.cfg, &pal, &self.sys, &self.info);
            drop(p);
            self.cmds.extend(cmds);
            if changed {
                self.cmds.push(Cmd::Config(Box::new(self.cfg.clone())));
                self.dirty = true;
            }
            // What the click changed is drawn in the next one.
            late = !self.dirty && self.ui.thumbs.make(&self.res.fonts);
            if !late {
                break;
            }
        }
        // On a slow computer some are made after the last time: they show in the next one.
        self.dirty |= late;
        self.damage = vec![Area::new(0, 0, pm.width() as i32, pm.height() as i32)];
    }

    fn whole(&self) -> bool {
        true
    }

    fn drop_image(&mut self) {
        self.pm = None;
    }

    fn pixels(&self) -> (u32, u32) {
        let px = |v: f32| (v * self.scale).round().max(1.0) as u32;
        (px(self.size.0), px(self.size.1))
    }

    fn damage(&mut self) -> Vec<Area> {
        std::mem::take(&mut self.damage)
    }

    fn pixmap(&self) -> Option<&Pixmap> {
        self.pm.as_ref()
    }

    fn caret(&self) -> Option<Rect> {
        None
    }

    fn next(&self, now: f64) -> Option<f64> {
        if self.dirty {
            Some(now)
        } else if self.ui.only_animating() {
            // From when it started: what drawing takes does not lengthen the wait.
            Some((self.drawn + FRAME).max(now))
        } else {
            self.ui.needs_frame().then_some(now)
        }
    }

    fn pointer(&self) -> Pointer {
        self.pointer
    }

    fn paste(&mut self, _: &str) {}

    fn close(&mut self) {
        self.cmds.push(Cmd::Close);
    }

    fn see_through(&self) -> bool {
        false
    }
}
