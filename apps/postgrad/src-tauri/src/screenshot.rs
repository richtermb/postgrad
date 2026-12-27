//! Geometry for the screenshot: which rectangle of the screen to grab, in the
//! global point coordinates `screencapture -R` expects (origin at the top-left
//! of the main display, y down), and the arguments to grab it with.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// A window smaller than this on either side (after clipping to its display)
/// is not worth a screenshot; the whole display is captured instead.
pub const MIN_WINDOW_SIDE: f64 = 80.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    fn is_valid(&self) -> bool {
        [self.x, self.y, self.width, self.height]
            .iter()
            .all(|v| v.is_finite())
            && self.width > 0.0
            && self.height > 0.0
    }

    pub fn area(&self) -> f64 {
        self.width * self.height
    }

    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }

    /// The overlap of two rectangles, if they overlap at all.
    pub fn intersection(&self, other: &Rect) -> Option<Rect> {
        let left = self.x.max(other.x);
        let top = self.y.max(other.y);
        let right = (self.x + self.width).min(other.x + other.width);
        let bottom = (self.y + self.height).min(other.y + other.height);
        (right > left && bottom > top).then(|| Rect::new(left, top, right - left, bottom - top))
    }

    /// Snaps to whole points without growing past the original edges.
    pub fn snapped(&self) -> Rect {
        let left = self.x.ceil();
        let top = self.y.ceil();
        let right = (self.x + self.width).floor();
        let bottom = (self.y + self.height).floor();
        Rect::new(left, top, (right - left).max(0.0), (bottom - top).max(0.0))
    }
}

/// A coordinate Tauri reports in physical pixels, in points. Tauri (tao)
/// derives its "physical" desktop coordinates on macOS by multiplying points
/// by a scale factor, so dividing by the same factor gives the points back.
pub fn physical_to_points(value: f64, scale_factor: f64) -> f64 {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    value / scale
}

/// A monitor's frame in points from Tauri's physical position and size.
pub fn monitor_rect_points(position: (i32, i32), size: (u32, u32), scale_factor: f64) -> Rect {
    Rect::new(
        physical_to_points(position.0 as f64, scale_factor),
        physical_to_points(position.1 as f64, scale_factor),
        physical_to_points(size.0 as f64, scale_factor),
        physical_to_points(size.1 as f64, scale_factor),
    )
}

/// Picks what to capture: the focused window clipped to the display that shows
/// most of it; failing that the display under the cursor; failing that the
/// first display. `None` only when no display is known.
pub fn choose_capture_rect(
    window: Option<Rect>,
    monitors: &[Rect],
    cursor: Option<(f64, f64)>,
) -> Option<Rect> {
    let monitors: Vec<Rect> = monitors.iter().copied().filter(Rect::is_valid).collect();

    if let Some(window) = window.filter(Rect::is_valid) {
        let best = monitors
            .iter()
            .filter_map(|monitor| monitor.intersection(&window))
            .max_by(|a, b| a.area().total_cmp(&b.area()))
            .map(|clipped| clipped.snapped());
        match best {
            Some(clipped)
                if clipped.width >= MIN_WINDOW_SIDE && clipped.height >= MIN_WINDOW_SIDE =>
            {
                return Some(clipped);
            }
            // No display known: trust the window frame as it is.
            None if monitors.is_empty() => {
                let snapped = window.snapped();
                if snapped.width >= MIN_WINDOW_SIDE && snapped.height >= MIN_WINDOW_SIDE {
                    return Some(snapped);
                }
            }
            _ => {}
        }
    }

    cursor
        .and_then(|(x, y)| monitors.iter().find(|monitor| monitor.contains(x, y)))
        .or_else(|| monitors.first())
        .map(Rect::snapped)
}

/// Arguments for `/usr/sbin/screencapture`: silent (`-x`), JPEG, optionally
/// limited to a rectangle. The rectangle is glued to `-R` so a negative x
/// (a display left of the main one) is never read as another option.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn screencapture_args(rect: Option<Rect>, dest: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["-x".into(), "-t".into(), "jpg".into()];
    if let Some(rect) = rect {
        args.push(
            format!(
                "-R{},{},{},{}",
                rect.x.round() as i64,
                rect.y.round() as i64,
                rect.width.round() as i64,
                rect.height.round() as i64
            )
            .into(),
        );
    }
    args.push(dest.as_os_str().to_owned());
    args
}

/// A fresh path in the system temp directory for one screenshot. The core
/// moves the file into the vault when the capture is stored.
pub fn temp_screenshot_path() -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "postgrad-{}-{}-{}.jpg",
        std::process::id(),
        nanos,
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: Rect = Rect {
        x: 0.0,
        y: 0.0,
        width: 1512.0,
        height: 982.0,
    };
    const LEFT: Rect = Rect {
        x: -1920.0,
        y: 0.0,
        width: 1920.0,
        height: 1080.0,
    };

    #[test]
    fn converts_physical_monitor_frames_to_points() {
        // A 2x retina display placed right of a 1x main display.
        let rect = monitor_rect_points((3840, -200), (3024, 1964), 2.0);
        assert_eq!(rect, Rect::new(1920.0, -100.0, 1512.0, 982.0));
        assert_eq!(
            monitor_rect_points((-1920, 0), (1920, 1080), 1.0),
            Rect::new(-1920.0, 0.0, 1920.0, 1080.0)
        );
    }

    #[test]
    fn a_bad_scale_factor_is_treated_as_one() {
        assert_eq!(physical_to_points(300.0, 0.0), 300.0);
        assert_eq!(physical_to_points(300.0, f64::NAN), 300.0);
        assert_eq!(physical_to_points(300.0, 2.0), 150.0);
    }

    #[test]
    fn a_window_inside_its_display_is_captured_as_is() {
        let window = Rect::new(100.0, 80.0, 900.0, 700.0);
        assert_eq!(
            choose_capture_rect(Some(window), &[MAIN, LEFT], Some((5.0, 5.0))),
            Some(window)
        );
    }

    #[test]
    fn a_window_hanging_off_the_display_is_clipped() {
        let window = Rect::new(1000.0, -40.0, 900.0, 700.0);
        assert_eq!(
            choose_capture_rect(Some(window), &[MAIN], None),
            Some(Rect::new(1000.0, 0.0, 512.0, 660.0))
        );
    }

    #[test]
    fn a_window_spanning_two_displays_uses_the_one_showing_most_of_it() {
        let window = Rect::new(-1500.0, 100.0, 1700.0, 600.0);
        assert_eq!(
            choose_capture_rect(Some(window), &[MAIN, LEFT], None),
            Some(Rect::new(-1500.0, 100.0, 1500.0, 600.0))
        );
    }

    #[test]
    fn fractional_frames_snap_inwards() {
        let window = Rect::new(10.4, 20.6, 500.4, 400.2);
        assert_eq!(
            choose_capture_rect(Some(window), &[MAIN], None),
            Some(Rect::new(11.0, 21.0, 499.0, 399.0))
        );
    }

    #[test]
    fn tiny_offscreen_or_broken_windows_fall_back_to_the_cursor_display() {
        let cursor = Some((-500.0, 300.0));
        let tiny = Rect::new(10.0, 10.0, 40.0, 300.0);
        let offscreen = Rect::new(9000.0, 9000.0, 800.0, 600.0);
        let broken = Rect::new(f64::NAN, 0.0, 800.0, 600.0);
        let empty = Rect::new(0.0, 0.0, 0.0, 0.0);
        for window in [tiny, offscreen, broken, empty] {
            assert_eq!(
                choose_capture_rect(Some(window), &[MAIN, LEFT], cursor),
                Some(LEFT),
                "{window:?}"
            );
        }
        assert_eq!(choose_capture_rect(None, &[MAIN, LEFT], cursor), Some(LEFT));
    }

    #[test]
    fn without_a_cursor_display_the_first_display_is_used() {
        assert_eq!(choose_capture_rect(None, &[MAIN, LEFT], None), Some(MAIN));
        assert_eq!(
            choose_capture_rect(None, &[MAIN, LEFT], Some((99999.0, 0.0))),
            Some(MAIN)
        );
    }

    #[test]
    fn without_displays_the_window_frame_is_trusted_or_nothing_is_chosen() {
        let window = Rect::new(5.0, 5.0, 640.0, 480.0);
        assert_eq!(choose_capture_rect(Some(window), &[], None), Some(window));
        assert_eq!(choose_capture_rect(None, &[], Some((1.0, 1.0))), None);
    }

    #[test]
    fn display_edges_are_half_open() {
        assert!(MAIN.contains(0.0, 0.0));
        assert!(!MAIN.contains(1512.0, 10.0));
        assert!(LEFT.contains(-1.0, 10.0));
    }

    #[test]
    fn builds_screencapture_arguments() {
        let dest = Path::new("/tmp/shot.jpg");
        let args = screencapture_args(Some(Rect::new(-1920.0, 23.4, 800.6, 600.0)), dest);
        assert_eq!(
            args,
            ["-x", "-t", "jpg", "-R-1920,23,801,600", "/tmp/shot.jpg"]
                .map(OsString::from)
                .to_vec()
        );
        assert_eq!(
            screencapture_args(None, dest),
            ["-x", "-t", "jpg", "/tmp/shot.jpg"]
                .map(OsString::from)
                .to_vec()
        );
    }

    #[test]
    fn temp_paths_are_unique_jpegs() {
        let a = temp_screenshot_path();
        let b = temp_screenshot_path();
        assert_ne!(a, b);
        assert_eq!(a.extension().unwrap(), "jpg");
    }
}
