//! Todo lo que se puede hacer desde el teclado, los menús y la paleta, con sus atajos.

use crate::config::Config;
use crate::i18n::{Lang, current, tr};
use std::collections::BTreeMap;
use termkyn_vt::keys::{Input, Key, Mods};

/// Cada cosa: nombre para el archivo, para la pantalla, ícono y atajos de fábrica.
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
    NewTab, "tab.new", "Pestaña nueva", "plus", ["ctrl+shift+t"];
    NewWindow, "window.new", "Ventana nueva", "window", ["ctrl+shift+n"];
    SplitRight, "pane.right", "Dividir a la derecha", "split-right", ["ctrl+shift+d"];
    SplitDown, "pane.down", "Dividir abajo", "split-down", ["ctrl+shift+e"];
    Close, "pane.close", "Cerrar", "close", ["ctrl+shift+w"];
    Copy, "copy", "Copiar", "copy", ["ctrl+shift+c", "ctrl+insert"];
    Paste, "paste", "Pegar", "paste", ["ctrl+shift+v"];
    PastePrimary, "paste.selection", "Pegar lo último que se seleccionó", "paste", ["shift+insert"];
    SelectAll, "select.all", "Seleccionar todo", "select", ["ctrl+shift+a"];
    Find, "find", "Buscar", "search", ["ctrl+shift+f"];
    Palette, "palette", "Buscar una acción o un comando", "bolt", ["ctrl+shift+p"];
    CopyOutput, "output.copy", "Copiar la última salida", "copy-out", ["ctrl+shift+o"];
    Links, "links", "Abrir un enlace con el teclado", "link", ["ctrl+shift+l"];
    PrevCommand, "command.prev", "Ir al comando anterior", "chevron-up", ["ctrl+shift+up"];
    NextCommand, "command.next", "Ir al comando siguiente", "chevron-down", ["ctrl+shift+down"];
    Clear, "clear", "Limpiar la pantalla", "broom", ["ctrl+shift+k"];
    Reset, "reset", "Reiniciar la terminal", "restart", [];
    ZoomPane, "pane.zoom", "Agrandar o achicar el panel", "expand", ["ctrl+shift+z"];
    Broadcast, "pane.all", "Escribir en todos los paneles", "broadcast", ["ctrl+shift+b"];
    FocusLeft, "focus.left", "Ir al panel de la izquierda", "arrow-left", ["alt+left"];
    FocusRight, "focus.right", "Ir al panel de la derecha", "arrow-right", ["alt+right"];
    FocusUp, "focus.up", "Ir al panel de arriba", "arrow-up", ["alt+up"];
    FocusDown, "focus.down", "Ir al panel de abajo", "arrow-down", ["alt+down"];
    GrowLeft, "grow.left", "Correr la división a la izquierda", "arrow-left", ["alt+shift+left"];
    GrowRight, "grow.right", "Correr la división a la derecha", "arrow-right", ["alt+shift+right"];
    GrowUp, "grow.up", "Correr la división para arriba", "arrow-up", ["alt+shift+up"];
    GrowDown, "grow.down", "Correr la división para abajo", "arrow-down", ["alt+shift+down"];
    NextTab, "tab.next", "Pestaña siguiente", "chevron-right", ["ctrl+tab", "ctrl+pagedown"];
    PrevTab, "tab.prev", "Pestaña anterior", "chevron-left", ["ctrl+shift+tab", "ctrl+pageup"];
    MoveTabRight, "tab.right", "Correr la pestaña a la derecha", "arrow-right", ["ctrl+shift+pagedown"];
    MoveTabLeft, "tab.left", "Correr la pestaña a la izquierda", "arrow-left", ["ctrl+shift+pageup"];
    RenameTab, "tab.rename", "Ponerle nombre a la pestaña", "edit", [];
    Tab1, "tab.1", "Ir a la pestaña 1", "tab", ["alt+1"];
    Tab2, "tab.2", "Ir a la pestaña 2", "tab", ["alt+2"];
    Tab3, "tab.3", "Ir a la pestaña 3", "tab", ["alt+3"];
    Tab4, "tab.4", "Ir a la pestaña 4", "tab", ["alt+4"];
    Tab5, "tab.5", "Ir a la pestaña 5", "tab", ["alt+5"];
    Tab6, "tab.6", "Ir a la pestaña 6", "tab", ["alt+6"];
    Tab7, "tab.7", "Ir a la pestaña 7", "tab", ["alt+7"];
    Tab8, "tab.8", "Ir a la pestaña 8", "tab", ["alt+8"];
    LastTab, "tab.last", "Ir a la última pestaña", "tab", ["alt+9"];
    PageUp, "scroll.pageup", "Subir una página", "chevron-up", ["shift+pageup"];
    PageDown, "scroll.pagedown", "Bajar una página", "chevron-down", ["shift+pagedown"];
    Top, "scroll.top", "Ir al principio", "chevron-up", ["shift+home"];
    Bottom, "scroll.bottom", "Ir al final", "chevron-down", ["shift+end"];
    Bigger, "text.bigger", "Letra más grande", "zoom-in", ["ctrl++", "ctrl+="];
    Smaller, "text.smaller", "Letra más chica", "zoom-out", ["ctrl+-"];
    NormalSize, "text.normal", "Tamaño normal de la letra", "text", ["ctrl+0"];
    Fullscreen, "window.full", "Pantalla completa", "fullscreen", ["f11"];
    OpenFolder, "folder", "Abrir la carpeta en el explorador", "folder", [];
    SaveText, "save", "Guardar el texto en un archivo", "download", ["ctrl+shift+s"];
    Settings, "settings", "Ajustes", "settings", ["ctrl+,"];
}

impl Action {
    pub fn parse(id: &str) -> Option<Action> {
        Action::ALL.iter().copied().find(|a| a.id() == id)
    }

    /// A qué pestaña lleva (contando desde 0).
    pub fn tab(self) -> Option<usize> {
        let n = Action::ALL.iter().position(|a| *a == self)? as isize;
        let first = Action::ALL.iter().position(|a| *a == Action::Tab1)? as isize;
        (0..8).contains(&(n - first)).then_some((n - first) as usize)
    }
}

/// Una tecla con sus modificadoras.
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
        // El signo «+» también puede ser la tecla: «ctrl++».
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

    /// Como va en el archivo.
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

    /// Como está escrito en los teclados de cada idioma.
    pub fn label(&self) -> String {
        let (ctrl, shift) = match current() {
            Lang::Es => ("Ctrl", "Mayús"),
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
            Key::Char(' ') => tr("Espacio##tecla").into(),
            Key::Char(c) => c.to_uppercase().collect(),
            Key::F(n) => format!("F{n}"),
            Key::Enter => tr("Entrar").into(),
            Key::Tab => "Tab".into(),
            Key::Backspace => tr("Retroceso").into(),
            Key::Escape => "Esc".into(),
            Key::Up => "↑".into(),
            Key::Down => "↓".into(),
            Key::Left => "←".into(),
            Key::Right => "→".into(),
            Key::Home => tr("Inicio##tecla").into(),
            Key::End => tr("Fin").into(),
            Key::PageUp => tr("RePág").into(),
            Key::PageDown => tr("AvPág").into(),
            Key::Insert => tr("Insert").into(),
            Key::Delete => tr("Supr").into(),
            Key::Menu => tr("Menú##tecla").into(),
            _ => "?".into(),
        });
        out.join("+")
    }

    /// Lo que se apretó, como atajo. `None`: una modificadora sola o algo que escribe.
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
                // Los signos y números que en este teclado van con Mayús.
                let up = Mods { shift: false, ..m };
                if !want.is_alphabetic() && m.shift && up == self.mods && same(i.shifted) {
                    return true;
                }
                // En un teclado con otro alfabeto, la tecla del mismo lugar.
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

/// Los atajos en uso.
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
        // Lo elegido gana sobre lo de fábrica.
        out.sort_by_key(|(_, a)| !own.contains_key(a.id()));
        Keymap(out)
    }

    pub fn find(&self, i: &Input) -> Option<Action> {
        self.0.iter().find(|(c, _)| c.matches(i)).map(|(_, a)| *a)
    }

    /// El atajo de una acción, para mostrarlo.
    pub fn of(&self, a: Action) -> Option<Combo> {
        self.0.iter().find(|(_, x)| *x == a).map(|(c, _)| *c)
    }

    /// Quién usa ese atajo.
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
    fn ida_y_vuelta_y_sin_choques() {
        let mut seen: Vec<(Combo, Action)> = Vec::new();
        let mut ids = std::collections::HashSet::new();
        for &a in Action::ALL {
            assert!(ids.insert(a.id()));
            assert_eq!(Action::parse(a.id()), Some(a));
            for d in a.defaults() {
                let c = Combo::parse(d).unwrap_or_else(|| panic!("{d}"));
                assert_eq!(c.text(), *d);
                if let Some((_, b)) = seen.iter().find(|(x, _)| *x == c) {
                    panic!("{d}: {a:?} y {b:?}");
                }
                seen.push((c, a));
            }
        }
        assert_eq!(Combo::parse("ctrl+nada"), None);
        assert_eq!((Action::Tab1.tab(), Action::Tab8.tab(), Action::LastTab.tab()), (Some(0), Some(7), None));
    }

    #[test]
    fn teclados_de_todas_partes() {
        let k = Keymap::new(&Config::default());
        let a = |i: &Input| k.find(i);
        assert_eq!(a(&press(Key::Char('t'), "ctrl+shift+", Some('T'), Some('t'))), Some(Action::NewTab));
        // «+» con Mayús (EE. UU.) y solo (España); «1» con Mayús (Francia).
        assert_eq!(a(&press(Key::Char('='), "ctrl+shift+", Some('+'), Some('='))), Some(Action::Bigger));
        assert_eq!(a(&press(Key::Char('+'), "ctrl+", Some('*'), Some(']'))), Some(Action::Bigger));
        assert_eq!(a(&press(Key::Char('&'), "alt+", Some('1'), Some('1'))), Some(Action::Tab1));
        // Ruso: la tecla de la «c».
        assert_eq!(a(&press(Key::Char('с'), "ctrl+shift+", Some('С'), Some('c'))), Some(Action::Copy));
        // Dvorak: manda la letra, no el lugar.
        assert_eq!(a(&press(Key::Char('j'), "ctrl+shift+", Some('J'), Some('c'))), None);
        assert_eq!(a(&press(Key::Char('c'), "ctrl+", Some('C'), Some('c'))), None);
    }

    #[test]
    fn los_propios_ganan() {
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
