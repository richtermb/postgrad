//! The menu-bar icon and its menu. postgrad keeps running (and listening for
//! shakes) with its window closed; this is how it is reached and quit.

use std::thread;

use tauri::image::Image;
use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, Wry};

use crate::capture::{capture_in_background, notify, Trigger};
use crate::state::AppState;

const OPEN: &str = "open";
const CAPTURE: &str = "capture";
const PROCESS: &str = "process";
const TOGGLE_SHAKE: &str = "toggle-shake";
const QUIT: &str = "quit";

/// Black-on-transparent glyph; macOS tints it for the light or dark menu bar.
const TRAY_ICON: &[u8] = include_bytes!("../icons/tray-template.png");

/// Handle to the Pause/Resume item so its label can follow the setting.
pub struct TrayState {
    toggle: MenuItem<Wry>,
}

pub fn toggle_label(shake_enabled: bool) -> &'static str {
    if shake_enabled {
        "Pause shake capture"
    } else {
        "Resume shake capture"
    }
}

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let enabled = app.state::<AppState>().core.get_settings().shake_enabled;
    let open = MenuItem::with_id(app, OPEN, "Open postgrad", true, None::<&str>)?;
    let capture = MenuItem::with_id(app, CAPTURE, "Capture now", true, None::<&str>)?;
    let process = MenuItem::with_id(app, PROCESS, "Process inbox", true, None::<&str>)?;
    let toggle = MenuItem::with_id(app, TOGGLE_SHAKE, toggle_label(enabled), true, None::<&str>)?;
    let quit = MenuItem::with_id(app, QUIT, "Quit postgrad", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &open,
            &PredefinedMenuItem::separator(app)?,
            &capture,
            &process,
            &toggle,
            &PredefinedMenuItem::separator(app)?,
            &quit,
        ],
    )?;

    TrayIconBuilder::with_id("postgrad")
        .icon_templated(Image::from_bytes(TRAY_ICON)?)
        .tooltip("postgrad")
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(on_menu_event)
        .build(app)?;

    app.manage(TrayState { toggle });
    Ok(())
}

/// Makes the Pause/Resume item say what a click would do now.
pub fn sync_toggle(app: &AppHandle, shake_enabled: bool) {
    if let Some(tray) = app.try_state::<TrayState>() {
        let _ = tray.toggle.set_text(toggle_label(shake_enabled));
    }
}

fn on_menu_event(app: &AppHandle, event: MenuEvent) {
    match event.id().as_ref() {
        OPEN => crate::show_main_window(app),
        CAPTURE => capture_in_background(app, Trigger::Manual),
        PROCESS => in_background(app, |app| {
            let core = &app.state::<AppState>().core;
            if let Err(err) = core.process_inbox() {
                notify(app, &format!("Could not process the inbox: {err}"));
            }
        }),
        TOGGLE_SHAKE => in_background(app, |app| {
            let core = &app.state::<AppState>().core;
            let mut settings = core.get_settings();
            settings.shake_enabled = !settings.shake_enabled;
            // The label follows through the `SettingsChanged` event.
            if let Err(err) = core.set_settings(settings) {
                notify(app, &format!("Could not change the setting: {err}"));
            }
        }),
        QUIT => app.exit(0),
        _ => {}
    }
}

/// Menu handlers run on the UI thread; anything touching the disk moves off it.
fn in_background(app: &AppHandle, work: impl FnOnce(&AppHandle) + Send + 'static) {
    let app = app.clone();
    thread::spawn(move || work(&app));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_label_says_what_a_click_does() {
        assert_eq!(toggle_label(true), "Pause shake capture");
        assert_eq!(toggle_label(false), "Resume shake capture");
    }

    #[test]
    fn tray_icon_is_a_png() {
        assert!(TRAY_ICON.starts_with(b"\x89PNG"));
    }
}
