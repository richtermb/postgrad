//! Mouse-shake gesture detection.
//!
//! The detector is fed raw cursor positions with explicit millisecond
//! timestamps. On each axis it tracks strokes (monotonic runs of motion) and
//! counts a *reversal* whenever a stroke that was long and fast enough turns
//! around. A shake is a run of reversals that keeps going for the configured
//! duration at a minimum average rate.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sensitivity {
    Low,
    #[default]
    Medium,
    High,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShakeConfig {
    /// How long the shaking has to be sustained before it triggers.
    pub duration_ms: u64,
    /// After triggering, ignore all input for this long.
    pub cooldown_ms: u64,
    /// Extra pause tolerated between two reversals on top of the interval
    /// implied by `min_reversals_per_sec` before the gesture is abandoned.
    pub gap_ms: u64,
    /// Minimum length of a stroke, in screen points, for its end to count.
    pub min_amplitude: f64,
    /// Minimum average speed of a stroke, in points per second.
    pub min_speed: f64,
    /// Minimum average number of direction reversals per second.
    pub min_reversals_per_sec: f64,
}

impl ShakeConfig {
    pub fn new(sensitivity: Sensitivity, seconds: f64) -> Self {
        let (min_amplitude, min_speed, min_reversals_per_sec) = match sensitivity {
            Sensitivity::Low => (110.0, 450.0, 5.0),
            Sensitivity::Medium => (60.0, 220.0, 4.0),
            Sensitivity::High => (30.0, 100.0, 3.0),
        };
        let seconds = if seconds.is_finite() {
            seconds.clamp(0.5, 10.0)
        } else {
            2.0
        };
        Self {
            duration_ms: (seconds * 1000.0).round() as u64,
            cooldown_ms: 5000,
            gap_ms: 350,
            min_amplitude,
            min_speed,
            min_reversals_per_sec,
        }
    }

    fn max_reversal_interval_ms(&self) -> u64 {
        (1000.0 / self.min_reversals_per_sec.max(0.1)) as u64 + self.gap_ms
    }

    fn hysteresis(&self) -> f64 {
        (self.min_amplitude * 0.2).max(3.0)
    }
}

impl Default for ShakeConfig {
    fn default() -> Self {
        Self::new(Sensitivity::Medium, 2.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShakeEvent {
    /// Nothing that looks like a shake is going on.
    None,
    /// A shake is under way; the value is the completed fraction in `0..1`.
    Progress(f32),
    /// The shake was sustained for the full duration. Fired once, followed by
    /// the cooldown.
    Triggered,
}

/// Number of reversals before progress is reported, so that a single flick or
/// an ordinary change of direction never flashes any UI.
const MIN_REVERSALS_FOR_PROGRESS: usize = 3;

#[derive(Debug, Clone, Default)]
struct Axis {
    /// -1 / +1 once the stroke direction is known, 0 before.
    dir: i8,
    start: f64,
    start_t: u64,
    extreme: f64,
    extreme_t: u64,
    /// Timestamps of the valid reversals of the current run.
    reversals: VecDeque<u64>,
}

impl Axis {
    fn restart(&mut self, p: f64, t: u64) {
        self.dir = 0;
        self.start = p;
        self.start_t = t;
        self.extreme = p;
        self.extreme_t = t;
        self.reversals.clear();
    }

    fn feed(&mut self, p: f64, t: u64, cfg: &ShakeConfig) {
        let hysteresis = cfg.hysteresis();
        if self.dir == 0 {
            let delta = p - self.start;
            if delta.abs() >= hysteresis {
                self.dir = if delta > 0.0 { 1 } else { -1 };
                self.extreme = p;
                self.extreme_t = t;
            }
            return;
        }
        let dir = f64::from(self.dir);
        if (p - self.extreme) * dir >= 0.0 {
            self.extreme = p;
            self.extreme_t = t;
            return;
        }
        if (self.extreme - p) * dir < hysteresis {
            return;
        }
        // The stroke turned around at `extreme`.
        let amplitude = (self.extreme - self.start).abs();
        let elapsed_ms = self.extreme_t.saturating_sub(self.start_t);
        let fast_enough =
            elapsed_ms == 0 || amplitude * 1000.0 / elapsed_ms as f64 >= cfg.min_speed;
        if amplitude >= cfg.min_amplitude && fast_enough {
            if let Some(&last) = self.reversals.back() {
                if self.extreme_t.saturating_sub(last) > cfg.max_reversal_interval_ms() {
                    self.reversals.clear();
                }
            }
            self.reversals.push_back(self.extreme_t);
        }
        self.start = self.extreme;
        self.start_t = self.extreme_t;
        self.dir = -self.dir;
        self.extreme = p;
        self.extreme_t = t;
    }

    /// Returns the completed fraction of the gesture (`>= 1.0` means done).
    fn progress(&mut self, now: u64, cfg: &ShakeConfig) -> f64 {
        // Small allowance for the lag between a reversal happening and it
        // being detected (the cursor has to travel back by the hysteresis).
        if let Some(&last) = self.reversals.back() {
            if now.saturating_sub(last) > cfg.max_reversal_interval_ms() + 100 {
                self.reversals.clear();
            }
        }
        loop {
            let n = self.reversals.len();
            if n < MIN_REVERSALS_FOR_PROGRESS {
                return 0.0;
            }
            let span_ms = self.reversals[n - 1] - self.reversals[0];
            if span_ms == 0 {
                return 0.0;
            }
            let rate = (n - 1) as f64 * 1000.0 / span_ms as f64;
            let rate_ok = rate >= cfg.min_reversals_per_sec;
            let fraction = span_ms as f64 / cfg.duration_ms.max(1) as f64;
            if fraction >= 1.0 && !rate_ok {
                // Long enough but too slow overall: slide the window so that a
                // later, faster stretch can still qualify.
                self.reversals.pop_front();
                continue;
            }
            return if rate_ok {
                fraction
            } else {
                (fraction * rate / cfg.min_reversals_per_sec).min(0.99)
            };
        }
    }
}

#[derive(Debug, Clone)]
pub struct ShakeDetector {
    config: ShakeConfig,
    x: Axis,
    y: Axis,
    last_t: Option<u64>,
    cooldown_until: Option<u64>,
}

impl ShakeDetector {
    pub fn new(config: ShakeConfig) -> Self {
        Self {
            config,
            x: Axis::default(),
            y: Axis::default(),
            last_t: None,
            cooldown_until: None,
        }
    }

    pub fn config(&self) -> &ShakeConfig {
        &self.config
    }

    /// Replace the configuration (e.g. after a settings change) and forget any
    /// gesture in progress. A running cooldown is kept.
    pub fn set_config(&mut self, config: ShakeConfig) {
        self.config = config;
        self.reset();
    }

    /// Forget any gesture in progress. Call this on mouse-button presses so a
    /// drag is never mistaken for the start of a shake.
    pub fn reset(&mut self) {
        self.last_t = None;
        self.x.reversals.clear();
        self.y.reversals.clear();
    }

    /// Feed one cursor sample. `t_ms` is a monotonic timestamp in milliseconds.
    pub fn feed(&mut self, x: f64, y: f64, t_ms: u64) -> ShakeEvent {
        if let Some(until) = self.cooldown_until {
            if t_ms < until {
                return ShakeEvent::None;
            }
            self.cooldown_until = None;
            self.last_t = None;
        }
        if !x.is_finite() || !y.is_finite() {
            return ShakeEvent::None;
        }
        let stale = match self.last_t {
            None => true,
            // Time going backwards or a long silence: start from scratch.
            Some(last) => t_ms < last || t_ms - last > self.config.max_reversal_interval_ms(),
        };
        self.last_t = Some(t_ms);
        if stale {
            self.x.restart(x, t_ms);
            self.y.restart(y, t_ms);
            return ShakeEvent::None;
        }
        self.x.feed(x, t_ms, &self.config);
        self.y.feed(y, t_ms, &self.config);
        let progress = self
            .x
            .progress(t_ms, &self.config)
            .max(self.y.progress(t_ms, &self.config));
        if progress >= 1.0 {
            self.cooldown_until = Some(t_ms + self.config.cooldown_ms);
            self.reset();
            ShakeEvent::Triggered
        } else if progress > 0.0 {
            ShakeEvent::Progress(progress as f32)
        } else {
            ShakeEvent::None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP_MS: u64 = 8;

    /// Triangle wave around 0 with the given peak-to-peak size and period.
    fn triangle(t_ms: u64, peak_to_peak: f64, period_ms: u64) -> f64 {
        let phase = (t_ms % period_ms) as f64 / period_ms as f64;
        let unit = if phase < 0.5 {
            phase * 2.0
        } else {
            2.0 - phase * 2.0
        };
        (unit - 0.5) * peak_to_peak
    }

    /// Runs a trace through the detector; returns the trigger times.
    fn run(
        det: &mut ShakeDetector,
        from_ms: u64,
        to_ms: u64,
        pos: impl Fn(u64) -> (f64, f64),
    ) -> Vec<u64> {
        let mut triggers = Vec::new();
        let mut t = from_ms;
        while t < to_ms {
            let (x, y) = pos(t);
            if det.feed(x, y, t) == ShakeEvent::Triggered {
                triggers.push(t);
            }
            t += STEP_MS;
        }
        triggers
    }

    fn medium() -> ShakeDetector {
        ShakeDetector::new(ShakeConfig::default())
    }

    #[test]
    fn horizontal_shake_triggers_after_about_the_duration() {
        let mut det = medium();
        let triggers = run(&mut det, 0, 4000, |t| {
            (500.0 + triangle(t, 220.0, 250), 300.0)
        });
        assert_eq!(triggers.len(), 1, "{triggers:?}");
        assert!((2000..2700).contains(&triggers[0]), "{triggers:?}");
    }

    #[test]
    fn vertical_and_diagonal_shakes_trigger() {
        let mut det = medium();
        let triggers = run(&mut det, 0, 3500, |t| (100.0, triangle(t, 180.0, 300)));
        assert_eq!(triggers.len(), 1);
        let mut det = medium();
        let triggers = run(&mut det, 0, 3500, |t| {
            let v = triangle(t, 160.0, 240);
            (v, -v)
        });
        assert_eq!(triggers.len(), 1);
    }

    #[test]
    fn progress_rises_before_trigger() {
        let mut det = medium();
        let mut last = 0.0f32;
        let mut seen = 0;
        let mut t = 0;
        loop {
            match det.feed(triangle(t, 200.0, 250), 0.0, t) {
                ShakeEvent::Progress(p) => {
                    assert!((0.0..1.0).contains(&p));
                    assert!(p + 1e-6 >= last, "progress went backwards");
                    last = p;
                    seen += 1;
                }
                ShakeEvent::Triggered => break,
                ShakeEvent::None => assert!(seen == 0, "progress dropped out mid-shake"),
            }
            t += STEP_MS;
            assert!(t < 5000, "never triggered");
        }
        assert!(seen > 50);
        assert!(last > 0.9);
    }

    #[test]
    fn slow_wiggle_does_not_trigger() {
        // One reversal every 500 ms: deliberate back-and-forth, not a shake.
        let mut det = medium();
        assert!(run(&mut det, 0, 15_000, |t| (triangle(t, 300.0, 1000), 0.0)).is_empty());
        // 3 reversals per second is still below the medium threshold of 4.
        let mut det = medium();
        assert!(run(&mut det, 0, 15_000, |t| (triangle(t, 300.0, 666), 0.0)).is_empty());
    }

    #[test]
    fn single_flick_does_not_trigger() {
        let mut det = medium();
        let triggers = run(&mut det, 0, 6000, |t| {
            if t < 500 {
                (triangle(t, 250.0, 250), 0.0)
            } else {
                (triangle(500, 250.0, 250), 0.0)
            }
        });
        assert!(triggers.is_empty());
    }

    #[test]
    fn straight_moves_and_idle_do_not_trigger() {
        let mut det = medium();
        assert!(run(&mut det, 0, 5000, |t| (t as f64 * 1.5, t as f64 * 0.4)).is_empty());
        let mut det = medium();
        assert!(run(&mut det, 0, 5000, |_| (640.0, 400.0)).is_empty());
        // Back and forth across the screen once, with a pause (e.g. dragging a
        // window somewhere and returning).
        let mut det = medium();
        let triggers = run(&mut det, 0, 6000, |t| match t {
            0..=999 => (t as f64, 0.0),
            1000..=2999 => (1000.0, 0.0),
            _ => (1000.0 - (t - 3000) as f64 * 0.5, 0.0),
        });
        assert!(triggers.is_empty());
    }

    #[test]
    fn small_jitter_does_not_trigger() {
        for sensitivity in [Sensitivity::Low, Sensitivity::Medium, Sensitivity::High] {
            let mut det = ShakeDetector::new(ShakeConfig::new(sensitivity, 2.0));
            let triggers = run(&mut det, 0, 10_000, |t| {
                (triangle(t, 12.0, 96), triangle(t + 24, 9.0, 80))
            });
            assert!(triggers.is_empty(), "{sensitivity:?}");
        }
    }

    #[test]
    fn slow_circles_do_not_trigger() {
        for sensitivity in [Sensitivity::Low, Sensitivity::Medium, Sensitivity::High] {
            let mut det = ShakeDetector::new(ShakeConfig::new(sensitivity, 2.0));
            let triggers = run(&mut det, 0, 12_000, |t| {
                let angle = t as f64 / 1500.0 * std::f64::consts::TAU;
                (200.0 * angle.cos(), 200.0 * angle.sin())
            });
            assert!(triggers.is_empty(), "{sensitivity:?}");
        }
    }

    #[test]
    fn scrolling_with_pauses_does_not_trigger() {
        // Short bursts of wiggle separated by reading pauses.
        let mut det = medium();
        let triggers = run(&mut det, 0, 20_000, |t| {
            if t % 2000 < 700 {
                (triangle(t, 200.0, 250), 0.0)
            } else {
                (0.0, 0.0)
            }
        });
        assert!(triggers.is_empty());
    }

    #[test]
    fn cooldown_blocks_retrigger_then_allows_it() {
        let mut det = medium();
        let triggers = run(&mut det, 0, 16_000, |t| (triangle(t, 220.0, 250), 0.0));
        assert_eq!(triggers.len(), 2, "{triggers:?}");
        let gap = triggers[1] - triggers[0];
        // Cooldown (5 s) plus a fresh full shake (~2 s).
        assert!((7000..8000).contains(&gap), "{gap}");
    }

    #[test]
    fn short_hesitation_is_tolerated_but_long_pause_resets() {
        let shake_with_pause = |pause_ms: u64| {
            move |t: u64| {
                let moving = if t < 1000 {
                    t
                } else if t < 1000 + pause_ms {
                    1000
                } else {
                    t - pause_ms
                };
                (triangle(moving, 220.0, 200), 0.0)
            }
        };
        let mut det = medium();
        let triggers = run(&mut det, 0, 6000, shake_with_pause(250));
        assert_eq!(triggers.len(), 1);
        assert!(triggers[0] < 2900, "{triggers:?}");

        let mut det = medium();
        let triggers = run(&mut det, 0, 6000, shake_with_pause(900));
        assert_eq!(triggers.len(), 1);
        // Everything before the pause was thrown away.
        assert!(triggers[0] >= 1900 + 2000, "{triggers:?}");
    }

    #[test]
    fn sensitivity_presets_change_what_counts() {
        // A gentle shake: 45 pt strokes, 3.3 reversals per second.
        let gentle = |t: u64| (triangle(t, 45.0, 600), 0.0);
        let mut high = ShakeDetector::new(ShakeConfig::new(Sensitivity::High, 2.0));
        assert_eq!(run(&mut high, 0, 4000, gentle).len(), 1);
        let mut med = medium();
        assert!(run(&mut med, 0, 4000, gentle).is_empty());
        // A firm shake that medium accepts is too small for low.
        let firm = |t: u64| (triangle(t, 90.0, 300), 0.0);
        let mut med = medium();
        assert_eq!(run(&mut med, 0, 4000, firm).len(), 1);
        let mut low = ShakeDetector::new(ShakeConfig::new(Sensitivity::Low, 2.0));
        assert!(run(&mut low, 0, 4000, firm).is_empty());
    }

    #[test]
    fn duration_setting_is_respected_and_reset_clears_progress() {
        let mut det = ShakeDetector::new(ShakeConfig::new(Sensitivity::Medium, 1.0));
        let triggers = run(&mut det, 0, 3000, |t| (triangle(t, 220.0, 250), 0.0));
        assert!((1000..1700).contains(&triggers[0]), "{triggers:?}");

        let mut det = medium();
        assert!(run(&mut det, 0, 1500, |t| (triangle(t, 220.0, 250), 0.0)).is_empty());
        det.reset();
        let triggers = run(&mut det, 1500, 6000, |t| (triangle(t, 220.0, 250), 0.0));
        assert!(triggers[0] >= 3500, "{triggers:?}");
    }

    #[test]
    fn config_clamps_bad_durations() {
        assert_eq!(
            ShakeConfig::new(Sensitivity::Medium, f64::NAN).duration_ms,
            2000
        );
        assert_eq!(ShakeConfig::new(Sensitivity::Medium, 0.0).duration_ms, 500);
        assert_eq!(
            ShakeConfig::new(Sensitivity::Medium, 99.0).duration_ms,
            10_000
        );
    }
}
