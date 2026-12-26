//! The size of a window over time: which one it goes back to when it stops being maximized, and which
//! one the next window opens with.

use crate::screen::Conf;

type Size = (f32, f32);

/// How long the desktop may take to say that a window is maximized after giving it the size (X11
/// reports them separately).
const LATE: f64 = 0.5;

/// What is remembered from one time to the next: the size when it is not maximized (without the
/// shadow), and whether it was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub size: Size,
    pub maximized: bool,
}

impl Place {
    /// `None`: it is not something this wrote, or no window can be like that.
    pub fn parse(text: &str) -> Option<Place> {
        let mut it = text.split_whitespace();
        let mut side = || it.next()?.parse::<u32>().ok().filter(|v| (120..=16000).contains(v)).map(|v| v as f32);
        let size = (side()?, side()?);
        Some(Place { size, maximized: it.next() == Some("maximized") })
    }

    pub fn text(&self) -> String {
        let max = if self.maximized { " maximized" } else { "" };
        format!("{} {}{max}\n", self.size.0.round(), self.size.1.round())
    }
}

/// The size of a window, without the shadow.
#[derive(Clone, Copy, Debug)]
pub struct Sizes {
    pub now: Size,
    /// The one from before maximizing it, putting it against an edge or going full screen.
    free: Size,
    /// It was already seen with a size of its own.
    placed: bool,
    /// How it opened.
    opened: Option<Place>,
    /// Somebody changed it since then.
    touched: bool,
    /// The last change of `free`: when, what it was before, and what the desktop said.
    last: Option<(f64, Size, Size)>,
}

impl Sizes {
    pub fn new(size: Size) -> Sizes {
        Sizes { now: size, free: size, placed: false, opened: None, touched: false, last: None }
    }

    /// What the desktop says; `m` is what the shadow adds.
    pub fn configure(&mut self, c: &Conf, m: f32, t: f64) {
        let size = match c.size {
            Some((a, b)) if c.whole => (a - m, b - m),
            Some(s) => s,
            // It goes back to its previous size. The first time, without exceeding the screen: it may be
            // a smaller one than last time.
            None => match c.bounds {
                Some(b) if !self.placed => (self.free.0.min(b.0 - 20.0), self.free.1.min(b.1 - 20.0)),
                _ => self.free,
            },
        };
        self.now = (size.0.max(120.0), size.1.max(80.0));
        if c.state.maximized || c.state.fullscreen || c.tiled {
            // That size was already the maximized one.
            if let (Some((at, before, said)), Some(s)) = (self.last.take(), c.size)
                && said == s
                && t - at < LATE
            {
                self.free = before;
            }
        } else {
            self.placed = true;
            if self.free != self.now {
                self.last = c.size.map(|s| (t, self.free, s));
                self.free = self.now;
            }
        }
        if !c.state.fullscreen {
            let p = Place { size: self.free, maximized: c.state.maximized };
            let o = *self.opened.get_or_insert(p);
            // The desktop rounds: less than a point is not a change.
            let far = |a: f32, b: f32| (a - b).abs() >= 1.0;
            self.touched |= p.maximized != o.maximized || far(p.size.0, o.size.0) || far(p.size.1, o.size.1);
        }
    }

    /// What there is to remember of it: nothing if it is still as it opened.
    pub fn chosen(&self, maximized: bool) -> Option<Place> {
        self.touched.then_some(Place { size: self.free, maximized })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use termkyn_core::face::WindowState;

    fn conf(size: Option<Size>) -> Conf {
        Conf { size, whole: false, bounds: None, scale: 1.5, tiled: false, state: WindowState::default() }
    }

    fn max(size: Option<Size>) -> Conf {
        let c = conf(size);
        Conf { state: WindowState { maximized: true, ..c.state }, ..c }
    }

    #[test]
    fn what_is_written_is_read() {
        for p in [Place { size: (1024.0, 640.0), maximized: false }, Place { size: (900.0, 505.0), maximized: true }] {
            assert_eq!(Place::parse(&p.text()), Some(p));
        }
        assert_eq!(Place { size: (900.4, 505.6), maximized: false }.text(), "900 506\n");
        for bad in ["", "900", "900 x", "-900 500", "NaN 500", "inf inf", "0 0", "119 500", "900 99999", "1e3 500"] {
            assert_eq!(Place::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_window_nobody_touched_leaves_nothing() {
        // It opens, gets the focus, and the desktop rounds its size.
        let mut s = Sizes::new((912.5, 600.25));
        s.configure(&Conf { bounds: Some((1700.0, 940.0)), ..conf(None) }, 0.0, 0.0);
        assert_eq!(s.now, (912.5, 600.25));
        s.configure(&conf(Some((912.0, 600.0))), 0.0, 1.0);
        assert_eq!(s.chosen(false), None);
        // On a smaller screen it is trimmed, and that is not a choice either.
        let mut s = Sizes::new((2000.0, 1200.0));
        s.configure(&Conf { bounds: Some((1280.0, 700.0)), ..conf(None) }, 0.0, 0.0);
        assert_eq!((s.now, s.chosen(false)), ((1260.0, 680.0), None));
    }

    #[test]
    fn the_size_given_by_hand_is_remembered() {
        let mut s = Sizes::new((912.0, 600.0));
        s.configure(&conf(None), 0.0, 0.0);
        s.configure(&conf(Some((1300.0, 750.0))), 0.0, 5.0);
        assert_eq!(s.chosen(false), Some(Place { size: (1300.0, 750.0), maximized: false }));
        // In X11 the shadow comes counted.
        let mut s = Sizes::new((900.0, 600.0));
        s.configure(&Conf { whole: true, ..conf(Some((948.0, 648.0))) }, 48.0, 0.0);
        s.configure(&Conf { whole: true, ..conf(Some((1048.0, 748.0))) }, 48.0, 1.0);
        assert_eq!(s.chosen(false).map(|p| p.size), Some((1000.0, 700.0)));
    }

    #[test]
    fn maximized_keeps_the_size_to_go_back_to() {
        let mut s = Sizes::new((912.0, 600.0));
        s.configure(&conf(None), 0.0, 0.0);
        s.configure(&max(Some((1700.0, 940.0))), 0.0, 5.0);
        assert_eq!(s.now, (1700.0, 940.0));
        assert_eq!(s.chosen(true), Some(Place { size: (912.0, 600.0), maximized: true }));
        s.configure(&conf(None), 0.0, 9.0);
        assert_eq!(s.now, (912.0, 600.0));
        assert_eq!(s.chosen(false), Some(Place { size: (912.0, 600.0), maximized: false }));
    }

    #[test]
    fn opened_maximized_it_goes_back_to_the_last_size() {
        // And if that size does not fit on this screen, to one that does.
        for (saved, back) in [((1300.0, 750.0), (1300.0, 750.0)), ((2400.0, 1300.0), (1680.0, 920.0))] {
            let bounds = Some((1700.0, 940.0));
            let mut s = Sizes::new(saved);
            s.configure(&Conf { bounds, ..max(Some((1700.0, 940.0))) }, 0.0, 0.0);
            assert_eq!((s.now, s.chosen(true)), ((1700.0, 940.0), None));
            s.configure(&Conf { bounds, ..conf(None) }, 0.0, 5.0);
            assert_eq!(s.now, back);
            assert_eq!(s.chosen(false), Some(Place { size: back, maximized: false }));
        }
    }

    #[test]
    fn against_an_edge_or_full_screen_is_not_a_size() {
        let full = |c: Conf| Conf { state: WindowState { fullscreen: true, ..c.state }, ..c };
        for special in [Conf { tiled: true, ..conf(Some((850.0, 940.0))) }, full(conf(Some((1700.0, 1000.0))))] {
            let mut s = Sizes::new((912.0, 600.0));
            s.configure(&conf(None), 0.0, 0.0);
            s.configure(&special, 0.0, 5.0);
            assert_eq!((Some(s.now), s.chosen(false)), (special.size, None));
            s.configure(&conf(None), 0.0, 9.0);
            assert_eq!(s.now, (912.0, 600.0));
        }
    }

    #[test]
    fn the_size_may_arrive_before_saying_it_is_maximized() {
        let big = Some((1700.0, 940.0));
        let x = |c: Conf| Conf { whole: true, ..c };
        let mut s = Sizes::new((900.0, 600.0));
        s.configure(&x(conf(Some((948.0, 648.0)))), 48.0, 0.0);
        s.configure(&x(conf(big)), 48.0, 5.0);
        s.configure(&x(max(big)), 0.0, 5.01);
        assert_eq!(s.chosen(true), Some(Place { size: (900.0, 600.0), maximized: true }));
        // The way back, also in halves.
        s.configure(&x(max(Some((948.0, 648.0)))), 0.0, 9.0);
        s.configure(&x(conf(Some((948.0, 648.0)))), 48.0, 9.01);
        assert_eq!(s.chosen(false), Some(Place { size: (900.0, 600.0), maximized: false }));
        // If it had been that large for a while, that is its size.
        s.configure(&x(conf(big)), 48.0, 20.0);
        s.configure(&x(max(big)), 0.0, 30.0);
        assert_eq!(s.chosen(true).map(|p| p.size), Some((1652.0, 892.0)));
    }
}
