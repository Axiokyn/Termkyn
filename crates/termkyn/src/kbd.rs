//! The keyboard: from key codes to letters, with dead keys and locks. The same on Wayland and
//! on X11, and without libxkbcommon.

use kbvm::lookup::LookupTable;
use kbvm::xkb::compose::{ComposeTable, FeedResult, State};
use kbvm::xkb::diagnostic::{Diagnostic, DiagnosticHandler};
use kbvm::xkb::{Context, Keymap};
use kbvm::{Components, GroupIndex, Keycode, Keysym, ModifierMask, syms};
use termkyn_vt::keys::{Input, Key, Kind, Mods};

/// The system keymaps come with warnings that are of no use to anyone.
struct Quiet;

impl DiagnosticHandler for Quiet {
    fn handle(&mut self, _: Diagnostic) {}

    fn filter(&self, _: kbvm::xkb::diagnostic::DiagnosticKind, fatal: bool) -> bool {
        fatal
    }
}

/// A key, already understood.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub key: Key,
    pub mods: Mods,
    /// What it types.
    pub text: String,
    pub shifted: Option<char>,
    pub base: Option<char>,
}

impl Stroke {
    pub fn input(&self, kind: Kind) -> Input<'_> {
        let text = if kind == Kind::Release { "" } else { &self.text };
        Input { key: self.key, mods: self.mods, kind, text, shifted: self.shifted, base: self.base }
    }
}

#[derive(Default)]
pub struct Kbd {
    table: Option<LookupTable>,
    comps: Components,
    /// The system's compose table. It is only read on the first dead key.
    compose: Option<Option<ComposeTable>>,
    state: Option<State>,
    /// Without that table: the dead key that is waiting.
    dead: Option<char>,
}

/// What composition did with a key.
enum Fed {
    /// Nothing to do with it.
    Plain,
    /// It kept it.
    Waiting,
    Text(String),
}

impl Kbd {
    /// The keymap, as Wayland sends it.
    pub fn keymap_text(&mut self, text: &[u8]) -> bool {
        let text = text.split(|b| *b == 0).next().unwrap_or(text);
        let map = Context::default().keymap_from_bytes(Quiet, None, text);
        if let Ok(m) = &map {
            self.keymap(m);
        }
        map.is_ok()
    }

    pub fn keymap(&mut self, map: &Keymap) {
        self.table = Some(map.to_builder().build_lookup_table());
    }

    pub fn set_mods(&mut self, pressed: u32, latched: u32, locked: u32, group: u32) {
        self.comps.mods_pressed = ModifierMask(pressed);
        self.comps.mods_latched = ModifierMask(latched);
        self.comps.mods_locked = ModifierMask(locked);
        self.comps.group_locked = GroupIndex(group);
        self.comps.update_effective();
    }

    /// The same, already all together (X11 sends it like this with each key).
    pub fn set_state(&mut self, mods: u32, group: u32) {
        self.comps.mods = ModifierMask(mods);
        self.comps.group = GroupIndex(group);
    }

    pub fn mods(&self) -> Mods {
        let has = |m: ModifierMask| self.comps.mods.contains(m);
        Mods {
            shift: has(ModifierMask::SHIFT),
            alt: has(ModifierMask::ALT),
            ctrl: has(ModifierMask::CONTROL),
            logo: has(ModifierMask::SUPER),
            caps: has(ModifierMask::LOCK),
            num: has(ModifierMask::NUM_LOCK),
        }
    }

    fn look(&self, code: u32, mods: ModifierMask) -> Option<(Keysym, Option<char>)> {
        let t = self.table.as_ref()?;
        let look = t.lookup(self.comps.group, mods, Keycode::from_evdev(code)).with_ctrl_transform(false);
        look.into_iter().next().map(|p| (p.keysym(), p.char()))
    }

    pub fn repeats(&self, code: u32) -> bool {
        self.table.as_ref().is_some_and(|t| t.repeats(Keycode::from_evdev(code)))
    }

    /// Key `code` (from evdev). `None`: it means nothing, or waits for the next one.
    pub fn stroke(&mut self, code: u32, kind: Kind) -> Option<Stroke> {
        let (sym, char) = self.look(code, self.comps.mods)?;
        let mods = self.mods();
        let plain = |c: Option<char>| c.filter(|c| !c.is_control());
        let mut text = plain(char).map(String::from).unwrap_or_default();
        // With Control or Super it types nothing.
        if mods.ctrl || mods.logo {
            text.clear();
        }
        let key = match special(sym) {
            Some(k) => {
                text.clear();
                k
            }
            None => {
                // The key alone: without Shift or anything.
                let (bare_sym, bare) = self.look(code, ModifierMask::NONE)?;
                match plain(bare).or(dead_char(bare_sym)).or(plain(char)) {
                    Some(c) => Key::Char(c.to_lowercase().next().unwrap_or(c)),
                    None if dead_char(sym).is_some() || sym == syms::Multi_key => Key::Char('\u{fffd}'),
                    None => return None,
                }
            }
        };
        if kind != Kind::Release && !matches!(key, Key::Modifier(_)) {
            match self.feed(sym, char) {
                Fed::Plain => {}
                Fed::Waiting => return None,
                Fed::Text(t) => {
                    return Some(Stroke {
                        key: first_char(&t),
                        mods: Mods::default(),
                        text: t,
                        shifted: None,
                        base: None,
                    });
                }
            }
        }
        if key == Key::Char('\u{fffd}') {
            return None;
        }
        let shifted = match key {
            Key::Char(_) => self.look(code, ModifierMask::SHIFT).and_then(|(_, c)| plain(c)),
            _ => None,
        };
        Some(Stroke { key, mods, text, shifted, base: us_key(code) })
    }

    /// Is there a dead key waiting?
    pub fn composing(&self) -> bool {
        self.state.is_some() || self.dead.is_some()
    }

    pub fn cancel(&mut self) {
        (self.state, self.dead) = (None, None);
    }

    fn feed(&mut self, sym: Keysym, char: Option<char>) -> Fed {
        let starts = dead_char(sym).is_some() || sym == syms::Multi_key;
        if !self.composing() && !starts {
            return Fed::Plain;
        }
        if self.compose.is_none() {
            self.compose = Some(compose_table());
        }
        if let Some(Some(t)) = &self.compose {
            let mut st = self.state.take().unwrap_or_else(|| t.create_state());
            match t.feed(&mut st, sym) {
                None => return if self.composing() { Fed::Waiting } else { Fed::Plain },
                Some(FeedResult::Pending) => {
                    self.state = Some(st);
                    return Fed::Waiting;
                }
                Some(FeedResult::Composed { string, keysym }) => {
                    let s = string.map(String::from).or_else(|| keysym?.char().map(String::from));
                    return Fed::Text(s.unwrap_or_default());
                }
                // That combination does not exist: the letter, as if nothing had happened.
                Some(FeedResult::Aborted) => return if starts { Fed::Waiting } else { Fed::Plain },
            }
        }
        let next = dead_char(sym);
        match (self.dead.take(), next.or(char)) {
            (None, _) if next.is_some() => {
                self.dead = next;
                Fed::Waiting
            }
            (Some(d), Some(c)) if next == Some(d) || c == ' ' => Fed::Text(d.into()),
            (Some(d), Some(c)) if !c.is_control() => match accent(d, c) {
                Some(x) => Fed::Text(x.into()),
                None => Fed::Text([d, c].iter().collect()),
            },
            _ => Fed::Plain,
        }
    }
}

fn first_char(t: &str) -> Key {
    let c = t.chars().next().unwrap_or(' ');
    Key::Char(c.to_lowercase().next().unwrap_or(c))
}

fn compose_table() -> Option<ComposeTable> {
    let cx = Context::default();
    let mut b = cx.compose_table_builder();
    // With no language set, the usual table.
    if matches!(cx.locale(), "" | "C" | "POSIX" | "C.UTF-8" | "C.utf8") {
        b.locale("en_US.UTF-8");
    }
    b.build(Quiet)
}

/// The keys that do not type.
#[allow(non_upper_case_globals)] // The names are the X11 ones.
fn special(sym: Keysym) -> Option<Key> {
    use syms::*;
    if (F1.0..=F35.0).contains(&sym.0) {
        return Some(Key::F((sym.0 - F1.0 + 1) as u8));
    }
    Some(match sym {
        Return | KP_Enter | ISO_Enter => Key::Enter,
        Tab | ISO_Left_Tab | KP_Tab => Key::Tab,
        BackSpace => Key::Backspace,
        Escape => Key::Escape,
        Up | KP_Up => Key::Up,
        Down | KP_Down => Key::Down,
        Left | KP_Left => Key::Left,
        Right | KP_Right => Key::Right,
        Home | KP_Home => Key::Home,
        End | KP_End => Key::End,
        Page_Up | KP_Page_Up => Key::PageUp,
        Page_Down | KP_Page_Down => Key::PageDown,
        Insert | KP_Insert => Key::Insert,
        Delete | KP_Delete => Key::Delete,
        Menu => Key::Menu,
        Print => Key::PrintScreen,
        Pause => Key::Pause,
        Caps_Lock => Key::Modifier(57358),
        Scroll_Lock => Key::Modifier(57359),
        Num_Lock => Key::Modifier(57360),
        Shift_L => Key::Modifier(57441),
        Control_L => Key::Modifier(57442),
        Alt_L => Key::Modifier(57443),
        Super_L => Key::Modifier(57444),
        Hyper_L => Key::Modifier(57445),
        Meta_L => Key::Modifier(57446),
        Shift_R => Key::Modifier(57447),
        Control_R => Key::Modifier(57448),
        Alt_R => Key::Modifier(57449),
        Super_R => Key::Modifier(57450),
        Hyper_R => Key::Modifier(57451),
        Meta_R => Key::Modifier(57452),
        ISO_Level3_Shift => Key::Modifier(57453),
        ISO_Level5_Shift => Key::Modifier(57454),
        _ => return None,
    })
}

/// What a dead key types on its own.
#[allow(non_upper_case_globals)] // The names are the X11 ones.
fn dead_char(sym: Keysym) -> Option<char> {
    use syms::*;
    Some(match sym {
        dead_acute => '´',
        dead_grave => '`',
        dead_circumflex => '^',
        dead_tilde => '~',
        dead_diaeresis => '¨',
        dead_cedilla => '¸',
        dead_abovering => '°',
        dead_caron => 'ˇ',
        dead_macron => '¯',
        dead_breve => '˘',
        dead_abovedot => '˙',
        dead_doubleacute => '˝',
        dead_ogonek => '˛',
        dead_stroke => '/',
        _ => return None,
    })
}

/// The letter with that accent.
fn accent(dead: char, c: char) -> Option<char> {
    let row = match dead {
        '´' => "aáeéiíoóuúyýcćnńsśzźlĺrŕ'´",
        '`' => "aàeèiìoòuùnǹ",
        '^' => "aâeêiîoôuûcĉgĝhĥjĵsŝwŵyŷ",
        '~' => "aãnñoõiĩuũ",
        '¨' => "aäeëiïoöuüyÿ",
        '¸' => "cçsştţ",
        '°' => "aåuů",
        'ˇ' => "cčsšzžrřeěnňdďtť",
        '¯' => "aāeēiīoōuū",
        '˘' => "aăgğuŭ",
        '˙' => "zżeėcċgġiı",
        '˝' => "oőuű",
        '˛' => "aąeęiįuų",
        '/' => "oødđlł",
        _ => return None,
    };
    let low = c.to_lowercase().next()?;
    let mut it = row.chars();
    while let (Some(from), Some(to)) = (it.next(), it.next()) {
        if from == low {
            return if low == c { Some(to) } else { to.to_uppercase().next() };
        }
    }
    None
}

/// The key in that place on a US keyboard.
fn us_key(code: u32) -> Option<char> {
    let row = |first: u32, keys: &str| keys.chars().nth(code.checked_sub(first)? as usize);
    match code {
        2..=13 => row(2, "1234567890-="),
        16..=27 => row(16, "qwertyuiop[]"),
        30..=41 => row(30, "asdfghjkl;'`"),
        43..=53 => row(43, "\\zxcvbnm,./"),
        57 => Some(' '),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small keyboard, with just enough: letters, a dead accent, AltGr and the locks.
    const MAP: &str = r#"xkb_keymap {
xkb_keycodes "t" { minimum = 8; maximum = 255;
 <ESC> = 9; <AD01> = 24; <AD11> = 34; <AC01> = 38; <AC10> = 47; <RTRN> = 36; <LFSH> = 50; <AE01> = 10; <LALT> = 64; <RALT> = 108; <LCTL> = 37; <F5> = 71; };
xkb_types "t" { virtual_modifiers LevelThree,NumLock,Alt;
 type "ONE_LEVEL" { modifiers = none; level_name[1] = "Any"; };
 type "TWO_LEVEL" { modifiers = Shift; map[Shift] = 2; level_name[1]="Base"; level_name[2]="Shift"; };
 type "ALPHABETIC" { modifiers = Shift+Lock; map[Shift]=2; map[Lock]=2; level_name[1]="Base"; level_name[2]="Caps"; };
 type "FOUR" { modifiers = Shift+Mod5; map[Shift]=2; map[Mod5]=3; map[Shift+Mod5]=4; level_name[1]="a"; level_name[2]="b"; level_name[3]="c"; level_name[4]="d"; }; };
xkb_compat "t" { interpret Any + AnyOf(all) { action = SetMods(modifiers=modMapMods); }; };
xkb_symbols "t" {
 key <ESC> { [ Escape ] }; key <RTRN> { [ Return ] }; key <F5> { [ F5 ] };
 key <AD01> { type="FOUR", [ q, Q, at, Greek_OMEGA ] };
 key <AD11> { [ dead_acute, dead_diaeresis ] };
 key <AC01> { type="ALPHABETIC", [ a, A ] };
 key <AC10> { type="ALPHABETIC", [ ntilde, Ntilde ] };
 key <AE01> { [ 1, exclam ] };
 key <LFSH> { [ Shift_L ] }; key <LALT> { [ Alt_L ] }; key <RALT> { [ ISO_Level3_Shift ] }; key <LCTL> { [ Control_L ] };
 modifier_map Shift { <LFSH> }; modifier_map Mod1 { <LALT> }; modifier_map Mod5 { <RALT> }; modifier_map Control { <LCTL> };
}; };"#;

    fn kbd() -> Kbd {
        let mut k = Kbd::default();
        assert!(k.keymap_text(MAP.as_bytes()));
        k.compose = Some(None);
        k
    }

    fn at(k: &mut Kbd, mods: u32, code: u32) -> Option<Stroke> {
        k.set_mods(mods, 0, 0, 0);
        k.stroke(code, Kind::Press)
    }

    #[test]
    fn letters_and_modifiers() {
        let mut k = kbd();
        let q = at(&mut k, 0, 16).unwrap();
        assert_eq!((q.key, q.text.as_str(), q.shifted, q.base), (Key::Char('q'), "q", Some('Q'), Some('q')));
        let q = at(&mut k, 1, 16).unwrap();
        assert_eq!((q.key, q.text.as_str(), q.mods.shift), (Key::Char('q'), "Q", true));
        // AltGr types something else and does not count as Alt.
        let q = at(&mut k, 0x80, 16).unwrap();
        assert_eq!((q.key, q.text.as_str(), q.mods.alt), (Key::Char('q'), "@", false));
        let q = at(&mut k, 4, 16).unwrap();
        assert_eq!((q.key, q.text.as_str(), q.mods.ctrl), (Key::Char('q'), "", true));
        let q = at(&mut k, 8, 16).unwrap();
        assert_eq!((q.text.as_str(), q.mods.alt), ("q", true));
        let n = at(&mut k, 0, 39).unwrap();
        assert_eq!((n.key, n.text.as_str(), n.base), (Key::Char('ñ'), "ñ", Some(';')));
        k.set_mods(0, 0, 2, 0);
        assert_eq!(k.stroke(30, Kind::Press).unwrap().text, "A");
        assert_eq!(at(&mut k, 0, 28).unwrap().key, Key::Enter);
        assert_eq!(at(&mut k, 0, 63).unwrap().key, Key::F(5));
        assert_eq!(at(&mut k, 0, 42).unwrap().key, Key::Modifier(57441));
    }

    #[test]
    fn dead_keys_without_the_system_table() {
        let mut k = kbd();
        let mut go = |keys: &[(u32, u32)]| {
            keys.iter().filter_map(|(m, c)| at(&mut k, *m, *c)).map(|s| s.text).collect::<String>()
        };
        assert_eq!(go(&[(0, 26), (0, 30)]), "á");
        assert_eq!(go(&[(0, 26), (1, 30)]), "Á");
        assert_eq!(go(&[(1, 26), (0, 30)]), "ä");
        assert_eq!(go(&[(0, 26), (0, 26)]), "´");
        assert_eq!(go(&[(0, 26), (0, 16)]), "´q");
        assert_eq!(go(&[(0, 16)]), "q");
        // Shift in the middle does not break the composition.
        assert_eq!(go(&[(0, 26), (0, 42), (1, 30)]), "Á");
    }
}
