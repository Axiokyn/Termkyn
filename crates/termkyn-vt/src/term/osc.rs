//! OSC commands: title, folder, colors, links, clipboard, notifications and command marks.

use super::*;
use crate::ink::{self, Tint, Words};

/// The longest list of names a shell can send.
const MAX_NAMES: usize = 1 << 18;

/// `#rgb`, `#rrggbb` or `rgb:r/g/b` with 1 to 4 digits each.
pub fn parse_color(s: &str) -> Option<[u8; 3]> {
    let part = |h: &str| {
        let v = u32::from_str_radix(h, 16).ok()?;
        Some((v * 255 / ((1u32 << (4 * h.len().clamp(1, 4))) - 1)) as u8)
    };
    let parts: Vec<&str> = if let Some(h) = s.strip_prefix('#') {
        if !h.is_ascii() || h.is_empty() || h.len() % 3 != 0 || h.len() > 12 {
            return None;
        }
        let n = h.len() / 3;
        vec![&h[..n], &h[n..2 * n], &h[2 * n..]]
    } else {
        let h = s.strip_prefix("rgb:").or_else(|| s.strip_prefix("rgba:"))?;
        h.split('/').take(3).collect()
    };
    match parts[..] {
        [r, g, b] if [r, g, b].iter().all(|p| (1..=4).contains(&p.len())) => Some([part(r)?, part(g)?, part(b)?]),
        _ => None,
    }
}

/// `%41` becomes `A`.
pub fn percent_decode(s: &[u8]) -> String {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let hex = s.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok());
        match (s[i], hex.and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(v)) => {
                out.push(v);
                i += 3;
            }
            (b, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A text that comes from the program, without controls and up to a reasonable length.
fn clean(s: &[u8]) -> String {
    String::from_utf8_lossy(s).chars().filter(|c| !c.is_control()).take(MAX_TITLE).collect()
}

impl Core {
    pub(super) fn do_osc(&mut self, data: &[u8], bel: bool) {
        let mut it = data.splitn(2, |b| *b == b';');
        let Some(n) = it.next().and_then(|n| std::str::from_utf8(n).ok()).and_then(|n| n.parse::<u32>().ok()) else {
            return;
        };
        let rest = it.next().unwrap_or(&[]);
        match n {
            0 | 2 => {
                self.title = clean(rest);
                self.events.push(Event::Title(self.title.clone()));
            }
            4 => {
                let parts: Vec<&[u8]> = rest.split(|b| *b == b';').collect();
                for c in parts.chunks_exact(2) {
                    let Some(i) = std::str::from_utf8(c[0]).ok().and_then(|s| s.parse::<u8>().ok()) else { continue };
                    if c[1] == b"?" {
                        let v = self.rgb(Color::index(i), true);
                        self.say_color(&format!("4;{i}"), v, bel);
                    } else if let Some(v) = std::str::from_utf8(c[1]).ok().and_then(parse_color) {
                        self.colors.palette.insert(i, v);
                        self.colors_changed();
                    }
                }
            }
            104 => {
                if rest.is_empty() {
                    self.colors.palette.clear();
                } else {
                    for i in rest.split(|b| *b == b';') {
                        if let Some(i) = std::str::from_utf8(i).ok().and_then(|s| s.parse::<u8>().ok()) {
                            self.colors.palette.remove(&i);
                        }
                    }
                }
                self.colors_changed();
            }
            10..=12 => {
                for (k, v) in rest.split(|b| *b == b';').enumerate() {
                    let which = n + k as u32;
                    let t = self.theme;
                    let Some((slot, base)) = (match which {
                        10 => Some((&mut self.colors.fg, t.fg)),
                        11 => Some((&mut self.colors.bg, t.bg)),
                        12 => Some((&mut self.colors.cursor, t.cursor)),
                        _ => None,
                    }) else {
                        break;
                    };
                    if v == b"?" {
                        let c = slot.unwrap_or(base);
                        self.say_color(&which.to_string(), c, bel);
                    } else if let Some(c) = std::str::from_utf8(v).ok().and_then(parse_color) {
                        *slot = Some(c);
                        self.colors_changed();
                    }
                }
            }
            110..=112 => {
                match n {
                    110 => self.colors.fg = None,
                    111 => self.colors.bg = None,
                    _ => self.colors.cursor = None,
                }
                self.colors_changed();
            }
            7 => {
                // file://host/folder
                if let Some(u) = rest.strip_prefix(b"file://") {
                    let at = u.iter().position(|b| *b == b'/').unwrap_or(u.len());
                    self.set_cwd(percent_decode(&u[at..]));
                }
            }
            8 => {
                let mut it = rest.splitn(2, |b| *b == b';');
                let params = it.next().unwrap_or(&[]);
                let url = it.next().unwrap_or(&[]);
                let id = params.split(|b| *b == b':').find_map(|p| p.strip_prefix(b"id=")).unwrap_or(&[]);
                self.pen_extra.link = match std::str::from_utf8(url) {
                    Ok(u) if !u.is_empty() && u.len() <= 4096 => {
                        Some((Rc::from(u), Rc::from(String::from_utf8_lossy(id).as_ref())))
                    }
                    _ => None,
                };
                self.set_extra();
            }
            9 => {
                if let Some(p) = rest.strip_prefix(b"4;") {
                    self.set_progress(p);
                } else if let Some(d) = rest.strip_prefix(b"9;") {
                    self.set_cwd(clean(d));
                } else {
                    self.events.push(Event::Notify { title: String::new(), body: clean(rest) });
                }
            }
            777 => {
                let mut it = rest.splitn(3, |b| *b == b';');
                if it.next() == Some(b"notify") {
                    let title = clean(it.next().unwrap_or(&[]));
                    self.events.push(Event::Notify { title, body: clean(it.next().unwrap_or(&[])) });
                }
            }
            99 => {
                let mut it = rest.splitn(2, |b| *b == b';');
                let meta = it.next().unwrap_or(&[]);
                let body = it.next().unwrap_or(&[]);
                let has = |k: &[u8]| meta.split(|b| *b == b':').any(|m| m == k);
                let body = if has(b"e=1") { image::base64(body) } else { body.to_vec() };
                if !has(b"p=close") && !has(b"p=?") && !body.is_empty() {
                    self.events.push(Event::Notify { title: String::new(), body: clean(&body) });
                }
            }
            52 => {
                // Write only: a program reading the clipboard is not allowed.
                let mut it = rest.splitn(2, |b| *b == b';');
                let which = it.next().unwrap_or(&[]);
                match it.next() {
                    Some(b"?") | None => {}
                    Some(d) => {
                        if let Ok(s) = String::from_utf8(image::base64(d)) {
                            self.events.push(Event::Copy(s, which == b"p"));
                        }
                    }
                }
            }
            133 => self.shell_mark(rest),
            1337 => self.iterm(rest),
            _ => {}
        }
    }

    fn colors_changed(&mut self) {
        self.grid.touch_all();
        self.events.push(Event::Colors);
    }

    fn say_color(&mut self, what: &str, [r, g, b]: [u8; 3], bel: bool) {
        let end = if bel { "\x07" } else { "\x1b\\" };
        self.say(&format!("\x1b]{what};rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}{end}"));
    }

    fn set_cwd(&mut self, dir: String) {
        if dir.starts_with('/') && dir != self.cwd {
            self.cwd = dir;
            self.events.push(Event::Cwd(self.cwd.clone()));
        }
    }

    fn set_progress(&mut self, p: &[u8]) {
        let mut n = p.split(|b| *b == b';').map(|v| std::str::from_utf8(v).ok().and_then(|s| s.parse::<u8>().ok()));
        let state = n.next().flatten().unwrap_or(0);
        let pct = n.next().flatten().unwrap_or(0).min(100);
        self.progress = match state {
            1 => Some(Progress::Percent(pct)),
            2 => Some(Progress::Error(pct)),
            3 => Some(Progress::Busy),
            4 => Some(Progress::Paused(pct)),
            _ => None,
        };
        self.events.push(Event::Progress(self.progress));
    }

    /// OSC 133: where the prompt starts, where typing goes, where the output starts and how it
    /// ended.
    fn shell_mark(&mut self, rest: &[u8]) {
        if self.in_alt() {
            return;
        }
        let mut it = rest.split(|b| *b == b';');
        let what = it.next().and_then(|w| w.first()).copied().unwrap_or(0);
        let opts: Vec<&[u8]> = it.collect();
        let opt = |k: &[u8]| opts.iter().find_map(|o| o.strip_prefix(k));
        let y = self.y;
        // The “>” of a command that continues on another row: it is not a new prompt.
        let below = what == b'P' && opt(b"k=") == Some(b"s");
        // (`D` while typing: it was left halfway, with Ctrl + C.)
        if below || matches!(what, b'C' | b'D') {
            self.keep_ink();
        }
        self.secondary = (what == b'P' && opt(b"k=") == Some(b"s")).then(|| self.grid.top() + y);
        match what {
            b'A' => {
                // If the program did not finish the row, the prompt goes on a new one.
                if self.x > 0 {
                    self.linefeed();
                    self.x = 0;
                    self.pending = false;
                }
                // The same prompt drawn again is not a new one.
                let again = matches!(self.shell, Shell::Prompt | Shell::Input(..))
                    && self.grid.row(self.y).prompt == self.prompt_id;
                if !again {
                    self.prompt_id += 1;
                }
                let (y, id) = (self.y, self.prompt_id);
                self.grid.row_mut(y).prompt = id;
                self.redraws = opt(b"redraw=") != Some(b"0");
                self.redraw_last = opt(b"redraw=") == Some(b"last");
                self.shell = Shell::Prompt;
            }
            b'B' => self.shell = Shell::Input(self.x, self.grid.top() + y),
            b'C' => {
                let text = match opt(b"cmdline_url=") {
                    Some(t) => percent_decode(t),
                    None => self.typed_text(),
                };
                let id = self.prompt_id;
                if self.commands.back().is_some_and(|c| c.id >= id) {
                    return;
                }
                if self.commands.len() >= MAX_COMMANDS {
                    self.commands.pop_front();
                }
                self.commands.push_back(Command {
                    id,
                    text: text.trim().to_string(),
                    private: text.starts_with(' '),
                    cwd: self.cwd.clone(),
                    started: Instant::now(),
                    took: None,
                    exit: None,
                });
                self.grid.row_mut(y).output = id;
                self.shell = Shell::Running(id);
                self.events.push(Event::CommandStarted(id));
            }
            b'D' => {
                if let Shell::Running(id) = self.shell
                    && let Some(c) = self.commands.back_mut().filter(|c| c.id == id)
                {
                    c.took = Some(c.started.elapsed());
                    c.exit = opts.first().and_then(|e| std::str::from_utf8(e).ok()).and_then(|e| e.parse().ok());
                    // It exists, wherever it is.
                    if let (Some(w), Some(0..=126)) = (c.text.split_whitespace().next(), c.exit)
                        && !self.names.is_empty()
                        && let Err(i) = self.names.binary_search_by(|n| n.as_str().cmp(w))
                    {
                        self.names.insert(i, w.to_string());
                    }
                    self.events.push(Event::CommandDone(id));
                }
                if self.progress.take().is_some() {
                    self.events.push(Event::Progress(None));
                }
                self.shell = Shell::Idle;
            }
            // Ours: what the shell has, and where it looks for the rest.
            b'W' => {
                if let Some(n) = opt(b"n=").filter(|n| n.len() < MAX_NAMES) {
                    self.names = String::from_utf8_lossy(n).split_whitespace().map(str::to_string).collect();
                    self.names.sort_unstable();
                    self.names.dedup();
                }
                if let Some(p) = opt(b"p=").filter(|p| p.len() < MAX_NAMES) {
                    self.events.push(Event::Path(String::from_utf8_lossy(p).into_owned()));
                }
            }
            _ => {}
        }
    }

    /// What the shell itself has: its own commands, the aliases and the functions.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// The letters of what is being typed, with their line and column. It ends where the shell put a
    /// color of its own: that one stays.
    fn typed_cells(&self) -> Vec<(char, usize, usize)> {
        let Shell::Input(from, line) = self.shell else { return Vec::new() };
        let (mut out, mut from, mut gap) = (Vec::new(), from, 0);
        for l in line..=self.grid.top() + self.y {
            let Some(row) = self.grid.line(l) else { break };
            for (x, c) in row.cells.iter().enumerate().skip(from) {
                if c.attr.has(Attr::SPACER | Attr::SKIP) {
                    continue;
                }
                gap = if c.is_blank() { gap + 1 } else { 0 };
                // Further to the right it is the prompt's.
                if gap >= 10 || !c.is_blank() && c.fg != Color::DEFAULT {
                    return out;
                }
                out.push((c.char().filter(|_| !c.is_cluster()).unwrap_or('\u{fffd}'), l, x));
            }
            if !row.wrapped || out.len() > 4000 {
                break;
            }
            from = 0;
        }
        out
    }

    /// Which color each thing of what is being typed takes.
    pub fn ink(&self) -> Vec<Tint> {
        let here = (self.grid.top() + self.y, self.x + usize::from(self.pending));
        self.tints(Some(here))
    }

    fn tints(&self, cursor: Option<(usize, usize)>) -> Vec<Tint> {
        let Some(programs) = self.programs.as_ref().filter(|_| !self.names.is_empty()) else { return Vec::new() };
        if self.in_alt() || self.secondary.is_some() {
            return Vec::new();
        }
        let mut cells = self.typed_cells();
        // What the shell writes when canceling is not part of the command.
        if cursor.is_none() {
            cells.truncate(cells.iter().rposition(|c| c.0 != ' ').map_or(0, |i| i + 1));
            if cells.last_chunk().is_some_and(|c: &[_; 2]| (c[0].0, c[1].0) == ('^', 'C')) {
                cells.truncate(cells.len() - 2);
            }
        }
        let text: Vec<char> = cells.iter().map(|c| c.0).collect();
        let at = cursor.map(|p| cells.iter().position(|c| (c.1, c.2) >= p).unwrap_or(cells.len()));
        let mut out: Vec<Tint> = Vec::new();
        for (a, b, color) in ink::spans(&text, at, &Words { programs, names: &self.names }) {
            let color = Color::index(color);
            for &(_, line, x) in &cells[a..b] {
                match out.last_mut() {
                    Some(t) if (t.line, t.to, t.color) == (line, x, color) => t.to += 1,
                    _ => out.push(Tint { line, from: x, to: x + 1, color }),
                }
            }
        }
        out
    }

    /// It is not going to change any more: the colors stay with the letters.
    fn keep_ink(&mut self) {
        let top = self.grid.top();
        for t in self.tints(None) {
            let Some(y) = t.line.checked_sub(top) else { continue };
            for c in &mut self.grid.row_mut(y).cells[t.from..t.to] {
                c.fg = t.color;
            }
        }
    }

    /// What was typed after the prompt.
    fn typed_text(&self) -> String {
        let Shell::Input(x, line) = self.shell else { return String::new() };
        let end = self.grid.top() + self.y;
        self.text(line, x, end, 0).trim_end().to_string()
    }

    /// What has been typed so far of a command, and how many free cells are left after the cursor.
    /// `None`: nothing is being typed at the end of a command.
    pub fn typing(&self) -> Option<(String, usize)> {
        let Shell::Input(x, line) = self.shell else { return None };
        let here = self.grid.top() + self.y;
        if self.in_alt() || self.pending || self.secondary.is_some() || here < line {
            return None;
        }
        let row = self.grid.row(self.y);
        let free = (self.x..self.cols()).take_while(|x| row.at(*x).is_blank()).count();
        // Whatever is further to the right has to be the prompt's (the time, the branch), not the
        // command's.
        let room = match self.x + free >= self.cols() {
            true => free,
            false if free >= 10 => free - 2,
            false => return None,
        };
        Some((self.text(line, x, here, self.x), room))
    }

    /// The iTerm2 ones: images and folder.
    fn iterm(&mut self, rest: &[u8]) {
        if let Some(d) = rest.strip_prefix(b"CurrentDir=") {
            return self.set_cwd(String::from_utf8_lossy(d).into_owned());
        }
        let Some(file) = rest.strip_prefix(b"File=") else { return };
        let Some(colon) = file.iter().position(|b| *b == b':') else { return };
        let (args, data) = (&file[..colon], &file[colon + 1..]);
        let arg = |k: &[u8]| args.split(|b| *b == b';').find_map(|a| a.strip_prefix(k));
        if arg(b"inline=") != Some(b"1") {
            return;
        }
        let Some(im) = self.decoders.and_then(|d| (d.image)(&image::base64(data))) else { return };
        let (cw, ch) = (u32::from(self.cell_px.0.max(1)), u32::from(self.cell_px.1.max(1)));
        // Bare numbers are cells; also px, % or auto.
        let side = |v: Option<&[u8]>, cell: u32, total: usize| {
            let s = std::str::from_utf8(v?).ok()?;
            let n = |t: &str| t.parse::<f32>().ok().filter(|v| *v > 0.0 && *v < 1.0e5);
            if let Some(p) = s.strip_suffix("px") {
                n(p).map(|v| v / cell as f32)
            } else if let Some(p) = s.strip_suffix('%') {
                n(p).map(|v| v / 100.0 * total as f32)
            } else {
                n(s)
            }
        };
        let w = side(arg(b"width="), cw, self.cols());
        let h = side(arg(b"height="), ch, self.rows());
        let ratio = im.h as f32 / im.w.max(1) as f32 * cw as f32 / ch as f32;
        let size = match (w, h) {
            (None, None) if im.w <= self.cols() as u32 * cw => None,
            (None, None) => Some((self.cols() as f32, self.cols() as f32 * ratio)),
            (Some(w), None) => Some((w, w * ratio)),
            (None, Some(h)) => Some((h / ratio, h)),
            (Some(w), Some(h)) => Some((w, h)),
        };
        let cells = size.map(|(w, h)| (w.round().clamp(1.0, 4096.0) as u16, h.round().clamp(1.0, 4096.0) as u16));
        self.place_image(im, cells, true);
    }
}
