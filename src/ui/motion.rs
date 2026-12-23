//! Time-based eased values. Every transition runs for `DURATION` with an
//! ease-out curve; with reduced motion they jump straight to their target.

use std::collections::HashMap;
use std::hash::Hash;
use std::time::{Duration, Instant};

/// How long a transition takes: hover, selection, menus, popups, tab insert and remove.
pub const DURATION: Duration = Duration::from_millis(150);

/// Cubic ease-out: fast at first, settling at the end. `t` is clamped to 0..=1.
pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

#[derive(Clone, Copy, Debug)]
struct Run {
    from: f32,
    to: f32,
    start: Instant,
}

/// Eased values by key. Call `frame` once per drawn frame, then `to` with each
/// key's target. `busy` says whether another frame is needed.
pub struct Motion<K> {
    runs: HashMap<K, Run>,
    instant: bool,
    now: Instant,
    epoch: Instant,
    keep: bool,
}

impl<K: Hash + Eq + Copy> Default for Motion<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Hash + Eq + Copy> Motion<K> {
    pub fn new() -> Self {
        let now = Instant::now();
        Self { runs: HashMap::new(), instant: false, now, epoch: now, keep: false }
    }

    /// Reduced motion: values jump to their targets.
    pub fn set_instant(&mut self, instant: bool) {
        self.instant = instant;
    }

    /// The clock at the start of the frame.
    #[cfg(test)]
    pub fn now(&self) -> Instant {
        self.now
    }

    /// The value of `key` at the frame start.
    #[cfg(test)]
    pub fn get(&self, key: K) -> Option<f32> {
        self.value_at(key, self.now)
    }

    /// Starts a frame: reads the clock and forgets transitions that have ended.
    pub fn frame(&mut self) {
        self.now = Instant::now();
        self.keep = false;
        let now = self.now;
        self.runs.retain(|_, run| now.duration_since(run.start) < DURATION);
    }

    /// The clock of the current frame.
    /// The value of `key` at `now`, if it has one.
    pub fn value_at(&self, key: K, now: Instant) -> Option<f32> {
        let run = self.runs.get(&key)?;
        if self.instant {
            return Some(run.to);
        }
        let t = now.saturating_duration_since(run.start).as_secs_f32() / DURATION.as_secs_f32();
        Some(run.from + (run.to - run.from) * ease_out(t))
    }

    /// Eases `key` towards `target` from its current value. A new key starts at
    /// `target`. Returns the value for this frame.
    pub fn to(&mut self, key: K, target: f32) -> f32 {
        let now = self.now;
        let current = self.value_at(key, now);
        match current {
            None => {
                self.runs.insert(key, Run { from: target, to: target, start: now });
                target
            }
            Some(_) if self.instant => {
                self.runs.insert(key, Run { from: target, to: target, start: now });
                target
            }
            Some(value) => {
                let run = self.runs.get(&key).copied();
                if run.is_none_or(|r| r.to != target) {
                    self.runs.insert(key, Run { from: value, to: target, start: now });
                }
                let value = self.value_at(key, now).unwrap_or(target);
                if (value - target).abs() > f32::EPSILON {
                    self.keep = true;
                }
                value
            }
        }
    }

    /// Sets `key` at once, with no transition.
    pub fn set(&mut self, key: K, value: f32) {
        self.runs.insert(key, Run { from: value, to: value, start: self.now });
    }

    /// The value of `key` as of the current frame, if it has one.
    /// Asks for another frame, for animations that run on time (spinners, sliding).
    pub fn keep_busy(&mut self) {
        self.keep = true;
    }

    /// Whether another frame is needed.
    pub fn busy(&self) -> bool {
        self.keep
    }

    /// Seconds since the motion was made, as of the current frame.
    pub fn time(&self) -> f32 {
        self.now.duration_since(self.epoch).as_secs_f32()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_starts_fast_and_lands_on_the_target() {
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert!(ease_out(0.5) > 0.5, "ease-out is ahead of linear at the middle");
        assert!(ease_out(0.25) < ease_out(0.5));
    }

    #[test]
    fn a_transition_takes_150_ms() {
        let mut motion = Motion::<u8>::new();
        let start = motion.now();
        motion.set(1, 0.0);
        motion.runs.get_mut(&1).expect("run").start = start;
        motion.now = start;
        assert_eq!(motion.to(1, 1.0), 0.0);
        assert!(motion.busy());
        let half = start + Duration::from_millis(75);
        let mid = motion.value_at(1, half).expect("value");
        assert!(mid > 0.5 && mid < 1.0, "mid-way is part way: {mid}");
        let end = start + DURATION;
        assert_eq!(motion.value_at(1, end), Some(1.0));
    }

    #[test]
    fn reduced_motion_jumps_to_the_target() {
        let mut motion = Motion::<u8>::new();
        motion.set_instant(true);
        motion.set(1, 0.0);
        assert_eq!(motion.to(1, 1.0), 1.0);
        assert_eq!(motion.get(1), Some(1.0));
    }
}
