//! Everything that can be done from the keyboard, menus and palette, with its shortcuts.

use crate::config::Config;
use crate::i18n::{Lang, current, tr};
use std::collections::BTreeMap;
use termkyn_vt::keys::{Input, Key, Mods};

/// Each thing: name for the file, name for the screen, icon and factory shortcuts.
macro_rules! actions {
    ($($var:ident, $id:literal, $label:expr, $glyph:literal, [$($key:literal),*];)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Action { $($var),+ }

        impl Action {
            pub const ALL: &'static [Action] = &[$(Action::$var),+];

            pub fn id(self) -> &'static str {
                match self { $(Action::$var => $id),+ }
            }

            pub fn label(self) -> &'static str {
                tr(match self { $(Action::$var => $label),+ })
            }

            pub fn glyph(self) -> &'static str {
                match self { $(Action::$var => $glyph),+ }
            }

            pub fn defaults(self) -> &'static [&'static str] {
                match self { $(Action::$var => &[$($key),*]),+ }
            }
        }
    };
}

actions! {
    NewTab, "tab.new", "New tab", "plus", ["ctrl+shift+t"];
    NewWindow, "window.new", "New window", "window", ["ctrl+shift+n"];
    SplitRight, "pane.right", "Split right", "split-right", ["ctrl+shift+d"];
    SplitDown, "pane.down", "Split down", "split-down", ["ctrl+shift+e"];
    Close, "pane.close", "Close", "close", ["ctrl+shift+w"];
    Copy, "copy", "Copy", "copy", ["ctrl+shift+c", "ctrl+insert"];
    Paste, "paste", "Paste", "paste", ["ctrl+shift+v"];
    PastePrimary, "paste.selection", "Paste the last selection", "paste", ["shift+insert"];
    SelectAll, "select.all", "Select all", "select", ["ctrl+shift+a"];
    Find, "find", "Search", "search", ["ctrl+shift+f"];
    Palette, "palette", "Find an action or a command", "bolt", ["ctrl+shift+p"];
    CopyOutput, "output.copy", "Copy the last output", "copy-out", ["ctrl+shift+o"];
    Links, "links", "Open a link with the keyboard", "link", ["ctrl+shift+l"];
    PrevCommand, "command.prev", "Go to the previous command", "chevron-up", ["ctrl+shift+up"];
    NextCommand, "command.next", "Go to the next command", "chevron-down", ["ctrl+shift+down"];
    Clear, "clear", "Clear the screen", "broom", ["ctrl+shift+k"];
    Reset, "reset", "Restart the terminal", "restart", [];
    ZoomPane, "pane.zoom", "Enlarge or restore the pane", "expand", ["ctrl+shift+z"];
    Broadcast, "pane.all", "Type in every pane", "broadcast", ["ctrl+shift+b"];
    FocusLeft, "focus.left", "Go to the pane on the left", "arrow-left", ["alt+left"];
    FocusRight, "focus.right", "Go to the pane on the right", "arrow-right", ["alt+right"];
    FocusUp, "focus.up", "Go to the pane above", "arrow-up", ["alt+up"];
    FocusDown, "focus.down", "Go to the pane below", "arrow-down", ["alt+down"];
    GrowLeft, "grow.left", "Move the divider left", "arrow-left", ["alt+shift+left"];
    GrowRight, "grow.right", "Move the divider right", "arrow-right", ["alt+shift+right"];
    GrowUp, "grow.up", "Move the divider up", "arrow-up", ["alt+shift+up"];
    GrowDown, "grow.down", "Move the divider down", "arrow-down", ["alt+shift+down"];
    NextTab, "tab.next", "Next tab", "chevron-right", ["ctrl+tab", "ctrl+pagedown"];
    PrevTab, "tab.prev", "Previous tab", "chevron-left", ["ctrl+shift+tab", "ctrl+pageup"];
    MoveTabRight, "tab.right", "Move the tab right", "arrow-right", ["ctrl+shift+pagedown"];
    MoveTabLeft, "tab.left", "Move the tab left", "arrow-left", ["ctrl+shift+pageup"];
    RenameTab, "tab.rename", "Rename the tab", "edit", [];
    Tab1, "tab.1", "Go to tab 1", "tab", ["alt+1"];
    Tab2, "tab.2", "Go to tab 2", "tab", ["alt+2"];
    Tab3, "tab.3", "Go to tab 3", "tab", ["alt+3"];
    Tab4, "tab.4", "Go to tab 4", "tab", ["alt+4"];
    Tab5, "tab.5", "Go to tab 5", "tab", ["alt+5"];
    Tab6, "tab.6", "Go to tab 6", "tab", ["alt+6"];
    Tab7, "tab.7", "Go to tab 7", "tab", ["alt+7"];
    Tab8, "tab.8", "Go to tab 8", "tab", ["alt+8"];
    LastTab, "tab.last", "Go to the last tab", "tab", ["alt+9"];
    PageUp, "scroll.pageup", "Page up", "chevron-up", ["shift+pageup"];
    PageDown, "scroll.pagedown", "Page down", "chevron-down", ["shift+pagedown"];
    Top, "scroll.top", "Go to the top", "chevron-up", ["shift+home"];
    Bottom, "scroll.bottom", "Go to the bottom", "chevron-down", ["shift+end"];
    Bigger, "text.bigger", "Larger text", "zoom-in", ["ctrl++", "ctrl+="];
    Smaller, "text.smaller", "Smaller text", "zoom-out", ["ctrl+-"];
    NormalSize, "text.normal", "Normal text size", "text", ["ctrl+0", "ctrl+alt+0"];
    Fullscreen, "window.full", "Full screen", "fullscreen", ["f11"];
    OpenFolder, "folder", "Open the folder in the file manager", "folder", [];
    SaveText, "save", "Save the text to a file", "download", ["ctrl+shift+s"];
    Settings, "settings", "Settings", "settings", ["ctrl+,"];
}

impl Action {
    pub fn parse(id: &str) -> Option<Action> {
        Action::ALL.iter().copied().find(|a| a.id() == id)
    }

    /// Which tab it goes to (counting from 0).
    pub fn tab(self) -> Option<usize> {
        let n = Action::ALL.iter().position(|a| *a == self)? as isize;
        let first = Action::ALL.iter().position(|a| *a == Action::Tab1)? as isize;
        (0..8).contains(&(n - first)).then_some((n - first) as usize)
    }
}

/// A key with its modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Combo {
    pub mods: Mods,
    pub key: Key,
}

const NAMED: &[(&str, Key)] = &[
    ("enter", Key::Enter),
    ("tab", Key::Tab),
    ("backspace", Key::Backspace),
    ("escape", Key::Escape),
    ("up", Key::Up),
    ("down", Key::Down),
    ("left", Key::Left),
    ("right", Key::Right),
    ("home", Key::Home),
    ("end", Key::End),
    ("pageup", Key::PageUp),
    ("pagedown", Key::PageDown),
    ("insert", Key::Insert),
    ("delete", Key::Delete),
    ("menu", Key::Menu),
    ("space", Key::Char(' ')),
];

impl Combo {
    pub fn parse(s: &str) -> Option<Combo> {
        let s = s.trim().to_lowercase();
        // The “+” sign can also be the key: “ctrl++”.
        let (mods, key) = match s.strip_suffix("++") {
            Some(m) => (m, "+"),
            None => s.rsplit_once('+').filter(|(_, k)| !k.is_empty()).unwrap_or(("", &s)),
        };
        let mut m = Mods::default();
        for p in mods.split('+').filter(|p| !p.is_empty()) {
            match p.trim() {
                "ctrl" => m.ctrl = true,
                "shift" => m.shift = true,
                "alt" => m.alt = true,
                "super" => m.logo = true,
                _ => return None,
            }
        }
        let key = key.trim();
        let mut it = key.chars();
        let key = match (it.next(), it.next()) {
            (Some(c), None) => Key::Char(c),
            _ => match NAMED.iter().find(|(n, _)| *n == key) {
                Some((_, k)) => *k,
                None => Key::F(key.strip_prefix('f')?.parse().ok().filter(|n| (1..=24).contains(n))?),
            },
        };
        Some(Combo { mods: m, key })
    }

    /// As it goes in the file.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for (on, n) in [
            (self.mods.ctrl, "ctrl+"),
            (self.mods.alt, "alt+"),
            (self.mods.shift, "shift+"),
            (self.mods.logo, "super+"),
        ] {
            out.push_str(if on { n } else { "" });
        }
        match self.key {
            Key::F(n) => out.push_str(&format!("f{n}")),
            k => match NAMED.iter().find(|(_, x)| *x == k) {
                Some((n, _)) => out.push_str(n),
                None => {
                    if let Key::Char(c) = k {
                        out.push(c);
                    }
                }
            },
        }
        out
    }

    /// As it is written on the keyboards of each language.
    pub fn label(&self) -> String {
        let (ctrl, shift) = match current() {
            Lang::Es => ("Ctrl", "Shift"),
            Lang::En | Lang::Pt => ("Ctrl", "Shift"),
            Lang::Fr => ("Ctrl", "Maj"),
            Lang::De => ("Strg", "Umschalt"),
            Lang::It => ("Ctrl", "Maiusc"),
        };
        let mut out: Vec<String> = Vec::new();
        for (on, n) in
            [(self.mods.ctrl, ctrl), (self.mods.alt, "Alt"), (self.mods.shift, shift), (self.mods.logo, "Super")]
        {
            if on {
                out.push(n.into());
            }
        }
        out.push(match self.key {
            Key::Char(' ') => tr("Space##key").into(),
            Key::Char(c) => c.to_uppercase().collect(),
            Key::F(n) => format!("F{n}"),
            Key::Enter => tr("Enter").into(),
            Key::Tab => "Tab".into(),
            Key::Backspace => tr("Backspace").into(),
            Key::Escape => "Esc".into(),
            Key::Up => "↑".into(),
            Key::Down => "↓".into(),
            Key::Left => "←".into(),
            Key::Right => "→".into(),
            Key::Home => tr("Home##key").into(),
            Key::End => tr("End").into(),
            Key::PageUp => tr("PgUp").into(),
            Key::PageDown => tr("PgDn").into(),
            Key::Insert => tr("Insert").into(),
            Key::Delete => tr("Del").into(),
            Key::Menu => tr("Menu").into(),
            _ => "?".into(),
        });
        out.join("+")
    }

    /// What was pressed, as a shortcut. `None`: a lone modifier or something that types.
    pub fn of(i: &Input) -> Option<Combo> {
        if matches!(i.key, Key::Modifier(_)) {
            return None;
        }
        let key = match i.key {
            Key::Char(c) if !c.is_ascii() => Key::Char(i.base.unwrap_or(c)),
            k => k,
        };
        let mods = Mods { caps: false, num: false, ..i.mods };
        Some(Combo { mods, key })
    }

    fn matches(&self, i: &Input) -> bool {
        let m = Mods { caps: false, num: false, ..i.mods };
        match (self.key, i.key) {
            (Key::Char(want), Key::Char(c)) => {
                let same = |k: Option<char>| k.is_some_and(|k| k.to_lowercase().eq(want.to_lowercase()));
                if m == self.mods && same(Some(c)) {
                    return true;
                }
                // The signs and numbers that take Shift on this keyboard.
                let up = Mods { shift: false, ..m };
                if !want.is_alphabetic() && m.shift && up == self.mods && same(i.shifted) {
                    return true;
                }
                // On a keyboard with another alphabet, the key in the same place.
                m == self.mods && !c.is_ascii() && !c.is_lowercase_latin() && same(i.base)
                    || m == self.mods && want.is_ascii_digit() && same(i.base)
            }
            (a, b) => a == b && m == self.mods,
        }
    }
}

trait Latin {
    fn is_lowercase_latin(&self) -> bool;
}

impl Latin for char {
    fn is_lowercase_latin(&self) -> bool {
        matches!(*self, 'a'..='z' | 'ß'..='ÿ')
    }
}

/// The shortcuts in use.
#[derive(Clone, Debug, Default)]
pub struct Keymap(Vec<(Combo, Action)>);

impl Keymap {
    pub fn new(cfg: &Config) -> Keymap {
        Keymap::from(&cfg.keys)
    }

    fn from(own: &BTreeMap<String, String>) -> Keymap {
        let mut out = Vec::new();
        for &a in Action::ALL {
            match own.get(a.id()) {
                Some(s) => out.extend(s.split_whitespace().filter_map(Combo::parse).map(|c| (c, a))),
                None => out.extend(a.defaults().iter().filter_map(|s| Combo::parse(s)).map(|c| (c, a))),
            }
        }
        // What was chosen wins over the factory ones.
        out.sort_by_key(|(_, a)| !own.contains_key(a.id()));
        Keymap(out)
    }

    pub fn find(&self, i: &Input) -> Option<Action> {
        self.0.iter().find(|(c, _)| c.matches(i)).map(|(_, a)| *a)
    }

    /// The shortcut of an action, to show it.
    pub fn of(&self, a: Action) -> Option<Combo> {
        self.0.iter().find(|(_, x)| *x == a).map(|(c, _)| *c)
    }

    /// Who uses that shortcut.
    pub fn owner(&self, c: &Combo) -> Option<Action> {
        self.0.iter().find(|(x, _)| x == c).map(|(_, a)| *a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use termkyn_vt::keys::Kind;

    fn press(key: Key, mods: &str, shifted: Option<char>, base: Option<char>) -> Input<'static> {
        let mods = Combo::parse(&format!("{mods}a")).unwrap().mods;
        Input { key, mods, kind: Kind::Press, text: "", shifted, base }
    }

    #[test]
    fn round_trip_without_clashes() {
        let mut seen: Vec<(Combo, Action)> = Vec::new();
        let mut ids = std::collections::HashSet::new();
        for &a in Action::ALL {
            assert!(ids.insert(a.id()));
            assert_eq!(Action::parse(a.id()), Some(a));
            for d in a.defaults() {
                let c = Combo::parse(d).unwrap_or_else(|| panic!("{d}"));
                assert_eq!(c.text(), *d);
                if let Some((_, b)) = seen.iter().find(|(x, _)| *x == c) {
                    panic!("{d}: {a:?} and {b:?}");
                }
                seen.push((c, a));
            }
        }
        assert_eq!(Combo::parse("ctrl+nothing"), None);
        assert_eq!((Action::Tab1.tab(), Action::Tab8.tab(), Action::LastTab.tab()), (Some(0), Some(7), None));
    }

    #[test]
    fn keyboards_from_everywhere() {
        let k = Keymap::new(&Config::default());
        let a = |i: &Input| k.find(i);
        assert_eq!(a(&press(Key::Char('t'), "ctrl+shift+", Some('T'), Some('t'))), Some(Action::NewTab));
        // “+” with Shift (US) and alone (Spain); “1” with Shift (France).
        assert_eq!(a(&press(Key::Char('='), "ctrl+shift+", Some('+'), Some('='))), Some(Action::Bigger));
        assert_eq!(a(&press(Key::Char('+'), "ctrl+", Some('*'), Some(']'))), Some(Action::Bigger));
        assert_eq!(a(&press(Key::Char('&'), "alt+", Some('1'), Some('1'))), Some(Action::Tab1));
        // Russian: the “c” key.
        assert_eq!(a(&press(Key::Char('с'), "ctrl+shift+", Some('С'), Some('c'))), Some(Action::Copy));
        // Dvorak: the letter rules, not the place.
        assert_eq!(a(&press(Key::Char('j'), "ctrl+shift+", Some('J'), Some('c'))), None);
        assert_eq!(a(&press(Key::Char('c'), "ctrl+", Some('C'), Some('c'))), None);
    }

    #[test]
    fn own_shortcuts_win() {
        let mut c = Config::default();
        c.keys.insert("find".into(), "ctrl+shift+t ctrl+g".into());
        c.keys.insert("copy".into(), String::new());
        let k = Keymap::new(&c);
        assert_eq!(k.find(&press(Key::Char('t'), "ctrl+shift+", None, None)), Some(Action::Find));
        assert_eq!(k.find(&press(Key::Char('g'), "ctrl+", None, None)), Some(Action::Find));
        assert_eq!(k.of(Action::Copy), None);
        assert_eq!(k.owner(&Combo::parse("ctrl+g").unwrap()), Some(Action::Find));
    }
}
