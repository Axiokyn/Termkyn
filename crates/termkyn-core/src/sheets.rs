//! The images of a window that the desktop reads straight from memory. Drawing is done directly on
//! one of them: most desktops hold on to the one they are showing, so there are two that take
//! turns, and each one catches up with what changed on the other.

use crate::view::Area;
use tiny_skia::{Pixmap, PixmapMut};

/// Memory shared with the desktop, the size of the window.
pub trait Sheet {
    /// The desktop has not let go of it yet: it can be read, but not drawn on.
    fn busy(&self) -> bool;
    fn bytes(&mut self) -> &mut [u8];
}

struct One<S> {
    sheet: S,
    /// What is different from the last one shown.
    stale: Vec<Area>,
    /// How many times others were shown since it was.
    unused: u32,
}

pub struct Sheets<S> {
    /// If something was already `shown`, the first one is the last that was.
    list: Vec<One<S>>,
    shown: bool,
    size: (u32, u32),
    /// The one being drawn on.
    lent: usize,
}

/// How many there can be: with more, the desktop is not keeping up and it is better to wait.
const MOST: usize = 3;
/// One that was not needed in this many frames is dropped.
const SPARE: u32 = 60;

impl<S> Default for Sheets<S> {
    fn default() -> Self {
        Sheets { list: Vec::new(), shown: false, size: (0, 0), lent: 0 }
    }
}

impl<S: Sheet> Sheets<S> {
    /// One to draw on, with what the window shows. `true`: everything has to be drawn, either because
    /// nothing was shown yet or because it was going to be anyway (`whole`). `None`: they are all busy.
    pub fn lend(
        &mut self,
        size: (u32, u32),
        whole: bool,
        make: impl FnOnce() -> Option<S>,
    ) -> Option<(PixmapMut<'_>, bool)> {
        let i = self.free(size, make)?;
        self.lent = i;
        let blank = whole || !self.shown;
        if !blank
            && let Some((last, rest)) = self.list.split_first_mut()
            && let Some(o) = i.checked_sub(1).and_then(|k| rest.get_mut(k))
        {
            copy(o.sheet.bytes(), last.sheet.bytes(), size, &std::mem::take(&mut o.stale));
        }
        let pm = PixmapMut::from_bytes(self.list[i].sheet.bytes(), size.0, size.1)?;
        Some((pm, blank))
    }

    /// The one lent has the new frame, that differs from the previous one in `damage`.
    pub fn show(&mut self, damage: &[Area]) -> Option<&S> {
        for (i, o) in self.list.iter_mut().enumerate() {
            if i == self.lent {
                o.stale.clear();
                o.unused = 0;
                continue;
            }
            o.stale.extend_from_slice(damage);
            o.unused += 1;
            if o.stale.len() > 256 {
                o.stale = vec![whole(self.size)];
            }
        }
        if self.lent < self.list.len() {
            self.list.swap(0, self.lent);
            self.shown = true;
        }
        self.lent = 0;
        self.list.retain(|o| o.unused < SPARE);
        self.list.first().map(|o| &o.sheet)
    }

    /// The same for a frame drawn somewhere else.
    pub fn give(&mut self, pm: &Pixmap, damage: &[Area], make: impl FnOnce() -> Option<S>) -> Option<&S> {
        let size = (pm.width(), pm.height());
        let i = self.free(size, make)?;
        self.lent = i;
        let o = &mut self.list[i];
        o.stale.extend_from_slice(damage);
        copy(o.sheet.bytes(), pm.data(), size, &o.stale);
        self.show(damage)
    }

    /// Nothing is moving: only the one being shown stays.
    pub fn rest(&mut self) {
        if self.shown {
            self.list.truncate(1);
        }
    }

    pub fn clear(&mut self) {
        *self = Sheets { size: self.size, ..Sheets::default() };
    }

    fn free(&mut self, size: (u32, u32), make: impl FnOnce() -> Option<S>) -> Option<usize> {
        if self.size != size {
            self.clear();
            self.size = size;
        }
        // The last one shown goes first: nothing has to be copied to it.
        if let Some(i) = self.list.iter().position(|o| !o.sheet.busy()) {
            return Some(i);
        }
        if self.list.len() >= MOST {
            return None;
        }
        self.list.push(One { sheet: make()?, stale: vec![whole(size)], unused: 0 });
        Some(self.list.len() - 1)
    }
}

fn whole((w, h): (u32, u32)) -> Area {
    Area::new(0, 0, w as i32, h as i32)
}

fn copy(to: &mut [u8], from: &[u8], size: (u32, u32), areas: &[Area]) {
    let stride = size.0 as usize * 4;
    for a in areas {
        let a = a.meet(&whole(size));
        if a.empty() {
            continue;
        }
        for y in a.y0 as usize..a.y1 as usize {
            let r = y * stride + a.x0 as usize * 4..y * stride + a.x1 as usize * 4;
            if let (Some(to), Some(from)) = (to.get_mut(r.clone()), from.get(r)) {
                to.copy_from_slice(from);
            }
        }
    }
}

/// A desktop to test with: how it lets go of the images is up to whoever uses it.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    pub struct Paper {
        pub data: Vec<u8>,
        pub busy: Rc<Cell<bool>>,
    }

    impl Sheet for Paper {
        fn busy(&self) -> bool {
            self.busy.get()
        }
        fn bytes(&mut self) -> &mut [u8] {
            &mut self.data
        }
    }

    impl Paper {
        /// It comes with garbage: nobody can count on it being clean.
        pub fn new((w, h): (u32, u32)) -> Option<Paper> {
            Some(Paper { data: vec![0xa5; (w * h * 4) as usize], busy: Rc::default() })
        }
    }

    impl Sheets<Paper> {
        pub fn count(&self) -> usize {
            self.list.len()
        }
        /// What the desktop is showing.
        pub fn seen(&self) -> &Paper {
            &self.list[0].sheet
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Paper;
    use super::*;

    const SIZE: (u32, u32) = (8, 6);
    const NONE: [u8; 8 * 6 * 4] = [0; 8 * 6 * 4];

    /// Adds a dot to what was drawn `before`.
    fn dot(s: &mut Sheets<Paper>, before: &[u8], n: u8) -> bool {
        let Some((mut pm, blank)) = s.lend(SIZE, n % 50 == 0, || Paper::new(SIZE)) else { return false };
        if blank {
            pm.data_mut().copy_from_slice(before);
        }
        let (x, y) = (usize::from(n % 8), usize::from(n / 8 % 6));
        pm.data_mut()[(y * 8 + x) * 4] = n;
        let area = Area::new(x as i32, y as i32, x as i32 + 1, y as i32 + 1);
        let damage = if blank { whole(SIZE) } else { area };
        s.show(&[damage]).unwrap().busy.set(true);
        true
    }

    /// Whatever the desktop does with the images, each frame has everything drawn so far.
    #[test]
    fn nothing_gets_lost() {
        for hold in 0..4 {
            let mut s = Sheets::<Paper>::default();
            let mut want = vec![0u8; 8 * 6 * 4];
            let mut held: Vec<std::rc::Rc<std::cell::Cell<bool>>> = Vec::new();
            let mut skipped = 0;
            for n in 1..=200u8 {
                if !dot(&mut s, &want, n) {
                    // All busy: it lets go of the oldest and this frame is lost.
                    skipped += 1;
                    held.remove(0).set(false);
                    continue;
                }
                want[(usize::from(n / 8 % 6) * 8 + usize::from(n % 8)) * 4] = n;
                assert_eq!(s.seen().data, want, "frame {n}, holding {hold}");
                held.push(s.seen().busy.clone());
                while held.len() > hold {
                    held.remove(0).set(false);
                }
                if n == 100 {
                    s.rest();
                    assert_eq!(s.count(), 1);
                }
            }
            // One that lets go at once needs one; one that holds what it shows, two.
            assert_eq!((s.count(), skipped > 0), ((hold + 1).min(MOST), hold >= MOST), "holding {hold}");
        }
    }

    #[test]
    fn from_an_image_of_its_own_and_back() {
        let mut s = Sheets::<Paper>::default();
        assert!(dot(&mut s, &NONE, 1) && dot(&mut s, &NONE, 2));
        let mut pm = Pixmap::new(SIZE.0, SIZE.1).unwrap();
        pm.data_mut().copy_from_slice(&s.seen().data);
        pm.data_mut()[4 * 20] = 77;
        // With no room, the frame is not lost: it has to be given again.
        s.list.push(One { sheet: Paper::new(SIZE).unwrap(), stale: vec![whole(SIZE)], unused: 0 });
        s.list[2].sheet.busy.set(true);
        let spot = [Area::new(4, 2, 5, 3)];
        assert!(s.give(&pm, &spot, || None).is_none());
        s.list[1].sheet.busy.set(false);
        assert_eq!(s.give(&pm, &spot, || None).unwrap().data, pm.data());
        s.list[2].sheet.busy.set(false);
        assert_eq!(s.lend(SIZE, false, || None).unwrap().0.data_mut(), pm.data());
        // Another size: it starts from scratch.
        assert!(s.lend((4, 4), false, || Paper::new((4, 4))).unwrap().1);
    }

    #[test]
    fn the_extra_one_goes_away() {
        let mut s = Sheets::<Paper>::default();
        (1..=3).for_each(|n| assert!(dot(&mut s, &NONE, n)));
        assert_eq!(s.count(), 3);
        for n in 4..=100 {
            s.list.iter().for_each(|o| o.sheet.busy.set(false));
            assert!(dot(&mut s, &NONE, n));
        }
        assert_eq!(s.count(), 1);
    }
}
