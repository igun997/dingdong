//! Damped spring used for every island motion. Unlike a fixed-duration tween it
//! keeps its velocity when the target flips mid-flight, so interrupted
//! expand/collapse transitions stay fluid.

#[derive(Debug, Clone, Copy)]
pub struct Spring {
    pub x: f32,
    pub target: f32,
    v: f32,
    k: f32,
    c: f32,
}

const SUBSTEP: f32 = 1.0 / 240.0;
const EPS_X: f32 = 0.0005;
const EPS_V: f32 = 0.005;

impl Spring {
    /// `damping_ratio` < 1 overshoots (bouncy), 1 is critically damped.
    pub fn new(x: f32, stiffness: f32, damping_ratio: f32) -> Self {
        Self {
            x,
            target: x,
            v: 0.0,
            k: stiffness,
            c: 2.0 * damping_ratio * stiffness.sqrt(),
        }
    }

    /// Advance by `dt` seconds. Returns `true` while still moving; once settled
    /// the value snaps to the target so the caller can stop requesting frames.
    pub fn step(&mut self, dt: f32) -> bool {
        if self.settled() {
            self.x = self.target;
            self.v = 0.0;
            return false;
        }
        let n = (dt / SUBSTEP).ceil().max(1.0) as u32;
        let h = dt / n as f32;
        for _ in 0..n {
            // semi-implicit Euler: stable for the stiffness range used here
            let a = self.k * (self.target - self.x) - self.c * self.v;
            self.v += a * h;
            self.x += self.v * h;
        }
        if self.settled() {
            self.x = self.target;
            self.v = 0.0;
            return false;
        }
        true
    }

    pub fn settled(&self) -> bool {
        (self.x - self.target).abs() < EPS_X && self.v.abs() < EPS_V
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &mut Spring) -> (f32, usize) {
        let (mut peak, mut frames) = (s.x, 0);
        while s.step(1.0 / 60.0) {
            peak = peak.max(s.x);
            frames += 1;
            assert!(frames < 600, "never settled");
        }
        (peak, frames)
    }

    #[test]
    fn bouncy_spring_overshoots_then_settles() {
        let mut s = Spring::new(0.0, 380.0, 0.6);
        s.target = 1.0;
        let (peak, frames) = run(&mut s);
        assert!(peak > 1.02, "expected overshoot, peak={peak}");
        assert_eq!(s.x, 1.0);
        assert!(
            frames < 120,
            "should settle within 2s, took {frames} frames"
        );
    }

    #[test]
    fn critically_damped_never_overshoots() {
        let mut s = Spring::new(0.0, 300.0, 1.0);
        s.target = 1.0;
        let (peak, _) = run(&mut s);
        assert!(peak <= 1.0 + 1e-3, "peak={peak}");
    }

    #[test]
    fn retarget_keeps_velocity() {
        let mut s = Spring::new(0.0, 380.0, 0.6);
        s.target = 1.0;
        for _ in 0..6 {
            s.step(1.0 / 60.0);
        }
        let mid = s.x;
        s.target = 0.0;
        s.step(1.0 / 60.0);
        // still moving upward for a moment: no instant snap back
        assert!(s.x > mid * 0.5, "x={} mid={mid}", s.x);
        run(&mut s);
        assert_eq!(s.x, 0.0);
    }
}
