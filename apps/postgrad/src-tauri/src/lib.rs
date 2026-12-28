//! The Tauri shell of postgrad: window, tray, mouse-shake listener, capture
//! and the command bridge over `postgrad-core`.
//!
//! Nothing here records in the background. The screen is read only when the
//! user shakes the mouse or asks for a capture.

mod capture;
mod commands;
mod events;
mod platform;
mod screenshot;
mod shake;
mod state;
mod tray;

use std::path::PathBuf;
use std::sync::Mutex;

use postgrad_core::{Event, Postgrad};
use tauri::{AppHandle, Manager, RunEvent, WindowEvent};

use state::AppState;

/// Label of the only window (see `tauri.conf.json`).
pub(crate) const MAIN_WINDOW: &str = "main";

/// Brings the main window back and focuses it.
pub(crate) fn show_main_window(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    let _ = app.show();
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Lets the webview load screenshots from the vault's inbox through the asset
/// protocol. Called at start and whenever the vault moves; a directory is
/// only ever added, once.
fn allow_vault_assets(app: &AppHandle, core: &Postgrad) {
    static ALLOWED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    let inbox = core.vault().inbox_dir();
    let mut allowed = ALLOWED.lock().unwrap_or_else(|p| p.into_inner());
    if allowed.contains(&inbox) {
        return;
    }
    match app.asset_protocol_scope().allow_directory(&inbox, false) {
        Ok(()) => allowed.push(inbox),
        Err(err) => eprintln!(
            "postgrad: could not allow {} as assets: {err}",
            inbox.display()
        ),
    }
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle().clone();
    let config_dir = app.path().app_config_dir()?;
    std::fs::create_dir_all(&config_dir)?;
    let core = Postgrad::open(&config_dir)?;
    app.manage(AppState::new(core.clone()));

    allow_vault_assets(&handle, &core);
    tray::build(&handle)?;

    // Core → webview, plus the two things the shell itself keeps in step.
    let bridge_app = handle.clone();
    let bridge_core = core.clone();
    core.on_event(move |event| {
        if let Event::SettingsChanged(settings) = event {
            tray::sync_toggle(&bridge_app, settings.shake_enabled);
            allow_vault_assets(&bridge_app, &bridge_core);
        }
        events::forward(&bridge_app, event);
    });

    shake::spawn(handle)?;
    Ok(())
}

pub fn run() {
    let app = tauri::Builder::default()
        // Must be the first plugin: a second launch only focuses the first.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .setup(setup)
        .on_window_event(|window, event| {
            // Closing the window only hides it: the app keeps listening for
            // shakes and stays reachable from the menu bar.
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == MAIN_WINDOW {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
            // Coming back to postgrad (typically from Obsidian): tidy the
            // vault off the UI thread, so notes edited or created meanwhile
            // are consistent before they are shown. Skipped while an agent
            // is writing the vault.
            if let WindowEvent::Focused(true) = event {
                if let Some(state) = window.try_state::<AppState>() {
                    let core = state.core.clone();
                    std::thread::spawn(move || {
                        let _ = core.tidy_vault();
                    });
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::set_settings,
            commands::get_status,
            commands::request_permission,
            commands::restart_app,
            commands::open_vault_folder,
            commands::open_note_external,
            commands::capture_now,
            commands::list_captures,
            commands::delete_capture,
            commands::retry_capture,
            commands::process_inbox,
            commands::reorganize,
            commands::cancel_agent_run,
            commands::list_agent_runs,
            commands::get_agent_log,
            commands::get_graph,
            commands::get_note,
            commands::search_notes,
            commands::list_due_cards,
            commands::grade_card,
            commands::get_review_stats,
            commands::tutor_list_sessions,
            commands::tutor_start,
            commands::tutor_get_session,
            commands::tutor_send,
            commands::tutor_cancel,
            commands::tutor_delete_session,
        ])
        .build(tauri::generate_context!())
        .expect("error while building postgrad");

    app.run(|app, event| {
        // Clicking the Dock icon while the window is hidden brings it back.
        #[cfg(target_os = "macos")]
        if let RunEvent::Reopen {
            has_visible_windows: false,
            ..
        } = event
        {
            show_main_window(app);
        }
        #[cfg(not(target_os = "macos"))]
        let _: (&AppHandle, RunEvent) = (app, event);
    });
}

#[cfg(test)]
pub(crate) mod testutil {
    use std::path::Path;

    use postgrad_core::{AppConfig, Postgrad};

    /// A core whose config and vault both live under `dir`, so tests never
    /// touch the real home directory.
    pub fn open_core(dir: &Path) -> Postgrad {
        let config_dir = dir.join("config");
        std::fs::create_dir_all(&config_dir).unwrap();
        AppConfig {
            vault_path: dir.join("vault").to_string_lossy().into_owned(),
        }
        .save(&config_dir)
        .unwrap();
        Postgrad::open(&config_dir).unwrap()
    }
}
