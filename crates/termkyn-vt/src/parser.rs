//! Intérprete de las secuencias de escape: separa el texto de las órdenes, según la máquina de
//! estados de los VT500 (la de Paul Williams), con UTF‑8 y sin reservar memoria al imprimir.

/// Quien recibe lo que se interpreta.
pub trait Sink {
    /// Un carácter para mostrar.
    fn print(&mut self, c: char);
    /// Un tramo de texto simple (ASCII imprimible): el camino rápido de casi toda la salida.
    fn print_ascii(&mut self, text: &[u8]);
    /// Un carácter de control (C0).
    fn control(&mut self, b: u8);
    fn esc(&mut self, inter: &[u8], last: u8);
    fn csi(&mut self, params: &Params, prefix: u8, inter: &[u8], last: u8);
    /// Una orden del sistema operativo (título, colores, enlaces, marcas de comando…).
    fn osc(&mut self, data: &[u8], bel: bool);
    /// Órdenes con datos (DCS) y mensajes a la aplicación (APC): enteras, al terminar.
    fn dcs(&mut self, params: &Params, prefix: u8, inter: &[u8], last: u8, data: &[u8]);
    fn apc(&mut self, data: &[u8]);
}

const MAX_PARAMS: usize = 32;
/// Los datos de una imagen van por partes de 4 KiB, pero Sixel los manda de una.
const MAX_STRING: usize = 32 << 20;
const MAX_OSC: usize = 8 << 20;

/// Los números de una orden. Los separados por `:` son parte del anterior.
#[derive(Clone, Copy)]
pub struct Params {
    v: [u16; MAX_PARAMS],
    /// Bit prendido: el número es parte del anterior.
    sub: u32,
    n: usize,
}

impl Default for Params {
    fn default() -> Self {
        Params { v: [0; MAX_PARAMS], sub: 0, n: 0 }
    }
}

impl Params {
    pub fn len(&self) -> usize {
        self.n
    }

    pub fn is_empty(&self) -> bool {
        self.n == 0
    }

    /// El número `i`, o `def` si falta o es cero.
    pub fn get(&self, i: usize, def: u16) -> u16 {
        match self.v.get(i) {
            Some(&v) if i < self.n && v != 0 => v,
            _ => def,
        }
    }

    /// El número `i` tal cual (cero si falta).
    pub fn raw(&self, i: usize) -> u16 {
        if i < self.n { self.v.get(i).copied().unwrap_or(0) } else { 0 }
    }

    /// Cada número con los suyos (`4:3` viene junto).
    pub fn groups(&self) -> impl Iterator<Item = &[u16]> {
        let mut i = 0;
        std::iter::from_fn(move || {
            if i >= self.n {
                return None;
            }
            let start = i;
            i += 1;
            while i < self.n && self.sub & (1 << i) != 0 {
                i += 1;
            }
            self.v.get(start..i)
        })
    }

    fn push(&mut self, v: u16, sub: bool) {
        if let Some(slot) = self.v.get_mut(self.n) {
            *slot = v;
            if sub {
                self.sub |= 1 << self.n;
            }
            self.n += 1;
        }
    }

    fn clear(&mut self) {
        (self.n, self.sub) = (0, 0);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Ground,
    Escape,
    EscapeInter,
    CsiEntry,
    CsiParam,
    CsiIgnore,
    DcsEntry,
    DcsPass,
    DcsIgnore,
    Osc,
    Apc,
    /// PM y SOS: se descartan.
    Skip,
}

pub struct Parser {
    state: State,
    params: Params,
    cur: u32,
    has_cur: bool,
    cur_sub: bool,
    prefix: u8,
    inter: [u8; 2],
    n_inter: usize,
    last: u8,
    buf: Vec<u8>,
    /// Vino un ESC adentro de una cadena: si sigue `\`, la termina.
    esc_in_string: bool,
    overflow: bool,
    /// UTF‑8 a medio llegar.
    utf: [u8; 4],
    utf_n: usize,
}

impl Default for Parser {
    fn default() -> Self {
        Parser {
            state: State::Ground,
            params: Params::default(),
            cur: 0,
            has_cur: false,
            cur_sub: false,
            prefix: 0,
            inter: [0; 2],
            n_inter: 0,
            last: 0,
            buf: Vec::new(),
            esc_in_string: false,
            overflow: false,
            utf: [0; 4],
            utf_n: 0,
        }
    }
}

impl Parser {
    /// ¿Está en el medio de una secuencia?
    pub fn idle(&self) -> bool {
        self.state == State::Ground && self.utf_n == 0
    }

    pub fn feed(&mut self, data: &[u8], out: &mut impl Sink) {
        let mut i = 0;
        while i < data.len() {
            if self.state == State::Ground {
                i += self.ground(&data[i..], out);
            } else if matches!(self.state, State::Osc | State::Apc | State::DcsPass) && !self.esc_in_string {
                // De corrido hasta lo que pueda terminar la cadena.
                let rest = &data[i..];
                let end = rest.iter().position(|b| matches!(b, 0x07 | 0x18 | 0x1a | 0x1b)).unwrap_or(rest.len());
                self.store(&rest[..end]);
                i += end;
                if let Some(&b) = data.get(i) {
                    self.string_byte(b, out);
                    i += 1;
                }
            } else {
                self.byte(data[i], out);
                i += 1;
            }
        }
    }

    fn store(&mut self, d: &[u8]) {
        let max = if self.state == State::Osc { MAX_OSC } else { MAX_STRING };
        if self.overflow || self.buf.len() + d.len() > max {
            self.overflow = true;
            return;
        }
        self.buf.extend_from_slice(d);
    }

    /// Texto: devuelve cuántos bytes usó.
    fn ground(&mut self, d: &[u8], out: &mut impl Sink) -> usize {
        if self.utf_n > 0 {
            return self.utf_more(d, out);
        }
        let run = d.iter().position(|b| !(0x20..0x7f).contains(b)).unwrap_or(d.len());
        if run > 0 {
            out.print_ascii(&d[..run]);
            return run;
        }
        let b = d[0];
        match b {
            0x1b => self.enter_escape(),
            0x00..=0x1f => out.control(b),
            0x7f => {}
            _ => {
                // Todo lo que no es ASCII, junto.
                let end = d.iter().position(|b| *b < 0x80).unwrap_or(d.len());
                let mut rest = &d[..end];
                while !rest.is_empty() {
                    match std::str::from_utf8(rest) {
                        Ok(s) => {
                            s.chars().for_each(|c| print_char(c, out));
                            break;
                        }
                        Err(e) => {
                            let (good, bad) = rest.split_at(e.valid_up_to());
                            if let Ok(s) = std::str::from_utf8(good) {
                                s.chars().for_each(|c| print_char(c, out));
                            }
                            match e.error_len() {
                                Some(n) => {
                                    out.print('\u{fffd}');
                                    rest = &bad[n..];
                                }
                                // Cortado: sigue en la próxima lectura, o no era UTF‑8.
                                None if end == d.len() => {
                                    self.utf_n = bad.len().min(3);
                                    self.utf[..self.utf_n].copy_from_slice(&bad[..self.utf_n]);
                                    return end;
                                }
                                None => {
                                    out.print('\u{fffd}');
                                    break;
                                }
                            }
                        }
                    }
                }
                return end;
            }
        }
        1
    }

    fn utf_more(&mut self, d: &[u8], out: &mut impl Sink) -> usize {
        let b = d[0];
        if b & 0xc0 != 0x80 {
            self.utf_n = 0;
            out.print('\u{fffd}');
            return 0;
        }
        self.utf[self.utf_n] = b;
        self.utf_n += 1;
        match std::str::from_utf8(&self.utf[..self.utf_n]) {
            Ok(s) => {
                s.chars().for_each(|c| print_char(c, out));
                self.utf_n = 0;
            }
            Err(e) if e.error_len().is_some() || self.utf_n >= 4 => {
                self.utf_n = 0;
                out.print('\u{fffd}');
                // El byte que no servía empieza otra cosa.
                return if e.error_len() == Some(1) && b & 0xc0 == 0x80 { 1 } else { 0 };
            }
            Err(_) => {}
        }
        1
    }

    fn enter_escape(&mut self) {
        self.state = State::Escape;
        self.n_inter = 0;
        self.prefix = 0;
    }

    fn start_params(&mut self, s: State) {
        self.state = s;
        self.params.clear();
        (self.cur, self.has_cur, self.cur_sub) = (0, false, false);
        (self.prefix, self.n_inter) = (0, 0);
    }

    fn start_string(&mut self, s: State) {
        self.state = s;
        self.buf.clear();
        self.esc_in_string = false;
        self.overflow = false;
    }

    fn param_byte(&mut self, b: u8) {
        match b {
            b'0'..=b'9' => {
                self.cur = (self.cur * 10 + u32::from(b - b'0')).min(65535);
                self.has_cur = true;
            }
            _ => {
                self.params.push(self.cur as u16, self.cur_sub);
                (self.cur, self.has_cur, self.cur_sub) = (0, false, b == b':');
                // Para que «1;» cuente el segundo, vacío.
                self.has_cur = true;
            }
        }
    }

    fn end_params(&mut self) {
        if self.has_cur {
            self.params.push(self.cur as u16, self.cur_sub);
        }
    }

    fn add_inter(&mut self, b: u8) -> bool {
        if self.n_inter >= self.inter.len() {
            return false;
        }
        self.inter[self.n_inter] = b;
        self.n_inter += 1;
        true
    }

    fn string_byte(&mut self, b: u8, out: &mut impl Sink) {
        match b {
            0x1b => self.esc_in_string = true,
            0x07 if self.state == State::Osc => self.finish_string(true, out),
            0x18 | 0x1a => {
                self.buf.clear();
                self.state = State::Ground;
            }
            _ => self.store(&[b]),
        }
    }

    fn finish_string(&mut self, bel: bool, out: &mut impl Sink) {
        let buf = std::mem::take(&mut self.buf);
        if !self.overflow {
            match self.state {
                State::Osc => out.osc(&buf, bel),
                State::Apc => out.apc(&buf),
                State::DcsPass => {
                    out.dcs(&self.params, self.prefix, &self.inter[..self.n_inter], self.last, &buf);
                }
                _ => {}
            }
        }
        self.buf = buf;
        self.buf.clear();
        // Una imagen grande no deja su memoria tomada.
        if self.buf.capacity() > 1 << 20 {
            self.buf = Vec::new();
        }
        self.state = State::Ground;
    }

    fn byte(&mut self, b: u8, out: &mut impl Sink) {
        if self.esc_in_string {
            self.esc_in_string = false;
            self.finish_string(false, out);
            if b != b'\\' {
                // No era el final: es otra secuencia que empieza.
                self.enter_escape();
                self.byte(b, out);
            }
            return;
        }
        if !matches!(self.state, State::Osc | State::Apc | State::DcsPass | State::Skip | State::DcsIgnore) {
            match b {
                0x18 | 0x1a => {
                    self.state = State::Ground;
                    return;
                }
                0x1b => return self.enter_escape(),
                0x00..=0x1f if !matches!(self.state, State::DcsEntry) => return out.control(b),
                0x7f => return,
                _ => {}
            }
        }
        match self.state {
            State::Ground => {
                self.ground(&[b], out);
            }
            State::Escape => match b {
                b'[' => self.start_params(State::CsiEntry),
                b']' => self.start_string(State::Osc),
                b'P' => self.start_params(State::DcsEntry),
                b'_' => self.start_string(State::Apc),
                b'^' | b'X' => self.state = State::Skip,
                0x20..=0x2f => {
                    self.add_inter(b);
                    self.state = State::EscapeInter;
                }
                _ => {
                    self.state = State::Ground;
                    out.esc(&[], b);
                }
            },
            State::EscapeInter => match b {
                0x20..=0x2f => {
                    if !self.add_inter(b) {
                        self.state = State::Ground;
                    }
                }
                _ => {
                    self.state = State::Ground;
                    out.esc(&self.inter[..self.n_inter], b);
                }
            },
            State::CsiEntry | State::CsiParam | State::CsiIgnore => {
                let ignore = self.state == State::CsiIgnore;
                match b {
                    0x40..=0x7e => {
                        self.state = State::Ground;
                        if !ignore {
                            self.end_params();
                            out.csi(&self.params, self.prefix, &self.inter[..self.n_inter], b);
                        }
                    }
                    _ if ignore => {}
                    b'<'..=b'?' if self.state == State::CsiEntry => {
                        self.prefix = b;
                        self.state = State::CsiParam;
                    }
                    b'0'..=b';' if self.n_inter == 0 => {
                        self.param_byte(b);
                        self.state = State::CsiParam;
                    }
                    0x20..=0x2f => {
                        if !self.add_inter(b) {
                            self.state = State::CsiIgnore;
                        }
                    }
                    _ => self.state = State::CsiIgnore,
                }
            }
            State::DcsEntry => match b {
                0x40..=0x7e => {
                    self.end_params();
                    self.last = b;
                    self.start_string(State::DcsPass);
                }
                b'<'..=b'?' if self.params.is_empty() && !self.has_cur => self.prefix = b,
                b'0'..=b';' if self.n_inter == 0 => self.param_byte(b),
                0x20..=0x2f => {
                    if !self.add_inter(b) {
                        self.state = State::DcsIgnore;
                    }
                }
                0x00..=0x1f => {}
                _ => self.state = State::DcsIgnore,
            },
            State::Skip | State::DcsIgnore => match b {
                0x1b => {
                    self.start_string(State::Skip);
                    self.esc_in_string = true;
                }
                0x18 | 0x1a => self.state = State::Ground,
                _ => {}
            },
            State::Osc | State::Apc | State::DcsPass => self.string_byte(b, out),
        }
    }
}

/// Los controles C1 de 8 bits escritos en UTF‑8 no se muestran (ni se interpretan: casi nadie los
/// usa, y un texto dañado podría mandar órdenes).
fn print_char(c: char, out: &mut impl Sink) {
    if !('\u{80}'..='\u{9f}').contains(&c) {
        out.print(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Log(Vec<String>);

    impl Sink for Log {
        fn print(&mut self, c: char) {
            self.0.push(format!("«{c}»"));
        }
        fn print_ascii(&mut self, t: &[u8]) {
            self.0.push(String::from_utf8_lossy(t).into_owned());
        }
        fn control(&mut self, b: u8) {
            self.0.push(format!("^{b:02x}"));
        }
        fn esc(&mut self, i: &[u8], l: u8) {
            self.0.push(format!("ESC {}{}", String::from_utf8_lossy(i), l as char));
        }
        fn csi(&mut self, p: &Params, pre: u8, i: &[u8], l: u8) {
            let g: Vec<String> =
                p.groups().map(|g| g.iter().map(u16::to_string).collect::<Vec<_>>().join(":")).collect();
            let pre = if pre == 0 { String::new() } else { (pre as char).to_string() };
            self.0.push(format!("CSI {pre}{}{}{}", g.join(";"), String::from_utf8_lossy(i), l as char));
        }
        fn osc(&mut self, d: &[u8], bel: bool) {
            self.0.push(format!("OSC {} {bel}", String::from_utf8_lossy(d)));
        }
        fn dcs(&mut self, p: &Params, _: u8, i: &[u8], l: u8, d: &[u8]) {
            let i = String::from_utf8_lossy(i);
            self.0.push(format!("DCS {}{i}{} {}", p.raw(0), l as char, String::from_utf8_lossy(d)));
        }
        fn apc(&mut self, d: &[u8]) {
            self.0.push(format!("APC {}", String::from_utf8_lossy(d)));
        }
    }

    fn run(data: &[u8], cut: usize) -> String {
        let mut p = Parser::default();
        let mut log = Log::default();
        for part in data.chunks(cut.max(1)) {
            p.feed(part, &mut log);
        }
        log.0.join(" ")
    }

    #[test]
    fn secuencias() {
        let d = b"a\x1b[1;38:2::10:20:30;4:3mb\x1b[?25l\x1b[2 q\x1b]0;hola\x07\x1b]8;;x\x1b\\\x1b(B\x1b[;5H\x1bP1$qm\x1b\\\x1b_Gi=1;AA\x1b\\c";
        assert_eq!(
            run(d, 999),
            "a CSI 1;38:2:0:10:20:30;4:3m b CSI ?25l CSI 2 q OSC 0;hola true OSC 8;;x false ESC (B CSI 0;5H \
             DCS 1$q m APC Gi=1;AA c"
        );
    }

    /// Cortado en cualquier lado da lo mismo.
    #[test]
    fn por_partes() {
        let d = "ñandú €😀\x1b[1;31mrojo\x1b]2;tí\x1b\\fin\x1b[38;2;1;2;3m".as_bytes();
        let one = run(d, 999).replace([' ', '«', '»'], "");
        for cut in 1..9 {
            assert_eq!(run(d, cut).replace([' ', '«', '»'], ""), one, "de a {cut}");
        }
    }

    #[test]
    fn utf8_roto_no_se_traba() {
        assert_eq!(run(b"a\xffb\xe2\x82c\xc3", 1), "a «\u{fffd}» b «\u{fffd}» c");
        assert_eq!(run(b"\xe2\x82\x1b[mz", 1), "«\u{fffd}» CSI m z");
    }

    #[test]
    fn se_corta_con_can_y_con_otro_escape() {
        assert_eq!(run(b"\x1b[12\x18x\x1b]0;a\x1b[mz", 99), "x OSC 0;a false CSI m z");
        assert_eq!(run(b"\x1b[1<2mz\x1b[99999999999A", 99), "z CSI 65535A");
    }
}
