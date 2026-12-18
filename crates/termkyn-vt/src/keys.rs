//! Qué bytes manda cada tecla y cada movimiento del mouse: la forma de siempre (xterm), la de
//! `modifyOtherKeys` y la de Kitty.

use crate::term::{Modes, MouseEncoding, MouseMode};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Mods {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
    pub logo: bool,
    pub caps: bool,
    pub num: bool,
}

impl Mods {
    /// Ninguno de los que cambian lo que hace una tecla (las trabas no cuentan).
    pub fn none(self) -> bool {
        !(self.shift || self.alt || self.ctrl || self.logo)
    }

    fn bits(self, locks: bool) -> u8 {
        u8::from(self.shift)
            | u8::from(self.alt) << 1
            | u8::from(self.ctrl) << 2
            | u8::from(self.logo) << 3
            | u8::from(self.caps && locks) << 6
            | u8::from(self.num && locks) << 7
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Key {
    /// La tecla sin Mayús: `a`, `1`, `ñ`…
    Char(char),
    Enter,
    Tab,
    Backspace,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    F(u8),
    Menu,
    PrintScreen,
    Pause,
    /// Una modificadora sola, con su número en el protocolo de Kitty.
    Modifier(u16),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Kind {
    #[default]
    Press,
    Repeat,
    Release,
}

/// Una tecla, como llegó.
#[derive(Clone, Debug)]
pub struct Input<'a> {
    pub key: Key,
    pub mods: Mods,
    pub kind: Kind,
    /// Lo que escribe (vacío si nada, o con Ctrl).
    pub text: &'a str,
    /// La misma tecla con Mayús, y la que sería en un teclado de EE. UU. (para los atajos en
    /// teclados con otras letras).
    pub shifted: Option<char>,
    pub base: Option<char>,
}

/// El carácter de control de Ctrl+`c`.
fn ctrl_byte(c: char) -> Option<u8> {
    Some(match c.to_ascii_lowercase() {
        c @ 'a'..='z' => c as u8 & 0x1f,
        ' ' | '2' | '@' => 0,
        '3' | '[' | '{' => 0x1b,
        '4' | '\\' | '|' => 0x1c,
        '5' | ']' | '}' => 0x1d,
        '6' | '^' | '~' | '`' => 0x1e,
        '7' | '/' | '_' | '-' => 0x1f,
        '8' | '?' => 0x7f,
        _ => return None,
    })
}

/// Cómo se mandan las teclas que no escriben: el número y la letra del final.
fn special(key: Key) -> Option<(u16, char)> {
    Some(match key {
        Key::Up => (1, 'A'),
        Key::Down => (1, 'B'),
        Key::Right => (1, 'C'),
        Key::Left => (1, 'D'),
        Key::Home => (1, 'H'),
        Key::End => (1, 'F'),
        Key::Insert => (2, '~'),
        Key::Delete => (3, '~'),
        Key::PageUp => (5, '~'),
        Key::PageDown => (6, '~'),
        Key::F(n @ 1..=4) => (1, (b'P' + n - 1) as char),
        Key::F(n @ 5..=20) => {
            let t = [15, 17, 18, 19, 20, 21, 23, 24, 25, 26, 28, 29, 31, 32, 33, 34];
            (t[usize::from(n) - 5], '~')
        }
        Key::Menu => (29, '~'),
        _ => return None,
    })
}

/// Los bytes de una tecla. Vacío: no manda nada.
pub fn encode(i: &Input, modes: &Modes, flags: u8) -> Vec<u8> {
    if flags != 0 { kitty(i, modes, flags) } else { legacy(i, modes) }
}

fn legacy(i: &Input, modes: &Modes) -> Vec<u8> {
    if i.kind == Kind::Release {
        return Vec::new();
    }
    let m = i.mods;
    let mut out = Vec::new();
    if let Some((n, end)) = special(i.key) {
        let bits = m.bits(false) + 1;
        let s = if bits > 1 {
            format!("\x1b[{n};{bits}{end}")
        } else if end == '~' {
            format!("\x1b[{n}~")
        } else if matches!(i.key, Key::F(_)) || modes.app_cursor {
            format!("\x1bO{end}")
        } else {
            format!("\x1b[{end}")
        };
        return s.into_bytes();
    }
    let other = |code: u32| format!("\x1b[27;{};{code}~", m.bits(false) + 1).into_bytes();
    let esc = |b: &[u8]| if m.alt { [&[0x1b], b].concat() } else { b.to_vec() };
    match i.key {
        Key::Enter if modes.other_keys >= 2 && !m.none() => other(13),
        Key::Enter if modes.newline => esc(b"\r\n"),
        Key::Enter => esc(b"\r"),
        Key::Tab if modes.other_keys >= 2 && !m.none() && !(m.shift && !m.ctrl && !m.alt) => other(9),
        Key::Tab if m.shift => esc(b"\x1b[Z"),
        Key::Tab => esc(b"\t"),
        Key::Backspace if modes.other_keys >= 2 && !m.none() => other(127),
        Key::Backspace => esc(if m.ctrl { &[8] } else { &[0x7f] }),
        Key::Escape => esc(&[0x1b]),
        Key::Char(c) => {
            if m.ctrl {
                // En otro alfabeto, Ctrl+С (cirílica) es Ctrl+C.
                let b = ctrl_byte(c).or_else(|| if c.is_ascii() { None } else { i.base.and_then(ctrl_byte) });
                let known = b.is_some() && !m.shift;
                if modes.other_keys >= 2 || modes.other_keys == 1 && !known {
                    return other(i.shifted.filter(|_| m.shift).unwrap_or(c) as u32);
                }
                match b {
                    Some(b) => out.extend(esc(&[b])),
                    None if !i.text.is_empty() => out.extend(esc(i.text.as_bytes())),
                    None => out.extend(esc(c.to_string().as_bytes())),
                }
                out
            } else if modes.other_keys >= 2 && m.alt {
                other(i.shifted.filter(|_| m.shift).unwrap_or(c) as u32)
            } else {
                esc(i.text.as_bytes())
            }
        }
        _ => out,
    }
}

/// El número de la tecla en el protocolo de Kitty.
fn code(key: Key) -> Option<u32> {
    Some(match key {
        Key::Char(c) => c as u32,
        Key::Enter => 13,
        Key::Tab => 9,
        Key::Backspace => 127,
        Key::Escape => 27,
        Key::PrintScreen => 57361,
        Key::Pause => 57362,
        Key::Menu => 57363,
        Key::F(n @ 13..=35) => 57376 + u32::from(n) - 13,
        Key::Modifier(n) => u32::from(n),
        _ => return None,
    })
}

fn kitty(i: &Input, modes: &Modes, flags: u8) -> Vec<u8> {
    let (events, alternates, all, with_text) = (flags & 2 != 0, flags & 4 != 0, flags & 8 != 0, flags & 16 != 0);
    if i.kind == Kind::Release && !events {
        return Vec::new();
    }
    let m = i.mods;
    let plain = matches!(i.key, Key::Enter | Key::Tab | Key::Backspace);
    if !all {
        if matches!(i.key, Key::Modifier(_)) {
            return Vec::new();
        }
        // Lo que escribe se manda como siempre.
        let writes = !i.text.is_empty() && !m.ctrl && !m.alt && !m.logo;
        if writes || plain && m.none() {
            return if i.kind == Kind::Release { Vec::new() } else { legacy(i, modes) };
        }
    }
    let event = match i.kind {
        Kind::Repeat if events => ":2",
        Kind::Release => ":3",
        _ => "",
    };
    let bits = u16::from(m.bits(all)) + 1;
    let mods = |need: bool| {
        if bits > 1 || !event.is_empty() || need { format!(";{bits}{event}") } else { String::new() }
    };
    if !matches!(i.key, Key::Menu | Key::F(13..))
        && let Some((n, end)) = special(i.key)
    {
        // F3 va como «13~»: «CSI R» es la respuesta de dónde está el cursor.
        let (n, end) = if i.key == Key::F(3) { (13, '~') } else { (n, end) };
        let ms = mods(false);
        let n = if n == 1 && ms.is_empty() { String::new() } else { n.to_string() };
        return format!("\x1b[{n}{ms}{end}").into_bytes();
    }
    let Some(c) = code(i.key) else { return Vec::new() };
    let mut s = format!("\x1b[{c}");
    if alternates && let Key::Char(ch) = i.key {
        let sh = i.shifted.filter(|s| m.shift && *s != ch);
        let base = i.base.filter(|b| *b != ch);
        if let Some(v) = sh {
            s += &format!(":{}", v as u32);
        }
        if let Some(v) = base {
            s += &format!("{}:{}", if sh.is_none() { ":" } else { "" }, v as u32);
        }
    }
    let text: Vec<String> = if with_text && all && i.kind != Kind::Release {
        i.text.chars().filter(|c| !c.is_control()).map(|c| (c as u32).to_string()).collect()
    } else {
        Vec::new()
    };
    s += &mods(!text.is_empty());
    if !text.is_empty() {
        s += &format!(";{}", text.join(":"));
    }
    s.push('u');
    s.into_bytes()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Button {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
    Back,
    Forward,
}

/// Qué hizo el mouse.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mouse {
    Press(Button),
    Release(Button),
    /// Se movió, con un botón apretado o sin ninguno.
    Move(Option<Button>),
}

/// Los bytes de algo del mouse en la celda `cell` (desde 0) y el píxel `px`. Vacío: el programa
/// no lo pidió.
pub fn mouse(what: Mouse, mods: Mods, cell: (usize, usize), px: (usize, usize), modes: &Modes) -> Vec<u8> {
    let wanted = match (modes.mouse, what) {
        (MouseMode::Off, _) => false,
        (MouseMode::Press, Mouse::Press(_)) => true,
        (MouseMode::Press, _) => false,
        (_, Mouse::Press(_) | Mouse::Release(_)) => true,
        (MouseMode::Click, Mouse::Move(_)) => false,
        (MouseMode::Drag, Mouse::Move(b)) => b.is_some(),
        (MouseMode::Motion, Mouse::Move(_)) => true,
    };
    if !wanted {
        return Vec::new();
    }
    let number = |b: Button| match b {
        Button::Left => 0,
        Button::Middle => 1,
        Button::Right => 2,
        Button::WheelUp => 64,
        Button::WheelDown => 65,
        Button::WheelLeft => 66,
        Button::WheelRight => 67,
        Button::Back => 128,
        Button::Forward => 129,
    };
    let (mut b, release) = match what {
        Mouse::Press(b) => (number(b), false),
        Mouse::Release(b) => (number(b), true),
        Mouse::Move(b) => (b.map_or(3, number) + 32, false),
    };
    if modes.mouse != MouseMode::Press {
        b += u32::from(mods.shift) * 4 + u32::from(mods.alt) * 8 + u32::from(mods.ctrl) * 16;
    }
    let (x, y) = if modes.encoding == MouseEncoding::Pixels { px } else { cell };
    let (x, y) = (x + 1, y + 1);
    match modes.encoding {
        MouseEncoding::Sgr | MouseEncoding::Pixels => {
            format!("\x1b[<{b};{x};{y}{}", if release { 'm' } else { 'M' }).into_bytes()
        }
        MouseEncoding::Urxvt => {
            let b = if release { b | 3 } else { b };
            format!("\x1b[{};{x};{y}M", b + 32).into_bytes()
        }
        MouseEncoding::X10 | MouseEncoding::Utf8 => {
            let b = if release { b & !3 | 3 } else { b };
            let mut out = b"\x1b[M".to_vec();
            for v in [b as usize, x, y] {
                let v = v + 32;
                if modes.encoding == MouseEncoding::Utf8 {
                    let c = char::from_u32(v.min(2047) as u32).unwrap_or(' ');
                    out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                } else {
                    // Más allá de la columna 223 no hay forma de decirlo.
                    out.push(v.min(255) as u8);
                }
            }
            out
        }
    }
}

/// Lo que se pega. Sin los controles que podrían ejecutar algo por su cuenta.
pub fn paste(text: &str, modes: &Modes) -> Vec<u8> {
    let mut s = String::with_capacity(text.len() + 12);
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\r' => {
                if it.peek() == Some(&'\n') {
                    it.next();
                }
                s.push('\r');
            }
            '\n' => s.push('\r'),
            '\t' => s.push(c),
            c if c.is_control() => {}
            c => s.push(c),
        }
    }
    if modes.paste {
        // Adentro de los corchetes, los renglones van tal cual.
        format!("\x1b[200~{}\x1b[201~", s.replace('\r', "\n")).into_bytes()
    } else {
        s.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: Key, mods: &str, text: &str) -> Input<'static> {
        let m = Mods {
            shift: mods.contains('s'),
            alt: mods.contains('a'),
            ctrl: mods.contains('c'),
            logo: mods.contains('l'),
            ..Mods::default()
        };
        Input { key, mods: m, kind: Kind::Press, text: text.to_string().leak(), shifted: None, base: None }
    }

    fn enc(i: &Input, modes: &Modes, flags: u8) -> String {
        String::from_utf8(encode(i, modes, flags)).unwrap().replace('\x1b', "^")
    }

    #[test]
    fn de_siempre() {
        let m = Modes::default();
        let app = Modes { app_cursor: true, ..m };
        for (i, want) in [
            (key(Key::Char('a'), "", "a"), "a"),
            (key(Key::Char('ñ'), "a", "ñ"), "^ñ"),
            (key(Key::Char('c'), "c", ""), "\x03"),
            (key(Key::Char(' '), "c", ""), "\0"),
            (key(Key::Char('x'), "ca", ""), "^\x18"),
            (key(Key::Enter, "", "\r"), "\r"),
            (key(Key::Enter, "a", "\r"), "^\r"),
            (key(Key::Tab, "s", ""), "^[Z"),
            (key(Key::Backspace, "", ""), "\x7f"),
            (key(Key::Backspace, "c", ""), "\x08"),
            (key(Key::Up, "", ""), "^[A"),
            (key(Key::Right, "c", ""), "^[1;5C"),
            (key(Key::Delete, "s", ""), "^[3;2~"),
            (key(Key::F(1), "", ""), "^OP"),
            (key(Key::F(5), "c", ""), "^[15;5~"),
            (key(Key::F(12), "", ""), "^[24~"),
            (key(Key::Modifier(57441), "s", ""), ""),
        ] {
            assert_eq!(enc(&i, &m, 0), want, "{i:?}");
        }
        assert_eq!(enc(&key(Key::Up, "", ""), &app, 0), "^OA");
        let mut release = key(Key::Char('a'), "", "a");
        release.kind = Kind::Release;
        assert_eq!(enc(&release, &m, 0), "");
        // Un teclado ruso: Ctrl+С.
        let mut ru = key(Key::Char('с'), "c", "");
        ru.base = Some('c');
        assert_eq!(enc(&ru, &m, 0), "\x03");
    }

    #[test]
    fn otras_teclas() {
        let m = Modes { other_keys: 2, ..Modes::default() };
        assert_eq!(enc(&key(Key::Enter, "s", ""), &m, 0), "^[27;2;13~");
        assert_eq!(enc(&key(Key::Char('i'), "c", ""), &m, 0), "^[27;5;105~");
        let m = Modes { other_keys: 1, ..Modes::default() };
        assert_eq!(enc(&key(Key::Char('c'), "c", ""), &m, 0), "\x03");
        assert_eq!(enc(&key(Key::Char('.'), "c", ""), &m, 0), "^[27;5;46~");
    }

    #[test]
    fn de_kitty() {
        let m = Modes::default();
        for (i, flags, want) in [
            (key(Key::Char('a'), "", "a"), 1, "a"),
            (key(Key::Char('a'), "c", ""), 1, "^[97;5u"),
            (key(Key::Escape, "", ""), 1, "^[27u"),
            (key(Key::Enter, "", ""), 1, "\r"),
            (key(Key::Enter, "s", ""), 1, "^[13;2u"),
            (key(Key::Up, "", ""), 1, "^[A"),
            (key(Key::Up, "c", ""), 1, "^[1;5A"),
            (key(Key::F(3), "", ""), 1, "^[13~"),
            (key(Key::Char('a'), "", "a"), 8, "^[97u"),
            (key(Key::Char('a'), "", "a"), 8 | 16, "^[97;1;97u"),
            (key(Key::Modifier(57441), "s", ""), 8, "^[57441;2u"),
            (key(Key::Modifier(57441), "s", ""), 1, ""),
        ] {
            assert_eq!(enc(&i, &m, flags), want, "{i:?} {flags}");
        }
        let mut i = key(Key::Char('a'), "cs", "");
        (i.shifted, i.kind) = (Some('A'), Kind::Release);
        assert_eq!(enc(&i, &m, 7), "^[97:65;6:3u");
        assert_eq!(enc(&i, &m, 1), "");
        let mut ru = key(Key::Char('с'), "c", "");
        ru.base = Some('c');
        assert_eq!(enc(&ru, &m, 5), "^[1089::99;5u");
    }

    #[test]
    fn el_mouse() {
        let mk = |mouse, encoding| Modes { mouse, encoding, ..Modes::default() };
        let s = |w, modes: &Modes| {
            String::from_utf8_lossy(&mouse(w, Mods::default(), (4, 9), (70, 80), modes)).replace('\x1b', "^")
        };
        let sgr = mk(MouseMode::Drag, MouseEncoding::Sgr);
        assert_eq!(s(Mouse::Press(Button::Left), &sgr), "^[<0;5;10M");
        assert_eq!(s(Mouse::Release(Button::Right), &sgr), "^[<2;5;10m");
        assert_eq!(s(Mouse::Move(Some(Button::Left)), &sgr), "^[<32;5;10M");
        assert_eq!(s(Mouse::Move(None), &sgr), "");
        assert_eq!(s(Mouse::Press(Button::WheelUp), &mk(MouseMode::Motion, MouseEncoding::Pixels)), "^[<64;71;81M");
        assert_eq!(s(Mouse::Release(Button::Left), &mk(MouseMode::Click, MouseEncoding::X10)), "^[M#%*");
        assert_eq!(s(Mouse::Press(Button::Left), &mk(MouseMode::Off, MouseEncoding::Sgr)), "");
    }

    #[test]
    fn pegar() {
        let m = Modes::default();
        assert_eq!(paste("a\r\nb\nc\x1b[201~d\x03", &m), b"a\rb\rc[201~d");
        let m = Modes { paste: true, ..m };
        assert_eq!(paste("a\nb\x1b[201~", &m), b"\x1b[200~a\nb[201~\x1b[201~");
    }
}
