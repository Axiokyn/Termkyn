//! The lines: the visible ones and, on the main screen, the ones already gone by (the history).

use crate::cell::{Attr, Cell};
use crate::image::Placement;
use std::collections::VecDeque;

#[derive(Clone, Default, Debug)]
pub struct Row {
    /// On the screen it always measures the same; in the history, without the trailing spaces.
    pub cells: Vec<Cell>,
    /// Changes every time the line changes: to know what has to be redrawn.
    pub seq: u64,
    /// The command whose prompt starts here, and the command whose output starts here (0: none).
    pub prompt: u32,
    pub output: u32,
    /// Continues on the line below.
    pub wrapped: bool,
    /// Images that start on this line.
    pub images: Option<Box<Vec<Placement>>>,
}

impl Row {
    pub fn new(cols: usize, blank: Cell) -> Row {
        Row { cells: vec![blank; cols], ..Row::default() }
    }

    /// The cell at column `x` (empty if the row does not reach it).
    pub fn at(&self, x: usize) -> Cell {
        self.cells.get(x).copied().unwrap_or_default()
    }

    /// How far there is something.
    pub fn occupied(&self) -> usize {
        self.cells.iter().rposition(|c| *c != Cell::default()).map_or(0, |i| i + 1)
    }

    /// How far there is something written (a background color alone does not count).
    pub fn text_len(&self) -> usize {
        self.cells.iter().rposition(|c| !c.is_blank()).map_or(0, |i| i + 1)
    }

    pub fn is_empty(&self) -> bool {
        self.occupied() == 0 && self.images.is_none() && self.prompt == 0 && self.output == 0
    }

    fn reset(&mut self, cols: usize, blank: Cell, seq: u64) {
        self.cells.clear();
        self.cells.resize(cols, blank);
        self.seq = seq;
        (self.prompt, self.output) = (0, 0);
        self.wrapped = false;
        self.images = None;
    }
}

pub struct Grid {
    pub cols: usize,
    pub rows: usize,
    screen: Vec<Row>,
    hist: VecDeque<Row>,
    max_hist: usize,
    /// How many lines were dropped from the start of the history: the absolute number of the first.
    base: usize,
    seq: u64,
}

impl Grid {
    pub fn new(cols: usize, rows: usize, max_hist: usize) -> Grid {
        let mut g = Grid { cols, rows, screen: Vec::new(), hist: VecDeque::new(), max_hist, base: 0, seq: 0 };
        for _ in 0..rows {
            let mut r = Row::new(cols, Cell::default());
            r.seq = g.stamp();
            g.screen.push(r);
        }
        g
    }

    pub fn stamp(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    pub fn history(&self) -> usize {
        self.hist.len()
    }

    pub fn set_max_history(&mut self, n: usize) {
        self.max_hist = n;
        while self.hist.len() > n {
            self.hist.pop_front();
            self.base += 1;
        }
    }

    /// The absolute number of the first stored line and of the one past the last.
    pub fn span(&self) -> (usize, usize) {
        (self.base, self.base + self.hist.len() + self.rows)
    }

    /// The absolute number of the first row of the screen.
    pub fn top(&self) -> usize {
        self.base + self.hist.len()
    }

    /// The line with absolute number `abs`.
    pub fn line(&self, abs: usize) -> Option<&Row> {
        let i = abs.checked_sub(self.base)?;
        match i.checked_sub(self.hist.len()) {
            None => self.hist.get(i),
            Some(y) => self.screen.get(y),
        }
    }

    pub fn row(&self, y: usize) -> &Row {
        &self.screen[y]
    }

    /// To change a row of the screen: it is marked to be drawn.
    pub fn row_mut(&mut self, y: usize) -> &mut Row {
        self.seq += 1;
        let r = &mut self.screen[y];
        r.seq = self.seq;
        r
    }

    /// All the images, to change them.
    pub fn images_mut(&mut self) -> impl Iterator<Item = &mut Placement> {
        self.hist.iter_mut().chain(&mut self.screen).filter_map(|r| r.images.as_deref_mut()).flatten()
    }

    /// All the lines, with their absolute number.
    pub fn lines(&self) -> impl DoubleEndedIterator<Item = (usize, &Row)> {
        let b = self.base;
        let n = self.hist.len() + self.screen.len();
        (0..n).filter_map(move |i| Some((b + i, self.line(b + i)?)))
    }

    /// Changes what is written in the rows from `from` on, only if they are exactly the ones in
    /// `old`.
    pub fn rewrite(&mut self, from: usize, old: &[Vec<Cell>], new: &[Vec<Cell>]) -> bool {
        let trim = |c: &[Cell]| c.iter().rposition(|c| *c != Cell::default()).map_or(0, |i| i + 1);
        let same = |(i, o): (usize, &Vec<Cell>)| {
            self.line(from + i).is_some_and(|r| !r.wrapped && r.cells[..r.occupied()] == o[..trim(o)])
        };
        if !old.iter().enumerate().all(same) || new.iter().any(|n| trim(n) > self.cols) {
            return false;
        }
        for (i, n) in new.iter().enumerate() {
            let seq = self.stamp();
            let (at, cols) = (from + i - self.base, self.cols);
            let on_screen = at >= self.hist.len();
            let r = match at.checked_sub(self.hist.len()) {
                None => self.hist.get_mut(at),
                Some(y) => self.screen.get_mut(y),
            };
            let Some(r) = r else { break };
            r.cells = n[..trim(n)].to_vec();
            if on_screen {
                r.cells.resize(cols, Cell::default());
            }
            r.seq = seq;
        }
        true
    }

    pub fn touch_all(&mut self) {
        for y in 0..self.rows {
            self.row_mut(y);
        }
    }

    /// Stores a line of the screen in the history, without the excess, and leaves the original
    /// empty to be used again.
    fn to_history(&mut self, y: usize) {
        if self.max_hist == 0 {
            self.base += 1;
            return;
        }
        let r = &mut self.screen[y];
        let n = r.occupied();
        let old = Row {
            cells: r.cells[..n].to_vec(),
            seq: r.seq,
            prompt: r.prompt,
            output: r.output,
            wrapped: r.wrapped,
            images: r.images.take(),
        };
        if self.hist.len() >= self.max_hist {
            self.hist.pop_front();
            self.base += 1;
        }
        self.hist.push_back(old);
    }

    /// Scrolls up `n` rows between `top` and `bottom` (inclusive). With `keep`, what goes out at
    /// the top goes to the history. Returns how many there were.
    pub fn scroll_up(&mut self, top: usize, bottom: usize, n: usize, blank: Cell, keep: bool) -> usize {
        if top > bottom || bottom >= self.rows {
            return 0;
        }
        let n = n.min(bottom - top + 1);
        if keep {
            for y in top..top + n {
                self.to_history(y);
            }
        }
        self.screen[top..=bottom].rotate_left(n);
        for y in bottom + 1 - n..=bottom {
            self.seq += 1;
            let (cols, seq) = (self.cols, self.seq);
            self.screen[y].reset(cols, blank, seq);
        }
        if keep { n } else { 0 }
    }

    pub fn scroll_down(&mut self, top: usize, bottom: usize, n: usize, blank: Cell) {
        if top > bottom || bottom >= self.rows {
            return;
        }
        let n = n.min(bottom - top + 1);
        self.screen[top..=bottom].rotate_right(n);
        for y in top..top + n {
            self.clear_row(y, blank);
        }
    }

    pub fn clear_row(&mut self, y: usize, blank: Cell) {
        self.seq += 1;
        let (cols, seq) = (self.cols, self.seq);
        self.screen[y].reset(cols, blank, seq);
    }

    /// Erases columns `x0..x1` without splitting a wide character.
    pub fn erase(&mut self, y: usize, x0: usize, x1: usize, blank: Cell) {
        let x1 = x1.min(self.cols);
        if x0 >= x1 {
            return;
        }
        let cols = self.cols;
        let r = self.row_mut(y);
        split_wide(&mut r.cells, x0);
        split_wide(&mut r.cells, x1);
        r.cells[x0..x1].fill(blank);
        if x1 == cols {
            r.wrapped = false;
        }
    }

    pub fn clear_history(&mut self) {
        self.base += self.hist.len();
        self.hist = VecDeque::new();
    }

    /// Moves what is written on the screen to the history and leaves it empty. Returns how many
    /// lines there were.
    pub fn push_screen(&mut self, blank: Cell) -> usize {
        let n = self.screen.iter().rposition(|r| !r.is_empty()).map_or(0, |i| i + 1);
        self.scroll_up(0, self.rows - 1, n, blank, true);
        (0..self.rows - n).for_each(|y| self.clear_row(y, blank));
        n
    }

    /// Changes the size without reflowing the text (the screen of full-screen programs, which
    /// draw it again).
    pub fn resize_plain(&mut self, cols: usize, rows: usize) {
        self.cols = cols;
        for r in &mut self.screen {
            split_wide(&mut r.cells, cols);
            r.cells.resize(cols, Cell::default());
        }
        self.screen.resize_with(rows, || Row::new(cols, Cell::default()));
        self.rows = rows;
        self.touch_all();
    }

    /// Changes the size, reflowing the text to the new width. `cursor` (column, row) comes back
    /// where it ended up. `redraw` is the row from which the shell is going to draw again:
    /// those are left empty but in the same number, because it counts on them still being there.
    pub fn resize(
        &mut self,
        cols: usize,
        rows: usize,
        cursor: (usize, usize),
        redraw: Option<usize>,
    ) -> (usize, usize) {
        let (cx, cy) = cursor;
        if cols == self.cols && rows == self.rows {
            return cursor;
        }
        let old_top = self.hist.len();
        let old_cols = self.cols;
        let mut all: Vec<Row> = std::mem::take(&mut self.hist).into();
        all.append(&mut self.screen);
        let cur = old_top + cy;
        // The empty part at the bottom does not count, but the cursor does.
        let last = all.iter().rposition(|r| !r.is_empty()).map_or(0, |i| i + 1).max(cur + 1);
        all.truncate(last);
        let touching = last == old_top + self.rows;
        let mut top = old_top;
        let mut pos = (cx, cur);
        if cols != old_cols {
            let frozen = redraw.map(|y| old_top + y).filter(|&y| y <= cur);
            if let Some(y) = frozen {
                // The prompt gets drawn again: no need to reflow it.
                for r in &mut all[y..] {
                    let (p, o) = (r.prompt, r.output);
                    r.reset(cols, Cell::default(), 0);
                    (r.prompt, r.output) = (p, o);
                }
                if y > 0 {
                    all[y - 1].wrapped = false;
                }
            }
            (all, top, pos) = reflow(all, cols, top, (cx, cur), frozen);
        }
        self.cols = cols;
        // Where the screen starts: if the text does not fit, the oldest goes to the history; if there
        // is room to spare and it was full before, lines come back from the history.
        let mut first = top.min(all.len());
        if all.len() - first > rows || touching {
            first = all.len().saturating_sub(rows);
        }
        first = first.min(pos.1);
        self.rows = rows;
        let mut screen = all.split_off(first);
        screen.truncate(rows);
        for r in &mut all {
            r.cells.truncate(r.occupied());
            r.cells.shrink_to_fit();
            // The rebuilt ones have no mark: with all of them equal, scrolling up the
            // history would look as if nothing had changed.
            if r.seq == 0 {
                self.seq += 1;
                r.seq = self.seq;
            }
        }
        self.hist = all.into();
        for r in &mut screen {
            r.cells.resize(cols, Cell::default());
        }
        screen.resize_with(rows, || Row::new(cols, Cell::default()));
        self.screen = screen;
        self.set_max_history(self.max_hist);
        self.touch_all();
        (pos.0.min(cols - 1), (pos.1 - first).min(rows - 1))
    }
}

/// If column `x` is the second half of a wide character, erases the whole character.
pub fn split_wide(cells: &mut [Cell], x: usize) {
    if x > 0 && cells.get(x).is_some_and(|c| c.attr.has(Attr::SPACER)) {
        for c in &mut cells[x - 1..=x] {
            *c = Cell { bg: c.bg, ..Cell::default() };
        }
    }
}

/// Distributes the lines into rows of `cols`. `top` is the first row of the screen and `cur`
/// the cursor (column, row); they come back where they ended up. From `frozen` on, they stay as
/// is.
fn reflow(
    all: Vec<Row>,
    cols: usize,
    top: usize,
    cur: (usize, usize),
    frozen: Option<usize>,
) -> (Vec<Row>, usize, (usize, usize)) {
    let mut out: Vec<Row> = Vec::with_capacity(all.len());
    let (mut new_top, mut new_cur) = (None, None);
    let mut it = all.into_iter().enumerate().peekable();
    let mut group: Vec<(usize, Row)> = Vec::new();
    while let Some((i, row)) = it.next() {
        if i >= top && new_top.is_none() {
            new_top = Some(out.len());
        }
        let joins = row.wrapped && it.peek().is_some() && frozen != Some(i + 1);
        let alone = !joins && row.occupied() <= cols;
        if alone || frozen.is_some_and(|f| i >= f) {
            if i == cur.1 {
                new_cur = Some((cur.0.min(cols - 1), out.len()));
            }
            let mut row = row;
            row.wrapped = false;
            row.cells.truncate(cols);
            out.push(row);
            continue;
        }
        // A line split into several rows: it is joined and distributed again.
        group.clear();
        let mut more = joins;
        group.push((i, row));
        while more {
            let Some((j, r)) = it.next() else { break };
            more = r.wrapped && it.peek().is_some() && frozen != Some(j + 1);
            group.push((j, r));
        }
        let start = out.len();
        let mut line = Row { prompt: group[0].1.prompt, output: group[0].1.output, ..Row::default() };
        let mut marks = (line.prompt, line.output);
        let n = group.len();
        for (k, (j, r)) in group.drain(..).enumerate() {
            if j >= top && new_top.is_none() {
                new_top = Some(out.len());
            }
            if r.prompt != 0 || r.output != 0 {
                marks = (marks.0.max(r.prompt), marks.1.max(r.output));
            }
            let used = if k + 1 < n { r.cells.len() } else { r.occupied() };
            let here = j == cur.1;
            let upto = if here { used.max(cur.0) } else { used };
            let mut x = 0;
            while x <= upto {
                if here && x == cur.0 {
                    let (cx, cy) = (line.cells.len(), out.len());
                    new_cur = Some(if cx >= cols { (cols - 1, cy) } else { (cx, cy) });
                }
                if x >= used {
                    // Spaces up to the cursor, if it was beyond the text.
                    if x == upto || line.cells.len() >= cols {
                        break;
                    }
                    line.cells.push(Cell::default());
                    x += 1;
                    continue;
                }
                let c = r.cells[x];
                if c.attr.has(Attr::SKIP) {
                    x += 1;
                    continue;
                }
                let w = if c.attr.has(Attr::WIDE) && x + 1 < r.cells.len() { 2 } else { 1 };
                if line.cells.len() + w > cols {
                    if line.cells.len() < cols {
                        line.cells.push(Cell { attr: Attr(Attr::SKIP), ..Cell::default() });
                    }
                    if w > cols {
                        x += w;
                        continue;
                    }
                    line.wrapped = true;
                    out.push(std::mem::take(&mut line));
                    if here && x == cur.0 {
                        new_cur = Some((0, out.len()));
                    }
                }
                line.cells.extend_from_slice(&r.cells[x..x + w]);
                if w == 2 && here && cur.0 == x + 1 {
                    new_cur = Some((line.cells.len() - 1, out.len()));
                }
                x += w;
            }
            if let Some(im) = r.images {
                line.images.get_or_insert_default().extend(*im);
            }
        }
        out.push(line);
        if let Some(r) = out.get_mut(start) {
            (r.prompt, r.output) = marks;
        }
    }
    let cur = new_cur.unwrap_or((0, out.len().saturating_sub(1)));
    let top = new_top.unwrap_or(out.len().saturating_sub(1));
    (out, top, cur)
}
