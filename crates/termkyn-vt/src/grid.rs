//! Las líneas: las que se ven y, en la pantalla principal, las que ya pasaron (el historial).

use crate::cell::{Attr, Cell};
use crate::image::Placement;
use std::collections::VecDeque;

#[derive(Clone, Default, Debug)]
pub struct Row {
    /// En la pantalla mide siempre lo mismo; en el historial, sin los espacios del final.
    pub cells: Vec<Cell>,
    /// Cambia cada vez que cambia la línea: para saber qué hay que volver a dibujar.
    pub seq: u64,
    /// El comando cuyo aviso empieza acá, y el comando cuya salida empieza acá (0: ninguno).
    pub prompt: u32,
    pub output: u32,
    /// Sigue en la línea de abajo.
    pub wrapped: bool,
    /// Imágenes que empiezan en esta línea.
    pub images: Option<Box<Vec<Placement>>>,
}

impl Row {
    pub fn new(cols: usize, blank: Cell) -> Row {
        Row { cells: vec![blank; cols], ..Row::default() }
    }

    /// La celda de la columna `x` (vacía si el renglón no llega).
    pub fn at(&self, x: usize) -> Cell {
        self.cells.get(x).copied().unwrap_or_default()
    }

    /// Hasta dónde hay algo.
    pub fn occupied(&self) -> usize {
        self.cells.iter().rposition(|c| *c != Cell::default()).map_or(0, |i| i + 1)
    }

    /// Hasta dónde hay algo escrito (un fondo de color solo no cuenta).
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
    /// Cuántas líneas se tiraron del principio del historial: el número absoluto de la primera.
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

    /// El número absoluto de la primera línea guardada y el de después de la última.
    pub fn span(&self) -> (usize, usize) {
        (self.base, self.base + self.hist.len() + self.rows)
    }

    /// El número absoluto del primer renglón de la pantalla.
    pub fn top(&self) -> usize {
        self.base + self.hist.len()
    }

    /// La línea de número absoluto `abs`.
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

    /// Para cambiar un renglón de la pantalla: queda marcado para dibujarse.
    pub fn row_mut(&mut self, y: usize) -> &mut Row {
        self.seq += 1;
        let r = &mut self.screen[y];
        r.seq = self.seq;
        r
    }

    /// Todas las imágenes, para cambiarlas.
    pub fn images_mut(&mut self) -> impl Iterator<Item = &mut Placement> {
        self.hist.iter_mut().chain(&mut self.screen).filter_map(|r| r.images.as_deref_mut()).flatten()
    }

    /// Todas las líneas, con su número absoluto.
    pub fn lines(&self) -> impl DoubleEndedIterator<Item = (usize, &Row)> {
        let b = self.base;
        let n = self.hist.len() + self.screen.len();
        (0..n).filter_map(move |i| Some((b + i, self.line(b + i)?)))
    }

    pub fn touch_all(&mut self) {
        for y in 0..self.rows {
            self.row_mut(y);
        }
    }

    /// Guarda una línea de la pantalla en el historial, sin lo que sobra, y deja la original
    /// vacía para volver a usarla.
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

    /// Sube `n` renglones entre `top` y `bottom` (incluido). Con `keep`, lo que sale por arriba va
    /// al historial. Devuelve cuántos fueron.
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

    /// Borra las columnas `x0..x1` sin partir un carácter ancho.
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

    /// Pasa al historial lo que hay escrito en la pantalla y la deja vacía. Devuelve cuántas
    /// líneas fueron.
    pub fn push_screen(&mut self, blank: Cell) -> usize {
        let n = self.screen.iter().rposition(|r| !r.is_empty()).map_or(0, |i| i + 1);
        self.scroll_up(0, self.rows - 1, n, blank, true);
        (0..self.rows - n).for_each(|y| self.clear_row(y, blank));
        n
    }

    /// Cambia el tamaño sin reacomodar el texto (la pantalla de los programas a pantalla
    /// completa, que la dibujan de nuevo).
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

    /// Cambia el tamaño reacomodando el texto al ancho nuevo. `cursor` (columna, renglón) vuelve
    /// donde quedó. `redraw` es desde qué renglón va a dibujar de nuevo el intérprete de comandos:
    /// esos quedan vacíos pero en la misma cantidad, porque cuenta con que sigan ahí.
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
        // Lo vacío de abajo no cuenta, pero el cursor sí.
        let last = all.iter().rposition(|r| !r.is_empty()).map_or(0, |i| i + 1).max(cur + 1);
        all.truncate(last);
        let touching = last == old_top + self.rows;
        let mut top = old_top;
        let mut pos = (cx, cur);
        if cols != old_cols {
            let frozen = redraw.map(|y| old_top + y).filter(|&y| y <= cur);
            if let Some(y) = frozen {
                // El aviso se dibuja de nuevo: no hace falta reacomodarlo.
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
        // Dónde empieza la pantalla: si el texto no entra, lo más viejo pasa al historial; si hay
        // lugar de sobra y antes estaba llena, vuelven líneas del historial.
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

/// Si la columna `x` es la segunda mitad de un carácter ancho, borra el carácter entero.
pub fn split_wide(cells: &mut [Cell], x: usize) {
    if x > 0 && cells.get(x).is_some_and(|c| c.attr.has(Attr::SPACER)) {
        for c in &mut cells[x - 1..=x] {
            *c = Cell { bg: c.bg, ..Cell::default() };
        }
    }
}

/// Reparte las líneas en renglones de `cols`. `top` es el primer renglón de la pantalla y `cur`
/// el cursor (columna, renglón); vuelven donde quedaron. Desde `frozen`, quedan como están.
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
        // Una línea partida en varios renglones: se junta y se vuelve a repartir.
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
                    // Espacios hasta el cursor, si estaba más allá del texto.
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
