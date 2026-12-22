//! Animation curves and springs. Time is always `f64` in seconds (monotonic),
//! passed in by the caller: that keeps the tests deterministic.

pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0) - 1.0;
    t * t * t + 1.0
}

pub fn ease_in_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t
}

pub fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

pub fn ease_out_quint(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(5)
}

/// Goes slightly past the end and comes back (like a "pop").
pub fn ease_out_back(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let c1 = 1.70158;
    let c3 = c1 + 1.0;
    1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
}

/// Damped elastic bounce.
pub fn ease_out_elastic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t == 0.0 || t == 1.0 {
        return t;
    }
    let c4 = (2.0 * std::f32::consts::PI) / 3.0;
    2f32.powf(-10.0 * t) * ((t * 10.0 - 0.75) * c4).sin() + 1.0
}

pub fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Critically damped spring for values that follow a target (positions, opacities).
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub pos: f32,
    pub vel: f32,
    pub target: f32,
    /// Angular frequency (higher = faster).
    pub omega: f32,
    /// 1.0 = no bounce; below 1 it bounces.
    pub zeta: f32,
}

impl Spring {
    pub fn new(pos: f32, omega: f32) -> Self {
        Self { pos, vel: 0.0, target: pos, omega, zeta: 1.0 }
    }

    pub fn bouncy(pos: f32, omega: f32, zeta: f32) -> Self {
        Self { pos, vel: 0.0, target: pos, omega, zeta }
    }

    pub fn set(&mut self, target: f32) {
        self.target = target;
    }

    pub fn snap(&mut self, v: f32) {
        self.pos = v;
        self.target = v;
        self.vel = 0.0;
    }

    pub fn settled(&self) -> bool {
        (self.pos - self.target).abs() < 0.001 && self.vel.abs() < 0.01
    }

    /// Advances `dt` seconds. Returns true if it moved (there is something new to draw).
    pub fn step(&mut self, dt: f32) -> bool {
        if self.settled() {
            self.pos = self.target;
            self.vel = 0.0;
            return false;
        }
        // Semi-implicit integration in small steps, for stability.
        let mut left = dt.clamp(0.0, 0.1);
        while left > 0.0 {
            let h = left.min(1.0 / 240.0);
            let acc = -2.0 * self.zeta * self.omega * self.vel - self.omega * self.omega * (self.pos - self.target);
            self.vel += acc * h;
            self.pos += self.vel * h;
            left -= h;
        }
        if self.settled() {
            // Right on the target. It moved: this last frame has to be drawn too.
            self.snap(self.target);
        }
        true
    }
}

/// Fixed-duration interpolation.
#[derive(Clone, Copy, Debug)]
pub struct Tween {
    pub from: f32,
    pub to: f32,
    pub start: f64,
    pub dur: f32,
}

impl Tween {
    pub fn fixed(v: f32) -> Self {
        Self { from: v, to: v, start: 0.0, dur: 0.0 }
    }

    pub fn progress(&self, now: f64) -> f32 {
        if self.dur <= 0.0 {
            return 1.0;
        }
        (((now - self.start) as f32) / self.dur).clamp(0.0, 1.0)
    }

    pub fn value(&self, now: f64, ease: fn(f32) -> f32) -> f32 {
        let t = ease(self.progress(now));
        self.from + (self.to - self.from) * t
    }

    pub fn done(&self, now: f64) -> bool {
        self.progress(now) >= 1.0
    }

    /// Restarts toward `to` from the current value.
    pub fn retarget(&mut self, to: f32, now: f64, dur: f32, ease: fn(f32) -> f32) {
        if (self.to - to).abs() < f32::EPSILON {
            return;
        }
        self.from = self.value(now, ease);
        self.to = to;
        self.start = now;
        self.dur = dur;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_arrives_and_stops() {
        let mut s = Spring::new(0.0, 18.0);
        s.set(1.0);
        let mut steps = 0;
        while s.step(1.0 / 60.0) {
            steps += 1;
            assert!(steps < 600, "the spring does not stop");
        }
        assert!((s.pos - 1.0).abs() < 0.01);
    }

    #[test]
    fn curves_at_the_ends() {
        for f in [ease_out_cubic, ease_in_out_cubic, ease_out_back, ease_out_quint, ease_out_elastic] {
            assert!(f(0.0).abs() < 1e-4);
            assert!((f(1.0) - 1.0).abs() < 1e-4);
        }
    }

    #[test]
    fn tween_retarget_continues() {
        let mut t = Tween { from: 0.0, to: 1.0, start: 0.0, dur: 1.0 };
        let middle = t.value(0.5, ease_out_cubic);
        t.retarget(0.0, 0.5, 1.0, ease_out_cubic);
        assert!((t.value(0.5, ease_out_cubic) - middle).abs() < 1e-5);
    }
}
