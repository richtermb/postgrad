//! The Tauri commands: the contract the frontend calls (`src/lib/tauri.ts`).
//! All of them are `async` so none runs on the UI thread, and anything that
//! reads the vault or waits on the OS goes to the blocking pool.

use postgrad_core::{
    AgentRun, Capture, Card, Graph, Note, Permissions, Postgrad, ReviewStats, SearchHit, Settings,
    Status, TutorKind, TutorMessage, TutorSession, TutorTranscript,
};
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use crate::capture::{self, Trigger};
use crate::platform::{self, PermissionKind};
use crate::state::AppState;

type CommandResult<T> = Result<T, String>;

/// Runs blocking work off the async runtime's worker threads.
async fn blocking<T, E, F>(work: F) -> CommandResult<T>
where
    T: Send + 'static,
    E: ToString + Send + 'static,
    F: FnOnce() -> Result<T, E> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|err| err.to_string())?
        .map_err(|err| err.to_string())
}

/// The core's status with the parts only the platform layer knows.
pub fn merge_status(mut status: Status, permissions: Permissions, listening: bool) -> Status {
    status.permissions = permissions;
    status.listening = listening;
    status
}

pub fn current_permissions() -> Permissions {
    Permissions {
        screen_recording: platform::screen_recording_granted(),
        accessibility: platform::accessibility_granted(),
    }
}

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> CommandResult<Settings> {
    Ok(state.core.get_settings())
}

#[tauri::command]
pub async fn set_settings(
    state: State<'_, AppState>,
    settings: Settings,
) -> CommandResult<Settings> {
    let core = state.core.clone();
    blocking(move || core.set_settings(settings)).await
}

#[tauri::command]
pub async fn get_status(state: State<'_, AppState>) -> CommandResult<Status> {
    let core = state.core.clone();
    let listening = state.is_listening();
    // Detecting the agent CLIs searches PATH: keep it off the async workers.
    blocking(move || {
        Ok::<_, String>(merge_status(
            core.get_status(),
            current_permissions(),
            listening,
        ))
    })
    .await
}

/// Does everything the app can do towards a permission, off the UI thread:
/// asks macOS for it, and opens the pane of System Settings that holds its
/// switch.
///
/// For Screen Recording the request (`CGRequestScreenCaptureAccess`) is also
/// what puts postgrad in the list of that pane, so it is made every time;
/// macOS shows its own prompt for it only once. The grant takes effect when
/// the app is restarted (`restart_app`).
#[tauri::command]
pub async fn request_permission(app: AppHandle, kind: PermissionKind) -> CommandResult<()> {
    blocking(move || {
        let granted = match kind {
            PermissionKind::Accessibility => platform::request_accessibility(),
            PermissionKind::ScreenRecording => platform::request_screen_recording(),
        };
        if needs_settings_pane(granted) {
            app.opener()
                .open_url(kind.settings_url(), None::<&str>)
                .map_err(|err| err.to_string())?;
        }
        Ok::<_, String>(())
    })
    .await
}

/// Whether to open System Settings after asking for a permission: whenever
/// the grant is still missing (the switch lives there), on macOS only.
fn needs_settings_pane(granted: bool) -> bool {
    !granted && cfg!(target_os = "macos")
}

/// Relaunches postgrad. A Screen Recording grant only reaches a process
/// started after it was given.
#[tauri::command]
pub async fn restart_app(app: AppHandle) -> CommandResult<()> {
    // Goes through the normal exit (plugins clean up, the single-instance
    // lock is released) and starts the app again.
    app.request_restart();
    Ok(())
}

#[tauri::command]
pub async fn open_vault_folder(app: AppHandle, state: State<'_, AppState>) -> CommandResult<()> {
    let root = state.core.vault().root().to_string_lossy().into_owned();
    blocking(move || app.opener().open_path(root, None::<&str>)).await
}

#[tauri::command]
pub async fn open_note_external(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> CommandResult<()> {
    let core = state.core.clone();
    blocking(move || {
        let note = core.get_note(&id).map_err(|err| err.to_string())?;
        app.opener()
            .open_path(note.path, None::<&str>)
            .map_err(|err| err.to_string())
    })
    .await
}

#[tauri::command]
pub async fn capture_now(app: AppHandle) -> CommandResult<Capture> {
    blocking(move || capture::capture(&app, Trigger::Manual)).await
}

#[tauri::command]
pub async fn list_captures(state: State<'_, AppState>) -> CommandResult<Vec<Capture>> {
    with_core(&state, |core| core.list_captures()).await
}

#[tauri::command]
pub async fn delete_capture(state: State<'_, AppState>, id: String) -> CommandResult<()> {
    with_core(&state, move |core| core.delete_capture(&id)).await
}

#[tauri::command]
pub async fn retry_capture(state: State<'_, AppState>, id: String) -> CommandResult<Capture> {
    with_core(&state, move |core| core.retry_capture(&id)).await
}

#[tauri::command]
pub async fn process_inbox(state: State<'_, AppState>) -> CommandResult<AgentRun> {
    with_core(&state, |core| core.process_inbox()).await
}

#[tauri::command]
pub async fn reorganize(state: State<'_, AppState>) -> CommandResult<AgentRun> {
    with_core(&state, |core| core.reorganize()).await
}

#[tauri::command]
pub async fn cancel_agent_run(state: State<'_, AppState>) -> CommandResult<()> {
    state.core.cancel_agent_run();
    Ok(())
}

#[tauri::command]
pub async fn list_agent_runs(state: State<'_, AppState>) -> CommandResult<Vec<AgentRun>> {
    with_core(&state, |core| Ok(core.list_agent_runs())).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn get_agent_log(state: State<'_, AppState>, run_id: String) -> CommandResult<String> {
    with_core(&state, move |core| core.get_agent_log(&run_id)).await
}

#[tauri::command]
pub async fn get_graph(state: State<'_, AppState>) -> CommandResult<Graph> {
    with_core(&state, |core| core.get_graph()).await
}

#[tauri::command]
pub async fn get_note(state: State<'_, AppState>, id: String) -> CommandResult<Note> {
    with_core(&state, move |core| core.get_note(&id)).await
}

#[tauri::command]
pub async fn search_notes(
    state: State<'_, AppState>,
    query: String,
) -> CommandResult<Vec<SearchHit>> {
    with_core(&state, move |core| core.search_notes(&query)).await
}

#[tauri::command]
pub async fn list_due_cards(state: State<'_, AppState>, limit: usize) -> CommandResult<Vec<Card>> {
    with_core(&state, move |core| core.list_due_cards(limit)).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn grade_card(
    state: State<'_, AppState>,
    card_id: String,
    rating: u8,
) -> CommandResult<Card> {
    with_core(&state, move |core| core.grade_card(&card_id, rating)).await
}

#[tauri::command]
pub async fn get_review_stats(state: State<'_, AppState>) -> CommandResult<ReviewStats> {
    with_core(&state, |core| core.get_review_stats()).await
}

#[tauri::command]
pub async fn tutor_list_sessions(state: State<'_, AppState>) -> CommandResult<Vec<TutorSession>> {
    with_core(&state, |core| Ok(core.tutor_list_sessions())).await
}

/// Starts a chat session with the agent: `{ kind, topic, noteIds,
/// targetLevel }`, all optional.
///
/// `kind: "tutor"` (the default): a tutoring session on a topic, on notes, or
/// both; the tutor's first message arrives as `tutor:*` events.
///
/// `kind: "curator"`: a graph chat, in which the agent changes the vault as
/// the user asks. Topic and notes may be left out; the session is returned
/// `idle` and nothing runs until the first `tutor_send`.
#[tauri::command(rename_all = "camelCase")]
pub async fn tutor_start(
    state: State<'_, AppState>,
    kind: Option<TutorKind>,
    topic: Option<String>,
    note_ids: Option<Vec<String>>,
    target_level: Option<u8>,
) -> CommandResult<TutorSession> {
    with_core(&state, move |core| {
        core.tutor_start(
            kind.unwrap_or_default(),
            topic,
            note_ids.unwrap_or_default(),
            target_level,
        )
    })
    .await
}

/// `{ session, messages }`
#[tauri::command]
pub async fn tutor_get_session(
    state: State<'_, AppState>,
    id: String,
) -> CommandResult<TutorTranscript> {
    with_core(&state, move |core| core.tutor_get_session(&id)).await
}

/// Sends the user's message: `{ id, text, contextNoteIds }`. Returns the
/// message as stored; the reply arrives as `tutor:*` events.
///
/// `contextNoteIds` (optional) are the notes the user has open or selected
/// in the graph: the agent is told about them, the stored message is not
/// changed. A graph chat turn is refused while an agent run or another graph
/// chat turn is changing the vault.
#[tauri::command(rename_all = "camelCase")]
pub async fn tutor_send(
    state: State<'_, AppState>,
    id: String,
    text: String,
    context_note_ids: Option<Vec<String>>,
) -> CommandResult<TutorMessage> {
    with_core(&state, move |core| {
        core.tutor_send(&id, &text, &context_note_ids.unwrap_or_default())
    })
    .await
}

#[tauri::command]
pub async fn tutor_cancel(state: State<'_, AppState>, id: String) -> CommandResult<()> {
    state.core.tutor_cancel(&id);
    Ok(())
}

#[tauri::command]
pub async fn tutor_delete_session(state: State<'_, AppState>, id: String) -> CommandResult<()> {
    with_core(&state, move |core| core.tutor_delete_session(&id)).await
}

/// Runs one core call on the blocking pool.
async fn with_core<T, F>(state: &State<'_, AppState>, work: F) -> CommandResult<T>
where
    T: Send + 'static,
    F: FnOnce(&Postgrad) -> postgrad_core::Result<T> + Send + 'static,
{
    let core = state.core.clone();
    blocking(move || work(&core)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_merge_fills_only_the_platform_fields() {
        let dir = tempfile::tempdir().unwrap();
        let core = crate::testutil::open_core(dir.path());
        let base = core.get_status();
        assert!(!base.listening);
        assert_eq!(base.permissions, Permissions::default());

        let merged = merge_status(
            base.clone(),
            Permissions {
                screen_recording: true,
                accessibility: false,
            },
            true,
        );
        assert!(merged.listening);
        assert!(merged.permissions.screen_recording);
        assert!(!merged.permissions.accessibility);
        assert_eq!(merged.agents, base.agents);
        assert_eq!(merged.active_agent, base.active_agent);
        assert_eq!(merged.vault_path, base.vault_path);

        let json = serde_json::to_value(&merged).unwrap();
        assert_eq!(json["permissions"]["screenRecording"], true);
        assert_eq!(json["permissions"]["accessibility"], false);
        assert_eq!(json["listening"], true);
    }

    #[test]
    fn settings_pane_opens_only_for_a_missing_grant_on_macos() {
        assert!(!needs_settings_pane(true));
        assert_eq!(needs_settings_pane(false), cfg!(target_os = "macos"));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn no_permissions_off_macos() {
        assert_eq!(current_permissions(), Permissions::default());
    }
}
