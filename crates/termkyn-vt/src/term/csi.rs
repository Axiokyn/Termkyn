//! CSI orders: moving the cursor, erasing, colors, modes and queries.

use super::*;
use crate::cell::Underline;

impl Core {
    pub(super) fn do_csi(&mut self, p: &Params, prefix: u8, inter: &[u8], last: u8) {
        let n = usize::from(p.get(0, 1));
        match (prefix, inter, last) {
            (0, b"", b'A') => {
                let min = if self.y >= self.top { self.top } else { 0 };
                self.y = self.y.saturating_sub(n).max(min);
                self.pending = false;
            }
            (0, b"", b'B' | b'e') => {
                let max = if self.y <= self.bottom { self.bottom } else { self.rows() - 1 };
                self.y = (self.y + n).min(max);
                self.pending = false;
            }
            (0, b"", b'C' | b'a') => {
                self.x = (self.x + n).min(self.cols() - 1);
                self.pending = false;
            }
            (0, b"", b'D') => {
                self.x = self.x.saturating_sub(n);
                self.pending = false;
            }
            (0, b"", b'E' | b'F') => {
                self.do_csi(p, 0, b"", if last == b'E' { b'B' } else { b'A' });
                self.x = 0;
            }
            (0, b"", b'G' | b'`') => {
                self.x = (n - 1).min(self.cols() - 1);
                self.pending = false;
            }
            (0, b"", b'd') => self.goto(self.x, n - 1),
            (0, b"", b'H' | b'f') => self.goto(usize::from(p.get(1, 1)) - 1, n - 1),
            (0, b"", b'I') => (0..n.min(self.cols())).for_each(|_| self.control(9)),
            (0, b"", b'Z') => {
                for _ in 0..n.min(self.cols()) {
                    self.x = (0..self.x).rev().find(|&x| self.tabs[x]).unwrap_or(0);
                }
                self.pending = false;
            }
            (0, b"", b'g') => match p.raw(0) {
                0 => self.tabs[self.x] = false,
                3 => self.tabs.fill(false),
                _ => {}
            },
            (0 | b'?', b"", b'J') => self.erase_display(p.raw(0)),
            (0 | b'?', b"", b'K') => {
                let (x, cols, blank) = (self.x, self.cols(), self.blank());
                match p.raw(0) {
                    0 => self.grid.erase(self.y, x, cols, blank),
                    1 => self.grid.erase(self.y, 0, x + 1, blank),
                    2 => self.grid.erase(self.y, 0, cols, blank),
                    _ => {}
                }
                self.pending = false;
            }
            (0, b"", b'X') => {
                let blank = self.blank();
                self.grid.erase(self.y, self.x, self.x + n, blank);
                self.pending = false;
            }
            (0, b"", b'@' | b'P') => {
                let (x, y, cols, blank) = (self.x, self.y, self.cols(), self.blank());
                let n = n.min(cols - x);
                let row = self.grid.row_mut(y);
                split_wide(&mut row.cells, x);
                if last == b'@' {
                    split_wide(&mut row.cells, cols - n);
                    row.cells.copy_within(x..cols - n, x + n);
                    row.cells[x..x + n].fill(blank);
                } else {
                    split_wide(&mut row.cells, x + n);
                    row.cells.copy_within(x + n.., x);
                    row.cells[cols - n..].fill(blank);
                }
                self.pending = false;
            }
            (0, b"", b'L' | b'M') if (self.top..=self.bottom).contains(&self.y) => {
                let blank = self.blank();
                if last == b'L' {
                    self.grid.scroll_down(self.y, self.bottom, n, blank);
                } else {
                    self.grid.scroll_up(self.y, self.bottom, n, blank, false);
                }
                self.x = 0;
                self.pending = false;
            }
            (0, b"", b'S') => self.scroll_up(n),
            (0, b"", b'T') => {
                let blank = self.blank();
                self.grid.scroll_down(self.top, self.bottom, n, blank);
            }
            (0, b"", b'b') => {
                if let Some(c) = self.last {
                    let w = width(c);
                    (0..n.min(self.cols() * self.rows())).for_each(|_| self.put(c, w));
                }
            }
            (0, b"", b'm') => self.sgr(p),
            (b'>', b"", b'm') => {
                if p.raw(0) == 4 {
                    self.modes.other_keys = p.raw(1).min(2) as u8;
                } else if p.is_empty() {
                    self.modes.other_keys = 0;
                }
            }
            (b'>', b"", b'n') if p.raw(0) == 4 => self.modes.other_keys = 0,
            (b'?', b"", b'm') if p.raw(0) == 4 => {
                let s = format!("\x1b[>4;{}m", self.modes.other_keys);
                self.say(&s);
            }
            (0, b"", b'r') => {
                let top = usize::from(p.get(0, 1)) - 1;
                let bottom = usize::from(p.get(1, self.rows() as u16)).min(self.rows()) - 1;
                if top < bottom {
                    (self.top, self.bottom) = (top, bottom);
                    self.goto(0, 0);
                }
            }
            (0, b"", b's') => self.save_cursor(),
            (0, b"", b'u') => self.restore_cursor(),
            (0, b"", b'h' | b'l') => {
                for i in 0..p.len() {
                    match p.raw(i) {
                        4 => self.modes.insert = last == b'h',
                        20 => self.modes.newline = last == b'h',
                        _ => {}
                    }
                }
            }
            (b'?', b"", b'h' | b'l') => (0..p.len()).for_each(|i| self.set_mode(p.raw(i), last == b'h')),
            (b'?', b"$", b'p') => {
                let m = p.raw(0);
                let v = self.mode(m);
                self.say(&format!("\x1b[?{m};{v}$y"));
            }
            (0, b"$", b'p') => {
                let m = p.raw(0);
                let v = match m {
                    4 => 2 - u8::from(self.modes.insert),
                    20 => 2 - u8::from(self.modes.newline),
                    _ => 0,
                };
                self.say(&format!("\x1b[{m};{v}$y"));
            }
            (0, b"", b'c') if p.raw(0) == 0 => self.device(),
            (b'>', b"", b'c') if p.raw(0) == 0 => self.say("\x1b[>1;10000;0c"),
            (b'=', b"", b'c') if p.raw(0) == 0 => self.say("\x1bP!|00000000\x1b\\"),
            (b'>', b"", b'q') if p.raw(0) == 0 => {
                self.say(concat!("\x1bP>|Termkyn ", env!("CARGO_PKG_VERSION"), "\x1b\\"));
            }
            (0, b"", b'n') => match p.raw(0) {
                5 => self.say("\x1b[0n"),
                6 => {
                    let y = if self.modes.origin { self.y.saturating_sub(self.top) } else { self.y };
                    self.say(&format!("\x1b[{};{}R", y + 1, self.x + 1));
                }
                _ => {}
            },
            (b'?', b"", b'n') => match p.raw(0) {
                6 => self.say(&format!("\x1b[?{};{}R", self.y + 1, self.x + 1)),
                996 => self.report_scheme(),
                _ => {}
            },
            (0, b" ", b'q') => {
                let (shape, blink) = match p.raw(0) {
                    0 => (None, None),
                    v @ 1..=6 => (
                        Some(match v {
                            1 | 2 => CursorShape::Block,
                            3 | 4 => CursorShape::Underline,
                            _ => CursorShape::Bar,
                        }),
                        Some(v % 2 == 1),
                    ),
                    _ => return,
                };
                (self.modes.shape, self.modes.blink) = (shape, blink);
            }
            (0, b"!", b'p') => {
                // Soft reset: modes and style, without touching what is written.
                let keep = self.modes;
                self.modes =
                    Modes { paste: keep.paste, mouse: keep.mouse, encoding: keep.encoding, ..Modes::default() };
                (self.top, self.bottom) = (0, self.rows() - 1);
                self.pen = Cell::default();
                self.pen_extra = Extra::default();
                (self.sets, self.gl) = ([false; 4], 0);
                self.saved = Saved::default();
                self.kitty.clear();
                self.pending = false;
            }
            (0, b"", b't') => self.window_op(p),
            (b'?', b"", b'u') => {
                let f = self.kitty_flags();
                self.say(&format!("\x1b[?{f}u"));
            }
            (b'>', b"", b'u') => {
                if self.kitty.len() >= 32 {
                    self.kitty.remove(0);
                }
                self.kitty.push(p.raw(0) as u8 & 31);
            }
            (b'<', b"", b'u') => {
                let keep = self.kitty.len().saturating_sub(n);
                self.kitty.truncate(keep);
            }
            (b'=', b"", b'u') => {
                let (f, cur) = (p.raw(0) as u8 & 31, self.kitty_flags());
                let v = match p.get(1, 1) {
                    1 => f,
                    2 => cur | f,
                    _ => cur & !f,
                };
                match self.kitty.last_mut() {
                    Some(l) => *l = v,
                    None => self.kitty.push(v),
                }
            }
            _ => {}
        }
    }

    fn erase_display(&mut self, what: u16) {
        let (x, y, cols, rows, blank) = (self.x, self.y, self.cols(), self.rows(), self.blank());
        self.pending = false;
        match what {
            0 => {
                // From the start means erasing everything: what was there stays in the history.
                if (x, y) == (0, 0) {
                    return self.erase_display(2);
                }
                self.grid.erase(y, x, cols, blank);
                (y + 1..rows).for_each(|y| self.grid.clear_row(y, blank));
            }
            1 => {
                (0..y).for_each(|y| self.grid.clear_row(y, blank));
                self.grid.erase(y, 0, x + 1, blank);
            }
            2 => {
                if self.in_alt() || (self.top, self.bottom) != (0, rows - 1) {
                    (0..rows).for_each(|y| self.grid.clear_row(y, blank));
                } else {
                    let n = self.grid.push_screen(blank);
                    if self.view > 0 {
                        self.view = (self.view + n).min(self.grid.history());
                    }
                }
            }
            3 if !self.in_alt() => {
                self.grid.clear_history();
                self.view = 0;
                self.drop_commands();
            }
            _ => {}
        }
    }

    fn sgr(&mut self, p: &Params) {
        if p.is_empty() {
            return self.sgr_reset();
        }
        let mut extra = false;
        let mut it = p.groups();
        while let Some(g) = it.next() {
            let a = &mut self.pen.attr;
            match g[0] {
                0 => {
                    self.sgr_reset();
                    extra = false;
                }
                1 => a.set(Attr::BOLD, true),
                2 => a.set(Attr::DIM, true),
                3 => a.set(Attr::ITALIC, true),
                4 => a.set_underline(match g.get(1) {
                    Some(0) => Underline::None,
                    Some(2) => Underline::Double,
                    Some(3) => Underline::Curly,
                    Some(4) => Underline::Dotted,
                    Some(5) => Underline::Dashed,
                    _ => Underline::Single,
                }),
                5 | 6 => a.set(Attr::BLINK, true),
                7 => a.set(Attr::REVERSE, true),
                8 => a.set(Attr::HIDDEN, true),
                9 => a.set(Attr::STRIKE, true),
                21 => a.set_underline(Underline::Double),
                22 => a.set(Attr::BOLD | Attr::DIM, false),
                23 => a.set(Attr::ITALIC, false),
                24 => a.set_underline(Underline::None),
                25 => a.set(Attr::BLINK, false),
                27 => a.set(Attr::REVERSE, false),
                28 => a.set(Attr::HIDDEN, false),
                29 => a.set(Attr::STRIKE, false),
                30..=37 => self.pen.fg = Color::index((g[0] - 30) as u8),
                39 => self.pen.fg = Color::DEFAULT,
                40..=47 => self.pen.bg = Color::index((g[0] - 40) as u8),
                49 => self.pen.bg = Color::DEFAULT,
                53 => a.set(Attr::OVERLINE, true),
                55 => a.set(Attr::OVERLINE, false),
                59 => {
                    self.pen_extra.underline = Color::DEFAULT;
                    extra = true;
                }
                90..=97 => self.pen.fg = Color::index((g[0] - 90 + 8) as u8),
                100..=107 => self.pen.bg = Color::index((g[0] - 100 + 8) as u8),
                38 | 48 | 58 => {
                    let c = if g.len() > 1 { color_of(&g[1..]) } else { next_color(&mut it) };
                    if let Some(c) = c {
                        match g[0] {
                            38 => self.pen.fg = c,
                            48 => self.pen.bg = c,
                            _ => {
                                self.pen_extra.underline = c;
                                extra = true;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if extra {
            self.set_extra();
        }
    }

    fn sgr_reset(&mut self) {
        let had = self.pen_extra.underline != Color::DEFAULT;
        self.pen = Cell { extra: self.pen.extra, ..Cell::default() };
        if had {
            self.pen_extra.underline = Color::DEFAULT;
            self.set_extra();
        }
    }

    fn set_mode(&mut self, m: u16, on: bool) {
        let mouse = |cur: MouseMode, v: MouseMode| {
            if on {
                v
            } else if cur == v {
                MouseMode::Off
            } else {
                cur
            }
        };
        let md = &mut self.modes;
        match m {
            1 => md.app_cursor = on,
            5 => {
                md.reverse_screen = on;
                self.grid.touch_all();
            }
            6 => {
                md.origin = on;
                self.goto(0, 0);
            }
            7 => md.wrap = on,
            9 => md.mouse = mouse(md.mouse, MouseMode::Press),
            // Turned off, it goes back to what the user chose: any program that hides the cursor sends it
            // when showing it again (`cnorm`), and it would stay still from then on.
            12 => md.blink = on.then_some(true),
            25 => md.cursor = on,
            45 => md.reverse_wrap = on,
            47 | 1047 => self.alt_screen(on),
            66 => md.app_keypad = on,
            1000 => md.mouse = mouse(md.mouse, MouseMode::Click),
            1002 => md.mouse = mouse(md.mouse, MouseMode::Drag),
            1003 => md.mouse = mouse(md.mouse, MouseMode::Motion),
            1004 => md.focus = on,
            1005 => md.encoding = if on { MouseEncoding::Utf8 } else { MouseEncoding::X10 },
            1006 => md.encoding = if on { MouseEncoding::Sgr } else { MouseEncoding::X10 },
            1007 => md.alt_scroll = on,
            1015 => md.encoding = if on { MouseEncoding::Urxvt } else { MouseEncoding::X10 },
            1016 => md.encoding = if on { MouseEncoding::Pixels } else { MouseEncoding::X10 },
            1048 if on => self.save_cursor(),
            1048 => self.restore_cursor(),
            1049 => {
                if on && !self.in_alt() {
                    self.save_cursor();
                    self.alt_screen(true);
                    (self.x, self.y) = (0, 0);
                } else if !on && self.in_alt() {
                    self.alt_screen(false);
                    self.restore_cursor();
                }
            }
            2004 => md.paste = on,
            2026 => self.sync = on.then(Instant::now),
            2027 => md.graphemes = on,
            2031 => md.scheme_reports = on,
            2048 => {
                md.size_reports = on;
                if on {
                    self.report_size();
                }
            }
            _ => {}
        }
    }

    /// How a mode is: 0 does not exist, 1 on, 2 off.
    fn mode(&self, m: u16) -> u8 {
        let md = &self.modes;
        let on = match m {
            1 => md.app_cursor,
            5 => md.reverse_screen,
            6 => md.origin,
            7 => md.wrap,
            9 => md.mouse == MouseMode::Press,
            12 => md.blink.unwrap_or(false),
            25 => md.cursor,
            45 => md.reverse_wrap,
            47 | 1047 | 1049 => self.in_alt(),
            66 => md.app_keypad,
            1000 => md.mouse == MouseMode::Click,
            1002 => md.mouse == MouseMode::Drag,
            1003 => md.mouse == MouseMode::Motion,
            1004 => md.focus,
            1005 => md.encoding == MouseEncoding::Utf8,
            1006 => md.encoding == MouseEncoding::Sgr,
            1007 => md.alt_scroll,
            1015 => md.encoding == MouseEncoding::Urxvt,
            1016 => md.encoding == MouseEncoding::Pixels,
            2004 => md.paste,
            2026 => self.sync.is_some(),
            2027 => md.graphemes,
            2031 => md.scheme_reports,
            2048 => md.size_reports,
            _ => return 0,
        };
        2 - u8::from(on)
    }

    /// Which terminal it is and what it can do: colors, Sixel and clipboard.
    pub(super) fn device(&mut self) {
        self.say("\x1b[?62;4;22;52c");
    }

    fn window_op(&mut self, p: &Params) {
        let (cols, rows) = (self.cols(), self.rows());
        let (cw, ch) = (usize::from(self.cell_px.0), usize::from(self.cell_px.1));
        match p.raw(0) {
            14 => self.say(&format!("\x1b[4;{};{}t", rows * ch, cols * cw)),
            16 => self.say(&format!("\x1b[6;{ch};{cw}t")),
            18 => self.say(&format!("\x1b[8;{rows};{cols}t")),
            22 if p.raw(1) != 1 => {
                if self.titles.len() < 16 {
                    self.titles.push(self.title.clone());
                }
            }
            23 if p.raw(1) != 1 => {
                if let Some(t) = self.titles.pop() {
                    self.title.clone_from(&t);
                    self.events.push(Event::Title(t));
                }
            }
            _ => {}
        }
    }

    /// DECRQSS: how something is set.
    pub(super) fn status_string(&mut self, what: &[u8]) {
        let v = match what {
            b"m" => {
                let a = self.pen.attr;
                let mut s = String::from("0");
                for (bit, n) in [
                    (Attr::BOLD, 1),
                    (Attr::DIM, 2),
                    (Attr::ITALIC, 3),
                    (Attr::BLINK, 5),
                    (Attr::REVERSE, 7),
                    (Attr::HIDDEN, 8),
                    (Attr::STRIKE, 9),
                    (Attr::OVERLINE, 53),
                ] {
                    if a.has(bit) {
                        s += &format!(";{n}");
                    }
                }
                match a.underline() {
                    Underline::None => {}
                    u => s += &format!(";4:{}", u as u16),
                }
                for (c, base) in [(self.pen.fg, 38), (self.pen.bg, 48), (self.pen_extra.underline, 58)] {
                    match c.kind() {
                        crate::cell::ColorKind::Default => {}
                        crate::cell::ColorKind::Index(i) => s += &format!(";{base}:5:{i}"),
                        crate::cell::ColorKind::Rgb(r, g, b) => s += &format!(";{base}:2::{r}:{g}:{b}"),
                    }
                }
                s + "m"
            }
            b"r" => format!("{};{}r", self.top + 1, self.bottom + 1),
            b" q" => {
                let n = match self.modes.shape.unwrap_or_default() {
                    CursorShape::Block => 2,
                    CursorShape::Underline => 4,
                    CursorShape::Bar => 6,
                } - u8::from(self.modes.blink.unwrap_or(true));
                format!("{n} q")
            }
            _ => return self.say("\x1bP0$r\x1b\\"),
        };
        self.say(&format!("\x1bP1$r{v}\x1b\\"));
    }

    /// XTGETTCAP: what value a terminfo capability has.
    pub(super) fn capabilities(&mut self, names: &[u8]) {
        for hex in names.split(|b| *b == b';') {
            let name: Option<Vec<u8>> = hex
                .chunks(2)
                .map(|c| std::str::from_utf8(c).ok().and_then(|s| u8::from_str_radix(s, 16).ok()))
                .collect();
            let value = match name.as_deref() {
                Some(b"TN" | b"name") => "xterm-256color",
                Some(b"Co" | b"colors") => "256",
                Some(b"RGB") => "8/8/8",
                Some(b"Su" | b"Tc") => "",
                Some(b"Ms") => "\x1b]52;%p1%s;%p2%s\x07",
                Some(b"Smulx") => "\x1b[4:%p1%dm",
                Some(b"Ss") => "\x1b[%p1%d q",
                Some(b"Se") => "\x1b[2 q",
                Some(b"Sync") => "\x1b[?2026%?%p1%{1}%-%tl%eh%;",
                _ => {
                    let h = String::from_utf8_lossy(hex).into_owned();
                    self.say(&format!("\x1bP0+r{h}\x1b\\"));
                    continue;
                }
            };
            let h = String::from_utf8_lossy(hex).into_owned();
            let v: String = value.bytes().map(|b| format!("{b:02X}")).collect();
            let eq = if v.is_empty() { "" } else { "=" };
            self.say(&format!("\x1bP1+r{h}{eq}{v}\x1b\\"));
        }
    }
}

/// The color of `38:5:n`, `38:2:r:g:b` and `38:2::r:g:b`.
fn color_of(g: &[u16]) -> Option<Color> {
    let b = |v: u16| v.min(255) as u8;
    match *g {
        [5, i, ..] => Some(Color::index(b(i))),
        [2, r, g, bl] => Some(Color::rgb(b(r), b(g), b(bl))),
        [2, _, r, g, bl, ..] => Some(Color::rgb(b(r), b(g), b(bl))),
        _ => None,
    }
}

/// The color of `38;5;n` and `38;2;r;g;b`: each number comes separately.
fn next_color<'a>(it: &mut impl Iterator<Item = &'a [u16]>) -> Option<Color> {
    let mut one = || it.next().map(|g| g[0].min(255) as u8);
    match one()? {
        5 => Some(Color::index(one()?)),
        2 => Some(Color::rgb(one()?, one()?, one()?)),
        _ => None,
    }
}
