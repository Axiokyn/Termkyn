//! Getting text out of the screen and the history: selection, search and links.

use crate::cell::{Attr, Cell};
use crate::term::Core;

/// A place: absolute line and column.
pub type Point = (usize, usize);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SelectMode {
    Char,
    Word,
    Line,
    /// A rectangle (with Alt).
    Block,
}

/// What is selected. The end is not included.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Selection {
    pub mode: SelectMode,
    anchor: Point,
    head: Point,
    /// Already adjusted to whole words or lines, from lowest to highest.
    pub start: Point,
    pub end: Point,
    /// Fingerprint of the lines when selecting: if they change, it is no longer the same.
    mark: u64,
}

impl Selection {
    /// Starts at `p`. The column is a border between cells (0 to `cols`).
    pub fn new(core: &Core, mode: SelectMode, p: Point) -> Selection {
        let mut s = Selection { mode, anchor: p, head: p, start: p, end: p, mark: 0 };
        s.fit(core);
        s
    }

    pub fn extend(&mut self, core: &Core, p: Point) {
        self.head = p;
        self.fit(core);
    }

    /// From one place to another, as is.
    pub fn range(core: &Core, a: Point, b: Point) -> Selection {
        let mut s = Selection::new(core, SelectMode::Char, a);
        s.extend(core, b);
        s
    }

    fn fit(&mut self, core: &Core) {
        let (a, b) = if self.anchor <= self.head { (self.anchor, self.head) } else { (self.head, self.anchor) };
        (self.start, self.end) = match self.mode {
            SelectMode::Char => (a, b),
            SelectMode::Block => ((a.0, self.anchor.1.min(self.head.1)), (b.0, self.anchor.1.max(self.head.1))),
            SelectMode::Word => (core.word_at(a).0, core.word_at(b).1),
            SelectMode::Line => {
                let (first, last) = (core.logical(a.0).0, core.logical(b.0).1);
                ((first, 0), (last, core.cols()))
            }
        };
        self.mark = self.stamp(core);
    }

    pub fn is_empty(&self) -> bool {
        match self.mode {
            SelectMode::Block => self.start.1 == self.end.1,
            _ => self.start == self.end,
        }
    }

    fn stamp(&self, core: &Core) -> u64 {
        // With many lines the first ones are enough: the ones that can change are those on the screen.
        let from = self.start.0.max(core.grid.top().min(self.end.0));
        (from..=self.end.0).take(500).filter_map(|l| core.grid.line(l)).map(|r| r.seq).fold(0, u64::wrapping_add)
    }

    /// Is what is selected still what it was?
    pub fn still_valid(&self, core: &Core) -> bool {
        self.end.0 >= core.grid.span().0 && self.end.0 < core.grid.span().1 && self.mark == self.stamp(core)
    }

    /// When the screen moves the lines change fingerprint without changing content.
    pub fn refresh(&mut self, core: &Core) {
        self.mark = self.stamp(core);
    }

    /// Which columns of line `line` are selected.
    pub fn columns(&self, line: usize, cols: usize) -> Option<(usize, usize)> {
        if line < self.start.0 || line > self.end.0 {
            return None;
        }
        let r = if self.mode == SelectMode::Block {
            (self.start.1, self.end.1)
        } else {
            (if line == self.start.0 { self.start.1 } else { 0 }, if line == self.end.0 { self.end.1 } else { cols })
        };
        (r.0 < r.1).then_some(r)
    }

    pub fn text(&self, core: &Core) -> String {
        if self.mode == SelectMode::Block {
            let one = |l: usize| core.text(l, self.start.1, l, self.end.1).trim_end().to_string();
            return (self.start.0..=self.end.0).map(one).collect::<Vec<_>>().join("\n");
        }
        core.text(self.start.0, self.start.1, self.end.0, self.end.1)
    }
}

/// Where something that was searched for is: from, to (not included).
pub type Match = (Point, Point);

/// What was found under the pointer.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub target: String,
    pub start: Point,
    pub end: Point,
    /// It is an address (if not, something that looks like a file).
    pub url: bool,
}

/// A letter of a line, with its place.
type Spot = (char, Point);

impl Core {
    /// The text between two places (the end is not included), with the rows wrapped by the width
    /// joined again and without the trailing spaces.
    pub fn text(&self, l0: usize, x0: usize, l1: usize, x1: usize) -> String {
        let mut out = String::new();
        let first = l0.max(self.grid.span().0);
        for l in first..=l1 {
            let Some(row) = self.grid.line(l) else { break };
            let from = if l == l0 { x0 } else { 0 };
            let whole = l < l1;
            let to = if whole { row.cells.len() } else { x1.min(row.cells.len()) };
            let start = out.len();
            for c in row.cells.get(from..to).unwrap_or(&[]) {
                if !c.attr.has(Attr::SPACER | Attr::SKIP) {
                    self.clusters.push_to(c, &mut out);
                }
            }
            let wrapped = row.wrapped && whole;
            if !wrapped && (whole || x1 >= self.cols()) {
                let keep = out[start..].trim_end_matches(' ').len();
                out.truncate(start + keep);
            }
            if whole && !wrapped {
                out.push('\n');
            }
        }
        out
    }

    /// The first and last line of the one that contains `l` (if it was wrapped by the width).
    pub fn logical(&self, l: usize) -> (usize, usize) {
        let (min, max) = self.grid.span();
        let wrapped = |l: usize| self.grid.line(l).is_some_and(|r| r.wrapped);
        let mut a = l;
        while a > min && l - a < 2000 && wrapped(a - 1) {
            a -= 1;
        }
        let mut b = l;
        while b + 1 < max && b - l < 2000 && wrapped(b) {
            b += 1;
        }
        (a, b)
    }

    /// The letters of a whole line.
    fn spots(&self, (a, b): (usize, usize), out: &mut Vec<Spot>) {
        out.clear();
        for l in a..=b {
            let Some(row) = self.grid.line(l) else { continue };
            for (x, c) in row.cells.iter().enumerate() {
                if !c.attr.has(Attr::SPACER | Attr::SKIP) {
                    let ch = if c.is_cluster() { self.clusters.get(c).chars().next() } else { c.char() };
                    out.push((ch.unwrap_or(' '), (l, x)));
                }
            }
        }
    }

    /// The right edge of the cell at `p`.
    fn after(&self, (l, x): Point) -> Point {
        let wide = self.grid.line(l).is_some_and(|r| r.at(x).attr.has(Attr::WIDE));
        (l, x + 1 + usize::from(wide))
    }

    /// The word at `p`: a path or an address is taken whole.
    fn word_at(&self, p: Point) -> (Point, Point) {
        let mut s = Vec::new();
        self.spots(self.logical(p.0), &mut s);
        let Some(i) = s.iter().rposition(|(_, q)| *q <= p) else { return (p, p) };
        if s.last().is_some_and(|(_, q)| p > *q && p.1 > q.1 + 1) {
            return (p, p);
        }
        if let Some(l) = find_urls(&s).into_iter().find(|r| r.contains(&i)) {
            return (s[l.start].1, self.after(s[l.end - 1].1));
        }
        let class = |c: char| match c {
            c if c.is_whitespace() => 0,
            '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '|' | ';' | ',' | '│' | '«' | '»'
            | '“' | '”' => 1,
            _ => 2,
        };
        let k = class(s[i].0);
        let (mut a, mut b) = (i, i + 1);
        if k != 1 {
            while a > 0 && class(s[a - 1].0) == k {
                a -= 1;
            }
            while b < s.len() && class(s[b].0) == k {
                b += 1;
            }
            // “file:” without the colon.
            while k == 2 && b - a > 1 && s[b - 1].0 == ':' && b - 1 > i {
                b -= 1;
            }
        }
        (s[a].1, self.after(s[b - 1].1))
    }

    /// All the places where `what` appears, from top to bottom. With any uppercase letter, it is
    /// case sensitive.
    pub fn find(&self, what: &str, limit: usize) -> Vec<Match> {
        let exact = what.chars().any(char::is_uppercase);
        let low = |c: char| if exact { c } else { c.to_lowercase().next().unwrap_or(c) };
        let needle: Vec<char> = what.chars().map(low).collect();
        let Some(&first) = needle.first() else { return Vec::new() };
        let mut out = Vec::new();
        let mut s = Vec::new();
        let (mut l, max) = self.grid.span();
        while l < max {
            let mut end = l;
            while end + 1 < max && self.grid.line(end).is_some_and(|r| r.wrapped) {
                end += 1;
            }
            self.spots((l, end), &mut s);
            l = end + 1;
            let mut i = 0;
            while i + needle.len() <= s.len() {
                if low(s[i].0) == first && needle.iter().zip(&s[i..]).all(|(n, (c, _))| *n == low(*c)) {
                    out.push((s[i].1, self.after(s[i + needle.len() - 1].1)));
                    if out.len() >= limit {
                        return out;
                    }
                    i += needle.len();
                } else {
                    i += 1;
                }
            }
        }
        out
    }

    /// The link at `p`: the one the program marked, a written address or something that looks like
    /// a file.
    pub fn link_at(&self, p: Point) -> Option<Link> {
        let row = self.grid.line(p.0)?;
        let extra = row.at(p.1).extra;
        if let Some((url, id)) = self.extras.get(extra).and_then(|e| e.link.clone()) {
            // The cells of the same link that are next to each other are joined.
            let same = |q: Point| {
                let c = self.grid.line(q.0).map_or(Cell::default(), |r| r.at(q.1));
                c.extra == extra
                    || self.extras.get(c.extra).and_then(|e| e.link.as_ref()).is_some_and(|l| l.0 == url && l.1 == id)
            };
            let cols = self.cols();
            let (mut a, mut b) = (p, p);
            while a.1 > 0 && same((a.0, a.1 - 1)) {
                a.1 -= 1;
            }
            while b.1 + 1 < cols && same((b.0, b.1 + 1)) {
                b.1 += 1;
            }
            return Some(Link { target: url.to_string(), start: a, end: (b.0, b.1 + 1), url: true });
        }
        let mut s = Vec::new();
        self.spots(self.logical(p.0), &mut s);
        let i = s.iter().rposition(|(_, q)| *q <= p)?;
        let text = |r: std::ops::Range<usize>| s[r].iter().map(|(c, _)| *c).collect::<String>();
        let mk = |r: std::ops::Range<usize>, url| Link {
            target: text(r.clone()),
            start: s[r.start].1,
            end: self.after(s[r.end - 1].1),
            url,
        };
        if let Some(r) = find_urls(&s).into_iter().find(|r| r.contains(&i)) {
            return Some(mk(r, true));
        }
        let ok = |c: char| c.is_alphanumeric() || "/._-~+@%#=:,".contains(c);
        if !ok(s[i].0) {
            return None;
        }
        let a = s[..i].iter().rposition(|(c, _)| !ok(*c)).map_or(0, |k| k + 1);
        let mut b = s[i..].iter().position(|(c, _)| !ok(*c)).map_or(s.len(), |k| i + k);
        while b > i + 1 && matches!(s[b - 1].0, '.' | ',' | ':') {
            b -= 1;
        }
        // “1.5”, “hello” or “src” alone are not a file: at least a slash or an extension.
        let t = text(a..b);
        let named = t.contains('/')
            || t.rsplit_once('.')
                .is_some_and(|(n, e)| !n.is_empty() && e.starts_with(|c: char| c.is_ascii_alphabetic()));
        (named && t.len() > 1).then(|| mk(a..b, false))
    }

    /// All the links seen between two lines.
    pub fn links_in(&self, l0: usize, l1: usize) -> Vec<Link> {
        let mut out: Vec<Link> = Vec::new();
        let mut s = Vec::new();
        let mut l = self.logical(l0).0;
        while l < l1 {
            let (a, b) = self.logical(l);
            self.spots((a, b), &mut s);
            for r in find_urls(&s) {
                let target = s[r.clone()].iter().map(|(c, _)| *c).collect();
                out.push(Link { target, start: s[r.start].1, end: self.after(s[r.end - 1].1), url: true });
            }
            for k in a..=b {
                let Some(row) = self.grid.line(k) else { continue };
                let mut x = 0;
                while x < row.cells.len() {
                    if row.cells[x].extra != 0
                        && let Some(link) = self
                            .link_at((k, x))
                            .filter(|_| self.extras.get(row.cells[x].extra).is_some_and(|e| e.link.is_some()))
                    {
                        x = link.end.1.max(x + 1);
                        out.push(link);
                    } else {
                        x += 1;
                    }
                }
            }
            l = b + 1;
        }
        out.retain(|k| k.end.0 >= l0 && k.start.0 < l1);
        out.sort_by_key(|k| k.start);
        out.dedup_by_key(|k| k.start);
        out
    }

    /// Where the output of command `id` starts and ends (absolute lines, not including the last
    /// one), and the line of its prompt.
    pub fn command_lines(&self, id: u32) -> Option<(usize, usize, usize)> {
        let g = self.main_grid();
        let mut prompt = None;
        let mut out = None;
        for (l, r) in g.lines() {
            if r.prompt == id {
                prompt = Some(l);
            }
            if r.output == id {
                out = Some(l);
            } else if r.prompt > id {
                let o = out.unwrap_or(l);
                return Some((prompt.unwrap_or(o), o, l));
            }
            // The prompt that follows can be on the same line, if it printed nothing.
            if r.output == id && r.prompt > id {
                return Some((prompt.unwrap_or(l), l, l));
            }
        }
        let end = g.lines().rev().find(|(_, r)| r.text_len() > 0).map_or(g.span().0, |(l, _)| l + 1);
        out.map(|o| (prompt.unwrap_or(o), o, end.max(o)))
    }

    /// What the command printed.
    pub fn command_output(&self, id: u32) -> Option<String> {
        if self.in_alt() {
            return None;
        }
        let (_, a, b) = self.command_lines(id)?;
        Some(if b > a { self.text(a, 0, b - 1, self.cols()) } else { String::new() })
    }

    /// The command that line `l` belongs to.
    pub fn command_at(&self, l: usize) -> Option<u32> {
        let g = self.main_grid();
        let (min, _) = g.span();
        (min..=l).rev().find_map(|k| {
            let r = g.line(k)?;
            let id = if r.prompt != 0 { r.prompt } else { r.output };
            (id != 0).then_some(id)
        })
    }

    /// The line of the prompt before (or after) line `l`.
    pub fn prompt_near(&self, l: usize, back: bool) -> Option<usize> {
        let mut it = self.grid.lines().filter(|(_, r)| r.prompt != 0).map(|(k, _)| k);
        if back { it.rfind(|k| *k < l) } else { it.find(|k| *k > l) }
    }

    /// Everything written, to save it.
    pub fn all_text(&self) -> String {
        let (a, b) = self.grid.span();
        let mut s = self.text(a, 0, b - 1, self.cols());
        s.truncate(s.trim_end().len());
        s.push('\n');
        s
    }
}

/// The addresses in a line.
fn find_urls(s: &[Spot]) -> Vec<std::ops::Range<usize>> {
    const SCHEMES: [&str; 8] = ["https://", "http://", "file://", "ftp://", "ssh://", "mailto:", "git://", "www."];
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let starts = matches!(s[i].0, 'h' | 'f' | 's' | 'm' | 'g' | 'w')
            && (i == 0 || !s[i - 1].0.is_alphanumeric())
            && SCHEMES.iter().any(|p| p.chars().zip(&s[i..]).filter(|(a, (b, _))| a == b).count() == p.len());
        if !starts {
            i += 1;
            continue;
        }
        let bad = |c: char| c.is_whitespace() || c.is_control() || "\"<>`{}|\\^│║┃«»“”".contains(c);
        let mut end = s[i..].iter().position(|(c, _)| bad(*c)).map_or(s.len(), |k| i + k);
        // Trailing punctuation is not part of it, nor a closing bracket that was not opened inside.
        while end > i {
            let c = s[end - 1].0;
            let inside = |o: char| s[i..end].iter().filter(|(x, _)| *x == o).count();
            let drop = match c {
                '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' => true,
                ')' => inside(')') > inside('('),
                ']' => inside(']') > inside('['),
                _ => false,
            };
            if !drop {
                break;
            }
            end -= 1;
        }
        if end > i + 5 {
            out.push(i..end);
        }
        i = end.max(i + 1);
    }
    out
}
