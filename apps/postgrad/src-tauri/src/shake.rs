//! The mouse-shake listener: a sleeping loop that samples the cursor about 60
//! times a second and feeds the core's gesture detector. Nothing is read from
//! the screen here; only the pointer position, which needs no permission.

use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::thread;
use std::time::{Duration, Instant};

use postgrad_core::{Event, ShakeEvent};
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};

use crate::capture::{capture_in_background, cursor_points, Trigger};
use crate::events::{SHAKE_PROGRESS, SHAKE_TRIGGERED};
use crate::platform;
use crate::state::AppState;

/// ~60 Hz while the pointer is moving.
const ACTIVE_INTERVAL: Duration = Duration::from_millis(16);
/// Once the pointer has been still for [`IDLE_AFTER_MS`], sample less often.
const IDLE_INTERVAL: Duration = Duration::from_millis(80);
const IDLE_AFTER_MS: u64 = 1500;
/// While shake capture is paused, only settings changes need noticing.
const PAUSED_INTERVAL: Duration = Duration::from_millis(250);
/// At most ~15 progress events a second.
const PROGRESS_INTERVAL_MS: u64 = 66;

/// Decides which progress values are worth sending to the UI: the first one
/// of a gesture at once, then at most one every [`PROGRESS_INTERVAL_MS`], and
/// a single closing `0` when the gesture ends.
#[derive(Debug, Default)]
pub struct ProgressThrottle {
    last_sent: f32,
    last_sent_at: u64,
}

impl ProgressThrottle {
    pub fn update(&mut self, progress: f32, now_ms: u64) -> Option<f32> {
        let progress = if progress.is_finite() {
            progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let send = if progress == 0.0 {
            self.last_sent != 0.0
        } else {
            self.last_sent == 0.0
                || now_ms.saturating_sub(self.last_sent_at) >= PROGRESS_INTERVAL_MS
        };
        if !send {
            return None;
        }
        self.last_sent = progress;
        self.last_sent_at = now_ms;
        Some(progress)
    }
}

/// How long to sleep before the next sample.
pub fn poll_interval(enabled: bool, still_for_ms: u64) -> Duration {
    if !enabled {
        PAUSED_INTERVAL
    } else if still_for_ms >= IDLE_AFTER_MS {
        IDLE_INTERVAL
    } else {
        ACTIVE_INTERVAL
    }
}

fn send_progress(app: &AppHandle, throttle: &mut ProgressThrottle, progress: f32, now_ms: u64) {
    if let Some(progress) = throttle.update(progress, now_ms) {
        let _ = app.emit(SHAKE_PROGRESS, json!({ "progress": progress }));
    }
}

/// Starts the listener thread. It runs for the life of the process.
pub fn spawn(app: AppHandle) -> std::io::Result<()> {
    let state = app.state::<AppState>().inner().clone();
    // Subscribed before the settings are read, so no change can be missed.
    let events = state.core.subscribe();
    thread::Builder::new()
        .name("postgrad-shake".into())
        .spawn(move || run(app, state, events))
        .map(|_| ())
}

fn run(app: AppHandle, state: AppState, events: Receiver<Event>) {
    let settings = state.core.get_settings();
    let mut enabled = settings.shake_enabled;
    let mut detector = state.core.shake_detector();
    let mut throttle = ProgressThrottle::default();
    let clock = Instant::now();
    let mut last_position: Option<(f64, f64)> = None;
    let mut last_moved_at: u64 = 0;

    loop {
        let now = clock.elapsed().as_millis() as u64;

        // Pick up settings changes (and drain everything else).
        for event in events.try_iter() {
            if let Event::SettingsChanged(settings) = event {
                enabled = settings.shake_enabled;
                detector.set_config(settings.shake_config());
            }
        }

        state.listening.store(enabled, Ordering::Relaxed);
        if !enabled {
            detector.reset();
            send_progress(&app, &mut throttle, 0.0, now);
            thread::sleep(poll_interval(false, 0));
            continue;
        }

        // A drag is never a shake, and a capture in progress needs no second one.
        if state.is_capturing() || platform::mouse_button_down() {
            detector.reset();
            send_progress(&app, &mut throttle, 0.0, now);
            last_moved_at = now;
            thread::sleep(ACTIVE_INTERVAL);
            continue;
        }

        if let Some((x, y)) = cursor_points(&app) {
            if last_position != Some((x, y)) {
                last_position = Some((x, y));
                last_moved_at = now;
            }
            match detector.feed(x, y, now) {
                ShakeEvent::None => send_progress(&app, &mut throttle, 0.0, now),
                ShakeEvent::Progress(progress) => send_progress(&app, &mut throttle, progress, now),
                ShakeEvent::Triggered => {
                    let _ = app.emit(SHAKE_TRIGGERED, ());
                    send_progress(&app, &mut throttle, 0.0, now);
                    capture_in_background(&app, Trigger::Shake);
                }
            }
        }

        thread::sleep(poll_interval(true, now.saturating_sub(last_moved_at)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_throttled_and_closed_with_a_single_zero() {
        let mut throttle = ProgressThrottle::default();
        // Idle: nothing to say.
        assert_eq!(throttle.update(0.0, 0), None);
        // A gesture starts: first value goes out at once.
        assert_eq!(throttle.update(0.10, 1000), Some(0.10));
        assert_eq!(throttle.update(0.12, 1016), None);
        assert_eq!(throttle.update(0.14, 1032), None);
        assert_eq!(throttle.update(0.20, 1066), Some(0.20));
        assert_eq!(throttle.update(0.25, 1100), None);
        // The gesture is abandoned: exactly one zero, immediately.
        assert_eq!(throttle.update(0.0, 1110), Some(0.0));
        assert_eq!(throttle.update(0.0, 1126), None);
        // The next gesture starts at once again.
        assert_eq!(throttle.update(0.05, 1130), Some(0.05));
    }

    #[test]
    fn progress_is_clamped_and_nan_counts_as_zero() {
        let mut throttle = ProgressThrottle::default();
        assert_eq!(throttle.update(3.0, 0), Some(1.0));
        assert_eq!(throttle.update(f32::NAN, 10), Some(0.0));
        assert_eq!(throttle.update(-1.0, 20), None);
    }

    #[test]
    fn polling_slows_down_when_paused_or_still() {
        assert_eq!(poll_interval(true, 0), ACTIVE_INTERVAL);
        assert_eq!(poll_interval(true, IDLE_AFTER_MS - 1), ACTIVE_INTERVAL);
        assert_eq!(poll_interval(true, IDLE_AFTER_MS), IDLE_INTERVAL);
        assert_eq!(poll_interval(false, 0), PAUSED_INTERVAL);
        assert!(IDLE_INTERVAL < Duration::from_millis(150));
    }

    #[test]
    fn a_shake_sampled_at_the_polling_rate_triggers_the_detector() {
        // The loop above in miniature: a 9 Hz, 300 pt wide shake sampled
        // every 16 ms must trigger within the configured two seconds (+slack).
        let mut detector = postgrad_core::ShakeDetector::new(postgrad_core::ShakeConfig::default());
        let mut triggered_at = None;
        let mut saw_progress = false;
        for step in 0..400u64 {
            let t = step * 16;
            let phase = t as f64 / 1000.0 * 9.0 * std::f64::consts::TAU / 2.0;
            let x = 800.0 + 150.0 * phase.sin();
            match detector.feed(x, 500.0, t) {
                ShakeEvent::Progress(_) => saw_progress = true,
                ShakeEvent::Triggered => {
                    triggered_at = Some(t);
                    break;
                }
                ShakeEvent::None => {}
            }
        }
        assert!(saw_progress);
        let t = triggered_at.expect("the shake should trigger");
        assert!((1500..=3500).contains(&t), "triggered at {t} ms");
    }
}
