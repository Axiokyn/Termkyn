//! Cómo se reparten los paneles de una pestaña: cada división parte un lugar en dos.

use crate::geom::Rect;

pub type PaneId = u64;

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Leaf(PaneId),
    Split {
        /// Uno al lado del otro (si no, uno arriba del otro).
        side: bool,
        /// Cuánto es del primero.
        ratio: f32,
        a: Box<Node>,
        b: Box<Node>,
    },
}

/// Separación entre paneles.
pub const GAP: f32 = 1.0;
/// Lo que se puede agarrar para correr una división.
pub const GRIP: f32 = 4.0;
const MIN: f32 = 0.08;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// Una división a la vista: la línea, y el camino hasta ella.
#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    pub line: Rect,
    pub side: bool,
    pub path: Vec<bool>,
    /// El lugar que reparte.
    pub area: Rect,
}

impl Node {
    pub fn leaves(&self) -> Vec<PaneId> {
        match self {
            Node::Leaf(id) => vec![*id],
            Node::Split { a, b, .. } => {
                let mut v = a.leaves();
                v.extend(b.leaves());
                v
            }
        }
    }

    /// El lugar de cada panel y las líneas entre ellos.
    pub fn place(&self, r: Rect) -> (Vec<(PaneId, Rect)>, Vec<Divider>) {
        let (mut panes, mut lines) = (Vec::new(), Vec::new());
        self.walk(r, &mut Vec::new(), &mut panes, &mut lines);
        (panes, lines)
    }

    fn walk(&self, r: Rect, path: &mut Vec<bool>, panes: &mut Vec<(PaneId, Rect)>, lines: &mut Vec<Divider>) {
        match self {
            Node::Leaf(id) => panes.push((*id, r)),
            Node::Split { side, ratio, a, b } => {
                let (ra, line, rb) = cut(r, *side, *ratio);
                lines.push(Divider { line, side: *side, path: path.clone(), area: r });
                for (k, (n, r)) in [(a, ra), (b, rb)].into_iter().enumerate() {
                    path.push(k == 1);
                    n.walk(r, path, panes, lines);
                    path.pop();
                }
            }
        }
    }

    /// Pone `new` al lado (o abajo) de `at`.
    pub fn split(&mut self, at: PaneId, new: PaneId, side: bool) -> bool {
        match self {
            Node::Leaf(id) if *id == at => {
                let (a, b) = (Box::new(Node::Leaf(at)), Box::new(Node::Leaf(new)));
                *self = Node::Split { side, ratio: 0.5, a, b };
                true
            }
            Node::Leaf(_) => false,
            Node::Split { a, b, .. } => a.split(at, new, side) || b.split(at, new, side),
        }
    }

    /// Saca un panel; el de al lado ocupa su lugar. `None`: no queda ninguno.
    pub fn remove(self, id: PaneId) -> Option<Node> {
        match self {
            Node::Leaf(x) => (x != id).then_some(Node::Leaf(x)),
            Node::Split { side, ratio, a, b } => match (a.remove(id), b.remove(id)) {
                (Some(a), Some(b)) => Some(Node::Split { side, ratio, a: Box::new(a), b: Box::new(b) }),
                (a, b) => a.or(b),
            },
        }
    }

    /// La división al final del camino.
    pub fn ratio_at(&mut self, path: &[bool]) -> Option<&mut f32> {
        match (self, path) {
            (Node::Split { ratio, .. }, []) => Some(ratio),
            (Node::Split { a, b, .. }, [second, rest @ ..]) => (if *second { b } else { a }).ratio_at(rest),
            _ => None,
        }
    }

    /// Corre la división más cercana al panel `id` en esa dirección. Devuelve si había una.
    pub fn nudge(&mut self, id: PaneId, dir: Dir, area: Rect, px: f32) -> bool {
        let want = matches!(dir, Dir::Left | Dir::Right);
        let Some(path) = self.path_to(id) else { return false };
        for n in (0..path.len()).rev() {
            let at = path[..n].to_vec();
            let Some(side) = self.side_at(&at) else { continue };
            if side != want {
                continue;
            }
            let (_, lines) = self.place(area);
            let Some(d) = lines.iter().find(|d| d.path == at) else { continue };
            let total = if side { d.area.w } else { d.area.h };
            let by = if matches!(dir, Dir::Left | Dir::Up) { -px } else { px } / total.max(1.0);
            if let Some(r) = self.ratio_at(&at) {
                *r = (*r + by).clamp(MIN, 1.0 - MIN);
                return true;
            }
        }
        false
    }

    fn side_at(&self, path: &[bool]) -> Option<bool> {
        match (self, path) {
            (Node::Split { side, .. }, []) => Some(*side),
            (Node::Split { a, b, .. }, [second, rest @ ..]) => (if *second { b } else { a }).side_at(rest),
            _ => None,
        }
    }

    fn path_to(&self, id: PaneId) -> Option<Vec<bool>> {
        match self {
            Node::Leaf(x) => (*x == id).then(Vec::new),
            Node::Split { a, b, .. } => {
                let (n, mut p) = a.path_to(id).map(|p| (false, p)).or_else(|| b.path_to(id).map(|p| (true, p)))?;
                p.insert(0, n);
                Some(p)
            }
        }
    }
}

/// Parte `r` en dos con una línea en el medio.
fn cut(r: Rect, side: bool, ratio: f32) -> (Rect, Rect, Rect) {
    let k = ratio.clamp(MIN, 1.0 - MIN);
    if side {
        let w = ((r.w - GAP) * k).round();
        (
            Rect::new(r.x, r.y, w, r.h),
            Rect::new(r.x + w, r.y, GAP, r.h),
            Rect::new(r.x + w + GAP, r.y, r.w - w - GAP, r.h),
        )
    } else {
        let h = ((r.h - GAP) * k).round();
        (
            Rect::new(r.x, r.y, r.w, h),
            Rect::new(r.x, r.y + h, r.w, GAP),
            Rect::new(r.x, r.y + h + GAP, r.w, r.h - h - GAP),
        )
    }
}

/// El panel que está al lado de `from`, en esa dirección: el que más lo toca.
pub fn neighbor(panes: &[(PaneId, Rect)], from: PaneId, dir: Dir) -> Option<PaneId> {
    let f = panes.iter().find(|(id, _)| *id == from)?.1;
    let touch = |r: &Rect| match dir {
        Dir::Left | Dir::Right => r.bottom().min(f.bottom()) - r.y.max(f.y),
        _ => r.right().min(f.right()) - r.x.max(f.x),
    };
    let near = |r: &Rect| match dir {
        Dir::Left => f.x - r.right(),
        Dir::Right => r.x - f.right(),
        Dir::Up => f.y - r.bottom(),
        Dir::Down => r.y - f.bottom(),
    };
    // Si dos lo tocan igual, el primero.
    panes
        .iter()
        .rev()
        .filter(|(id, r)| *id != from && (0.0..GAP + 1.0).contains(&near(r)) && touch(r) > 0.0)
        .max_by(|a, b| touch(&a.1).total_cmp(&touch(&b.1)))
        .map(|(id, _)| *id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dividir_mover_y_cerrar() {
        let area = Rect::new(0.0, 40.0, 801.0, 601.0);
        let mut n = Node::Leaf(1);
        assert!(n.split(1, 2, true) && n.split(2, 3, false) && !n.split(9, 4, true));
        assert_eq!(n.leaves(), [1, 2, 3]);
        let (p, lines) = n.place(area);
        assert_eq!(lines.len(), 2);
        let total: f32 =
            p.iter().map(|(_, r)| r.w * r.h).sum::<f32>() + lines.iter().map(|d| d.line.w * d.line.h).sum::<f32>();
        assert_eq!(total, area.w * area.h);
        assert_eq!(neighbor(&p, 1, Dir::Right), Some(2));
        assert_eq!(neighbor(&p, 3, Dir::Up), Some(2));
        assert_eq!(neighbor(&p, 3, Dir::Left), Some(1));
        assert_eq!(neighbor(&p, 1, Dir::Left), None);
        assert!(
            n.nudge(3, Dir::Right, area, 80.0) && n.nudge(3, Dir::Up, area, 60.0) && !n.nudge(9, Dir::Up, area, 1.0)
        );
        let (p, _) = n.place(area);
        assert_eq!((p[0].1.w, p[1].1.h), (480.0, 240.0));
        let n = n.remove(2).unwrap();
        assert_eq!(n.leaves(), [1, 3]);
        assert_eq!(n.remove(1).unwrap().remove(3), None);
    }
}
