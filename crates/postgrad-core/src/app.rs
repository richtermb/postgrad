//! The facade: one object, one method per UI command.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use chrono::{Local, SecondsFormat, Utc};

use crate::agent::runner::DEFAULT_TIMEOUT;
use crate::agent::{
    build_command, build_tutor_command, choose_agent, conclude, detect_agents, prompts, run_agent,
    run_process, runs, AgentInvocation, AgentKind, AgentRun, CancelToken, ChatAccess,
    DetectedAgents, Permissions, RunKind, RunOptions, RunStatus, Status, TutorInvocation,
};
use crate::capture::{self, Capture, CaptureStatus, NewCapture};
use crate::error::{Error, Result};
use crate::events::{Event, EventBus};
use crate::migrate::{self, MigrationReport};
use crate::notes::{sweep_trash, BrokenLink, Graph, Note, SearchHit, VaultIndex};
use crate::settings::{AppConfig, Settings};
use crate::shake::ShakeDetector;
use crate::srs::{Card, Clock, ReviewStats, SrsStore, SyncReport};
use crate::tutor::store::StoredSession;
use crate::tutor::stream::TutorStream;
use crate::tutor::{
    self, skillmap, TutorKind, TutorMessage, TutorRole, TutorSession, TutorStatus, TutorTranscript,
    CURATOR_TITLE, DEFAULT_TARGET_LEVEL, MAX_LEVEL,
};
use crate::vault::{home_dir, Vault};

/// Most captures handed to the agent in one run.
pub const INGEST_BATCH_SIZE: usize = 5;

/// How long the tutor may take over one reply before it is stopped.
pub const TUTOR_TURN_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const MAX_TUTOR_TITLE_CHARS: usize = 80;
/// Longest message the user can send to the tutor.
const MAX_TUTOR_MESSAGE_CHARS: usize = 20_000;
/// Most open notes named to the agent with one message.
const MAX_CONTEXT_NOTES: usize = 20;

/// Whatever is writing the vault right now: an ingest or reorganize run, or
/// one turn of a graph chat. There is only ever one.
struct ActiveRun {
    id: String,
    cancel: CancelToken,
    /// A graph chat turn rather than an agent run.
    curator: bool,
}

/// A graph chat turn's hold on the single vault-writing slot. Released when
/// the turn is over, however it ends.
struct VaultClaim {
    inner: Arc<Inner>,
    id: String,
}

impl VaultClaim {
    fn release(&self) {
        let mut active = lock(&self.inner.active);
        if active.as_ref().is_some_and(|run| run.id == self.id) {
            *active = None;
        }
    }
}

impl Drop for VaultClaim {
    fn drop(&mut self) {
        self.release();
    }
}

struct Inner {
    config_dir: PathBuf,
    settings: Mutex<Settings>,
    srs: Mutex<SrsStore>,
    events: EventBus,
    active: Mutex<Option<ActiveRun>>,
    /// Replaces real detection of the agent CLIs (tests, or a user-supplied
    /// path in the future).
    agents_override: Mutex<Option<DetectedAgents>>,
    agent_timeout: Mutex<Duration>,
    /// The chat turns in progress (tutor and graph chat), by session id.
    /// Held while a session file is read-modified-written, so those never
    /// interleave. Lock order: `active`, then `tutor`, then `settings`.
    tutor: Mutex<HashMap<String, CancelToken>>,
    tutor_timeout: Mutex<Duration>,
}

/// One tutor reply to produce; made by `tutor_start` and `tutor_send`.
struct TutorTurn {
    vault: Vault,
    session_id: String,
    /// Id the tutor's message will have; deltas carry it too.
    message_id: String,
    cancel: CancelToken,
    /// The notes the user has open, as `(id, title)`: named to the agent
    /// with the user's message.
    context: Vec<(String, String)>,
    /// Held by a graph chat turn, which writes the vault.
    claim: Option<VaultClaim>,
}

impl TutorTurn {
    fn release_vault(&self) {
        if let Some(claim) = &self.claim {
            claim.release();
        }
    }
}

/// Ends a tutor turn that did not end itself (a panic in the turn thread),
/// so the session is never left `thinking` with nothing running.
struct TutorTurnGuard<'a> {
    app: &'a Postgrad,
    turn: &'a TutorTurn,
    finished: bool,
}

impl Drop for TutorTurnGuard<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.app.settle_tutor_turn(self.turn, |stored| {
                stored.session.status = TutorStatus::Failed;
                stored.session.error = Some("the tutor's turn ended unexpectedly".to_string());
                None
            });
        }
    }
}

/// Everything a prepared agent run needs; produced by `start_job`.
struct Job {
    run: AgentRun,
    vault: Vault,
    agent: AgentKind,
    binary: PathBuf,
    captures: Vec<Capture>,
    web_access: bool,
    cancel: CancelToken,
}

/// Clears the active-run slot even if the job panics.
struct ActiveGuard<'a>(&'a Inner);

impl Drop for ActiveGuard<'_> {
    fn drop(&mut self) {
        *lock(&self.0.active) = None;
    }
}

/// A poisoned lock only means another thread panicked mid-operation; the
/// data (settings, a SQLite handle) is still usable.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn now_string() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// Brings the vault's file names and links in line with the conventions
/// ([`migrate::migrate`]) and carries along what is keyed by note id outside
/// the notes: the cards' review history and the tutor sessions. Returns the
/// report and the sessions that were changed. The caller holds whatever
/// serializes writes to the session files.
fn migrate_vault(
    vault: &Vault,
    srs: &mut SrsStore,
) -> Result<(MigrationReport, Vec<TutorSession>)> {
    let (report, index) = migrate::migrate(vault)?;
    let mut lines = Vec::new();
    for rename in &report.renamed {
        let moved = srs.rename_note(&rename.from, &rename.to)?;
        if moved > 0 {
            lines.push(format!(
                "kept the review history of {moved} card(s) of {}.md",
                rename.to
            ));
        }
    }
    let sessions = tutor::store::canonicalize_refs(vault, &index);
    for session in &sessions {
        lines.push(format!(
            "updated the note references of chat session {}",
            session.id
        ));
    }
    migrate::log(vault, &lines);
    Ok((report, sessions))
}

/// Handle to the app core. Cheap to clone; `Send + Sync`.
#[derive(Clone)]
pub struct Postgrad {
    inner: Arc<Inner>,
}

impl Postgrad {
    /// Opens (creating if needed) the vault configured in `config_dir`.
    pub fn open(config_dir: impl AsRef<Path>) -> Result<Self> {
        let config_dir = config_dir.as_ref().to_path_buf();
        let mut settings = Settings::load(&config_dir);
        let vault = settings.vault();
        vault.init()?;
        if !AppConfig::path(&config_dir).exists() || !vault.settings_path().exists() {
            settings = settings.save(&config_dir)?;
        }
        let mut srs = SrsStore::open(&vault.db_path())?;

        // Clean up after a previous session that ended mid-run.
        runs::recover_interrupted(&vault, Utc::now())?;
        tutor::store::recover_interrupted(&vault);
        // Notes an agent marked for removal just before the app last stopped.
        let _ = sweep_trash(&vault);
        // File names and links as Obsidian needs them. A vault that cannot
        // be tidied is still opened.
        let _ = migrate_vault(&vault, &mut srs);
        for stuck in capture::list(&vault)? {
            if stuck.status == CaptureStatus::Processing {
                capture::set_status(&vault, &stuck.id, CaptureStatus::Pending, None)?;
            }
        }

        Ok(Self {
            inner: Arc::new(Inner {
                config_dir,
                settings: Mutex::new(settings),
                srs: Mutex::new(srs),
                events: EventBus::default(),
                active: Mutex::new(None),
                agents_override: Mutex::new(None),
                agent_timeout: Mutex::new(DEFAULT_TIMEOUT),
                tutor: Mutex::new(HashMap::new()),
                tutor_timeout: Mutex::new(TUTOR_TURN_TIMEOUT),
            }),
        })
    }

    // ----- events -------------------------------------------------------

    /// Registers a callback for every [`Event`]. Callbacks run on whichever
    /// thread caused the event (including the agent thread) and should
    /// return quickly.
    pub fn on_event(&self, listener: impl Fn(&Event) + Send + Sync + 'static) {
        self.inner.events.on_event(listener);
    }

    /// A channel receiving every [`Event`] from now on.
    pub fn subscribe(&self) -> Receiver<Event> {
        self.inner.events.subscribe()
    }

    fn emit(&self, event: Event) {
        self.inner.events.emit(event);
    }

    // ----- settings and status -------------------------------------------

    pub fn get_settings(&self) -> Settings {
        lock(&self.inner.settings).clone()
    }

    /// Saves the settings. Changing `vaultPath` switches to (and initializes)
    /// the other vault; this is refused while an agent run or a tutor turn
    /// is in progress.
    pub fn set_settings(&self, settings: Settings) -> Result<Settings> {
        let settings = settings.normalized();
        let vault_changed = {
            let active = lock(&self.inner.active);
            let tutor_turns = lock(&self.inner.tutor);
            let mut current = lock(&self.inner.settings);
            let vault_changed = current.vault_path != settings.vault_path;
            if vault_changed {
                if active.is_some() {
                    return Err(Error::AgentBusy);
                }
                if !tutor_turns.is_empty() {
                    return Err(Error::TutorBusy);
                }
                let vault = settings.vault();
                vault.init()?;
                tutor::store::recover_interrupted(&vault);
                let mut srs = SrsStore::open(&vault.db_path())?;
                let _ = sweep_trash(&vault);
                let _ = migrate_vault(&vault, &mut srs);
                *lock(&self.inner.srs) = srs;
            }
            *current = settings.clone().save(&self.inner.config_dir)?;
            vault_changed
        };
        self.emit(Event::SettingsChanged(settings.clone()));
        if vault_changed {
            self.emit(Event::VaultChanged);
        }
        Ok(settings)
    }

    pub fn vault(&self) -> Vault {
        lock(&self.inner.settings).vault()
    }

    /// A shake detector configured from the current settings.
    pub fn shake_detector(&self) -> ShakeDetector {
        ShakeDetector::new(self.get_settings().shake_config())
    }

    fn agents(&self) -> DetectedAgents {
        lock(&self.inner.agents_override)
            .clone()
            .unwrap_or_else(detect_agents)
    }

    /// Overrides detection of the agent CLIs. `None` restores detection.
    pub fn set_agent_paths(&self, agents: Option<DetectedAgents>) {
        *lock(&self.inner.agents_override) = agents;
    }

    /// How long an agent run may take before it is stopped (default 15 min).
    pub fn set_agent_timeout(&self, timeout: Duration) {
        *lock(&self.inner.agent_timeout) = timeout;
    }

    /// Status with the parts this crate knows. `permissions` and `listening`
    /// are left `false` for the platform layer to fill in.
    pub fn get_status(&self) -> Status {
        let settings = self.get_settings();
        let agents = self.agents();
        let active_agent = choose_agent(settings.agent, &agents).map(|(kind, _)| kind);
        Status {
            permissions: Permissions::default(),
            agents,
            active_agent,
            listening: false,
            vault_path: settings.vault_path,
        }
    }

    // ----- captures -----------------------------------------------------

    /// Stores a capture in the inbox (the platform side of `capture_now`
    /// gathers the screenshot and hints first). With `autoProcess` on, the
    /// agent is started in the background unless it is already running.
    pub fn add_capture(&self, new: NewCapture) -> Result<Capture> {
        let vault = self.vault();
        let (capture, created) = capture::add(&vault, new, Utc::now())?;
        let capture = Self::with_notes(&vault, vec![capture]).remove(0);
        if created {
            self.emit(Event::CaptureCreated(capture.clone()));
            self.auto_process();
        }
        Ok(capture)
    }

    /// Captures, newest first.
    pub fn list_captures(&self) -> Result<Vec<Capture>> {
        let vault = self.vault();
        Ok(Self::with_notes(&vault, capture::list(&vault)?))
    }

    /// The captures with their `notes` as canonical ids of notes that exist
    /// (the agent writes that list by hand).
    fn with_notes(vault: &Vault, mut captures: Vec<Capture>) -> Vec<Capture> {
        if captures.iter().any(|capture| !capture.notes.is_empty()) {
            match VaultIndex::scan(vault) {
                Ok(index) => capture::resolve_notes(&mut captures, &index),
                Err(_) => captures.iter_mut().for_each(|c| c.notes.clear()),
            }
        }
        captures
    }

    pub fn delete_capture(&self, id: &str) -> Result<()> {
        capture::delete(&self.vault(), id)?;
        self.emit(Event::CaptureDeleted { id: id.to_string() });
        Ok(())
    }

    /// Puts a capture back to `pending` so the agent picks it up again.
    pub fn retry_capture(&self, id: &str) -> Result<Capture> {
        let vault = self.vault();
        if capture::get(&vault, id)?.status == CaptureStatus::Processing {
            return Err(Error::AgentBusy);
        }
        let capture = capture::set_status(&vault, id, CaptureStatus::Pending, None)?;
        let capture = Self::with_notes(&vault, vec![capture]).remove(0);
        self.emit(Event::CaptureUpdated(capture.clone()));
        self.auto_process();
        Ok(capture)
    }

    fn auto_process(&self) {
        if self.get_settings().auto_process {
            // Busy, no agent installed, nothing pending: all fine to ignore;
            // the capture simply stays pending.
            let _ = self.process_inbox();
        }
    }

    // ----- agent --------------------------------------------------------

    /// Starts an agent run over the pending captures (oldest first, at most
    /// [`INGEST_BATCH_SIZE`]) in the background and returns it in `running`
    /// state. Progress arrives as events.
    pub fn process_inbox(&self) -> Result<AgentRun> {
        self.spawn_job(RunKind::Ingest)
    }

    /// Like [`Self::process_inbox`], but waits and returns the finished run.
    pub fn process_inbox_blocking(&self) -> Result<AgentRun> {
        let job = self.start_job(RunKind::Ingest)?;
        Ok(self.finish_job(job))
    }

    /// Starts a whole-vault tidy-up run in the background.
    pub fn reorganize(&self) -> Result<AgentRun> {
        self.spawn_job(RunKind::Reorganize)
    }

    /// Like [`Self::reorganize`], but waits and returns the finished run.
    pub fn reorganize_blocking(&self) -> Result<AgentRun> {
        let job = self.start_job(RunKind::Reorganize)?;
        Ok(self.finish_job(job))
    }

    /// Asks the running agent to stop. Returns whether there was one.
    pub fn cancel_agent_run(&self) -> bool {
        match &*lock(&self.inner.active) {
            Some(active) => {
                active.cancel.cancel();
                true
            }
            None => false,
        }
    }

    /// The id of the run in progress, if any.
    pub fn active_run_id(&self) -> Option<String> {
        lock(&self.inner.active).as_ref().map(|run| run.id.clone())
    }

    /// Recorded runs, newest first (at most 50).
    pub fn list_agent_runs(&self) -> Vec<AgentRun> {
        runs::list(&self.vault())
    }

    /// The raw log of a run.
    pub fn get_agent_log(&self, run_id: &str) -> Result<String> {
        runs::read_log(&self.vault(), run_id)
    }

    fn spawn_job(&self, kind: RunKind) -> Result<AgentRun> {
        let job = self.start_job(kind)?;
        let run = job.run.clone();
        let this = self.clone();
        thread::Builder::new()
            .name("postgrad-agent".into())
            .spawn(move || {
                let mut job = job;
                loop {
                    let finished = this.finish_job(job);
                    // With autoProcess on, keep going while captures remain.
                    let carry_on = finished.kind == RunKind::Ingest
                        && finished.status == RunStatus::Succeeded
                        && this.get_settings().auto_process;
                    if !carry_on {
                        break;
                    }
                    match this.start_job(RunKind::Ingest) {
                        Ok(next) => job = next,
                        Err(_) => break,
                    }
                }
            })?;
        Ok(run)
    }

    /// Claims the single agent slot and prepares a run.
    fn start_job(&self, kind: RunKind) -> Result<Job> {
        let mut events = Vec::new();
        let job = {
            let mut active = lock(&self.inner.active);
            match &*active {
                // A graph chat turn is writing the vault.
                Some(run) if run.curator => return Err(Error::CuratorBusy),
                Some(_) => return Err(Error::AgentBusy),
                None => {}
            }
            let settings = self.get_settings();
            let vault = settings.vault();
            let (agent, binary) =
                choose_agent(settings.agent, &self.agents()).ok_or(Error::NoAgent)?;

            let mut captures = Vec::new();
            if kind == RunKind::Ingest {
                let mut pending: Vec<Capture> = capture::list(&vault)?
                    .into_iter()
                    .filter(|c| c.status == CaptureStatus::Pending)
                    .collect();
                pending.reverse();
                pending.truncate(INGEST_BATCH_SIZE);
                if pending.is_empty() {
                    return Err(Error::NothingToProcess);
                }
                for capture in pending {
                    let capture =
                        capture::set_status(&vault, &capture.id, CaptureStatus::Processing, None)?;
                    captures.push(capture);
                }
                captures = Self::with_notes(&vault, captures);
                events.extend(captures.iter().cloned().map(Event::CaptureUpdated));
            }

            let run = AgentRun {
                id: capture::new_id(Utc::now()),
                kind,
                started_at: now_string(),
                finished_at: None,
                status: RunStatus::Running,
                agent,
                capture_ids: captures.iter().map(|c| c.id.clone()).collect(),
                summary: None,
                error: None,
            };
            runs::save(&vault, &run)?;
            let cancel = CancelToken::new();
            *active = Some(ActiveRun {
                id: run.id.clone(),
                cancel: cancel.clone(),
                curator: false,
            });
            events.push(Event::AgentRunUpdated(run.clone()));
            Job {
                run,
                vault,
                agent,
                binary,
                captures,
                web_access: settings.agent_web_access,
                cancel,
            }
        };
        // Emitted after the lock is released, so listeners may call back in.
        for event in events {
            self.emit(event);
        }
        Ok(job)
    }

    /// Runs the agent, reconciles the captures it was given, syncs the cards
    /// and records the outcome.
    fn finish_job(&self, job: Job) -> AgentRun {
        let guard = ActiveGuard(&self.inner);
        let Job {
            mut run,
            vault,
            agent,
            binary,
            captures,
            web_access,
            cancel,
        } = job;

        let today = Local::now().date_naive();
        let prompt = match run.kind {
            RunKind::Ingest => prompts::ingest_prompt(agent, &captures, &vault, web_access, today),
            RunKind::Reorganize => prompts::reorganize_prompt(web_access, today),
        };
        let images: Vec<PathBuf> = captures
            .iter()
            .filter_map(|c| c.screenshot_path.as_ref().map(PathBuf::from))
            .collect();
        let command = build_command(&AgentInvocation {
            kind: agent,
            binary: &binary,
            vault: vault.root(),
            prompt: &prompt,
            images: &images,
            web_access,
            path_env: std::env::var_os("PATH"),
            home: home_dir(),
        });
        let options = RunOptions {
            timeout: *lock(&self.inner.agent_timeout),
            log_path: Some(runs::log_path(&vault, &run.id)),
            append_log: false,
            cancel,
        };
        let run_id = run.id.clone();
        let outcome = run_agent(agent, &command, &options, &mut |line| {
            for text in line.text.iter().flat_map(|text| text.lines()) {
                self.emit(Event::AgentLog {
                    run_id: run_id.clone(),
                    line: text.to_string(),
                });
            }
        });

        // Notes the agent marked for removal leave the vault before anything
        // reads it again, and whatever the agent named or linked some other
        // way is put right.
        let sweep_error = sweep_trash(&vault)
            .err()
            .or(self.normalize_vault(&vault).err())
            .map(|err| err.to_string());

        // Whatever the agent did not explicitly settle is settled here, so a
        // capture can never be left "processing" or be retried forever. Each
        // capture is announced again either way: the agent has given it a
        // title and the list of notes it wrote.
        let mut handled = Vec::new();
        for given in &captures {
            let Ok(current) = capture::get(&vault, &given.id) else {
                continue; // deleted meanwhile
            };
            let unsettled = matches!(
                current.status,
                CaptureStatus::Processing | CaptureStatus::Pending
            );
            let updated = if !unsettled {
                Ok(current)
            } else {
                match outcome.status {
                    RunStatus::Cancelled => {
                        capture::set_status(&vault, &given.id, CaptureStatus::Pending, None)
                    }
                    RunStatus::Succeeded => capture::set_status(
                        &vault,
                        &given.id,
                        CaptureStatus::Failed,
                        Some("the agent finished without processing this capture"),
                    ),
                    _ => capture::set_status(
                        &vault,
                        &given.id,
                        CaptureStatus::Failed,
                        Some(outcome.error.as_deref().unwrap_or("the agent run failed")),
                    ),
                }
            };
            if let Ok(updated) = updated {
                handled.push(updated);
            }
        }
        for updated in Self::with_notes(&vault, handled) {
            self.emit(Event::CaptureUpdated(updated));
        }

        let sync_error = self
            .sync_cards()
            .err()
            .map(|err| err.to_string())
            .or(sweep_error);

        run.status = outcome.status;
        run.finished_at = Some(now_string());
        run.summary = outcome.summary;
        run.error = outcome.error.or(sync_error);
        if let Err(err) = runs::save(&vault, &run) {
            run.error.get_or_insert(err.to_string());
        }
        drop(guard);
        self.emit(Event::AgentRunUpdated(run.clone()));
        self.emit(Event::VaultChanged);
        run
    }

    // ----- notes --------------------------------------------------------

    /// Runs the file-name and link migration on the vault (see
    /// [`migrate::migrate`]), with the cards and the chat sessions following
    /// the notes that were renamed. Returns whether anything changed; the
    /// caller emits [`Event::VaultChanged`]. Only called while nothing else
    /// writes the vault.
    fn normalize_vault(&self, vault: &Vault) -> Result<bool> {
        let (report, sessions) = {
            let _turns = lock(&self.inner.tutor);
            let mut srs = lock(&self.inner.srs);
            migrate_vault(vault, &mut srs)?
        };
        let changed = report.changed() || !sessions.is_empty();
        for session in sessions {
            self.emit(Event::TutorSessionUpdated(session));
        }
        Ok(changed)
    }

    /// Tidies the vault now, as is done when it is opened and after every
    /// agent run: empty notes Obsidian created for unresolved links go to
    /// the trash, notes are renamed to their titles and links are rewritten
    /// to file names. Refused while an agent is writing the vault. Emits
    /// [`Event::VaultChanged`] when something changed.
    pub fn tidy_vault(&self) -> Result<bool> {
        let vault = self.vault();
        let changed = {
            // Held throughout, so that no run starts meanwhile.
            let active = lock(&self.inner.active);
            match &*active {
                Some(run) if run.curator => return Err(Error::CuratorBusy),
                Some(_) => return Err(Error::AgentBusy),
                None => {}
            }
            self.normalize_vault(&vault)?
        };
        if changed {
            self.emit(Event::VaultChanged);
        }
        Ok(changed)
    }

    /// Scans the vault and brings the card database in line with it.
    fn refresh(&self) -> Result<(VaultIndex, SyncReport)> {
        let index = VaultIndex::scan(&self.vault())?;
        let report = lock(&self.inner.srs).sync(index.notes(), Utc::now())?;
        Ok((index, report))
    }

    /// Reconciles the flashcards found in notes with the review database.
    pub fn sync_cards(&self) -> Result<SyncReport> {
        Ok(self.refresh()?.1)
    }

    pub fn get_graph(&self) -> Result<Graph> {
        let (index, _) = self.refresh()?;
        let counts = lock(&self.inner.srs).card_counts(Utc::now())?;
        let mut graph = index.graph(&counts);
        let mastery = tutor::store::mastery(&self.vault());
        for node in &mut graph.nodes {
            node.mastery = mastery.get(&node.id.to_lowercase()).copied();
        }
        Ok(graph)
    }

    pub fn get_note(&self, id: &str) -> Result<Note> {
        let (index, _) = self.refresh()?;
        // An id from before its note was renamed still finds the note.
        let canonical = index
            .find(id)
            .map(|note| note.id.clone())
            .ok_or_else(|| Error::NotFound(format!("note {id}")))?;
        let cards = lock(&self.inner.srs).cards_for_note(&canonical)?;
        let mut note = index.note(&canonical, cards)?;
        note.mastery = tutor::store::mastery(&self.vault())
            .get(&note.id.to_lowercase())
            .copied();
        Ok(note)
    }

    /// Top 20 notes matching the query, title matches first.
    pub fn search_notes(&self, query: &str) -> Result<Vec<SearchHit>> {
        Ok(VaultIndex::scan(&self.vault())?.search(query))
    }

    /// `[[links]]` that point at no note.
    pub fn broken_links(&self) -> Result<Vec<BrokenLink>> {
        Ok(VaultIndex::scan(&self.vault())?.broken_links().to_vec())
    }

    // ----- tutor --------------------------------------------------------

    /// How long the tutor may take over one reply (default 5 min).
    pub fn set_tutor_timeout(&self, timeout: Duration) {
        *lock(&self.inner.tutor_timeout) = timeout;
    }

    /// Tutor sessions, newest first.
    pub fn tutor_list_sessions(&self) -> Vec<TutorSession> {
        tutor::store::load_all(&self.vault())
            .into_iter()
            .map(|stored| stored.session)
            .collect()
    }

    /// A session with its conversation so far.
    pub fn tutor_get_session(&self, id: &str) -> Result<TutorTranscript> {
        let stored = tutor::store::load(&self.vault(), id)?;
        Ok(TutorTranscript {
            session: stored.session,
            messages: stored.messages,
        })
    }

    /// Starts a chat session with the agent.
    ///
    /// `TutorKind::Tutor`: a tutoring session on a topic, on a set of notes,
    /// or both (at least one is required; only the notes given are covered).
    /// The session is returned at once in `thinking` state while the tutor
    /// prepares its first message in the background; that arrives as events.
    ///
    /// `TutorKind::Curator`: a graph chat, in which the agent changes the
    /// vault as the user asks. Topic and notes are optional. The session is
    /// returned `idle` and nothing runs until the first [`Self::tutor_send`].
    pub fn tutor_start(
        &self,
        kind: TutorKind,
        topic: Option<String>,
        note_ids: Vec<String>,
        target_level: Option<u8>,
    ) -> Result<TutorSession> {
        let topic = topic
            .map(|topic| topic.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|topic| !topic.is_empty());
        if kind == TutorKind::Tutor && topic.is_none() && note_ids.is_empty() {
            return Err(Error::Invalid(
                "a tutoring session needs a topic or at least one note".to_string(),
            ));
        }
        let settings = self.get_settings();
        let vault = settings.vault();

        // Canonical ids, in the order given, without repeats.
        let mut notes: Vec<String> = Vec::new();
        let mut first_title = None;
        if !note_ids.is_empty() {
            let index = VaultIndex::scan(&vault)?;
            for id in &note_ids {
                let note = index
                    .find(id)
                    .ok_or_else(|| Error::NotFound(format!("note {id}")))?;
                if !notes.contains(&note.id) {
                    first_title.get_or_insert_with(|| note.title.clone());
                    notes.push(note.id.clone());
                }
            }
        }
        let (agent, _) = choose_agent(settings.agent, &self.agents()).ok_or(Error::NoAgent)?;
        if kind == TutorKind::Curator {
            let now = now_string();
            let session = TutorSession {
                id: capture::new_id(Utc::now()),
                kind,
                title: CURATOR_TITLE.to_string(),
                topic: topic.unwrap_or_default(),
                note_ids: notes,
                agent,
                created_at: now.clone(),
                updated_at: now,
                status: TutorStatus::Idle,
                target_level: DEFAULT_TARGET_LEVEL,
                skills: Vec::new(),
                overall: 0.0,
                completed: false,
                error: None,
            };
            {
                let _turns = lock(&self.inner.tutor);
                tutor::store::save(
                    &vault,
                    &StoredSession {
                        session: session.clone(),
                        messages: Vec::new(),
                        agent_session_id: None,
                    },
                )?;
            }
            self.emit(Event::TutorSessionUpdated(session.clone()));
            return Ok(session);
        }
        let topic = topic
            .or(first_title)
            .unwrap_or_else(|| "Untitled".to_string());

        let now = now_string();
        let target_level = target_level
            .unwrap_or(DEFAULT_TARGET_LEVEL)
            .clamp(1, MAX_LEVEL);
        let mut title: String = topic.chars().take(MAX_TUTOR_TITLE_CHARS).collect();
        if title.len() < topic.len() {
            title.push('…');
        }
        let stored = StoredSession {
            session: TutorSession {
                id: capture::new_id(Utc::now()),
                kind,
                title,
                topic,
                note_ids: notes,
                agent,
                created_at: now.clone(),
                updated_at: now,
                status: TutorStatus::Thinking,
                target_level,
                skills: Vec::new(),
                overall: 0.0,
                completed: false,
                error: None,
            },
            messages: Vec::new(),
            agent_session_id: None,
        };
        let turn = TutorTurn {
            vault: vault.clone(),
            session_id: stored.session.id.clone(),
            message_id: capture::new_id(Utc::now()),
            cancel: CancelToken::new(),
            context: Vec::new(),
            claim: None,
        };
        {
            let mut turns = lock(&self.inner.tutor);
            tutor::store::save(&vault, &stored)?;
            turns.insert(turn.session_id.clone(), turn.cancel.clone());
        }
        self.emit(Event::TutorSessionUpdated(stored.session.clone()));
        self.spawn_tutor_turn(turn);
        Ok(stored.session)
    }

    /// Sends the user's message and starts the agent's reply in the
    /// background. Refused while the session's previous reply is still being
    /// written.
    ///
    /// `context_note_ids` are the notes the user has open or selected in the
    /// graph. They are named to the agent ahead of the text, so that "this
    /// note" means something, but are not part of the stored message.
    ///
    /// A graph chat turn writes the vault, so it is also refused while an
    /// ingest or reorganize run ([`Error::AgentBusy`]) or another graph chat
    /// turn ([`Error::CuratorBusy`]) is in progress; and while it runs, those
    /// are refused in turn.
    pub fn tutor_send(
        &self,
        id: &str,
        text: &str,
        context_note_ids: &[String],
    ) -> Result<TutorMessage> {
        let text = text.trim();
        if text.is_empty() {
            return Err(Error::Invalid("the message is empty".to_string()));
        }
        if text.chars().count() > MAX_TUTOR_MESSAGE_CHARS {
            return Err(Error::Invalid(format!(
                "the message is longer than {MAX_TUTOR_MESSAGE_CHARS} characters"
            )));
        }
        let vault = self.vault();
        // Canonical ids of the open notes that exist, without repeats.
        let mut context: Vec<(String, String)> = Vec::new();
        if !context_note_ids.is_empty() {
            let index = VaultIndex::scan(&vault)?;
            for note in context_note_ids.iter().filter_map(|id| index.find(id)) {
                if context.len() < MAX_CONTEXT_NOTES && context.iter().all(|(id, _)| *id != note.id)
                {
                    context.push((note.id.clone(), note.title.clone()));
                }
            }
        }
        let (turn, message, session) = {
            let mut active = lock(&self.inner.active);
            let mut turns = lock(&self.inner.tutor);
            if turns.contains_key(id) {
                return Err(Error::TutorBusy);
            }
            let mut stored = tutor::store::load(&vault, id)?;
            let curator = stored.session.kind == TutorKind::Curator;
            if curator {
                match &*active {
                    Some(run) if run.curator => return Err(Error::CuratorBusy),
                    Some(_) => return Err(Error::AgentBusy),
                    None => {}
                }
                // The first message names the chat.
                let first = stored
                    .messages
                    .iter()
                    .all(|message| message.role != TutorRole::User);
                let title = tutor::prompt::chat_title(text);
                if first && !title.is_empty() {
                    stored.session.title = title;
                }
            }
            let now = now_string();
            let message = TutorMessage {
                id: capture::new_id(Utc::now()),
                role: TutorRole::User,
                text: text.to_string(),
                created_at: now.clone(),
            };
            stored.messages.push(message.clone());
            stored.session.status = TutorStatus::Thinking;
            stored.session.error = None;
            stored.session.updated_at = now;
            tutor::store::save(&vault, &stored)?;
            let cancel = CancelToken::new();
            // Nothing below can fail, so the claim is never dropped (which
            // locks `active`) while `active` is held here.
            let claim = curator.then(|| {
                let claim = VaultClaim {
                    inner: self.inner.clone(),
                    id: format!("chat-{}", stored.session.id),
                };
                *active = Some(ActiveRun {
                    id: claim.id.clone(),
                    cancel: cancel.clone(),
                    curator: true,
                });
                claim
            });
            let turn = TutorTurn {
                vault: vault.clone(),
                session_id: stored.session.id.clone(),
                message_id: capture::new_id(Utc::now()),
                cancel,
                context,
                claim,
            };
            turns.insert(turn.session_id.clone(), turn.cancel.clone());
            (turn, message, stored.session)
        };
        self.emit(Event::TutorMessageAdded {
            session_id: session.id.clone(),
            message: message.clone(),
        });
        self.emit(Event::TutorSessionUpdated(session));
        self.spawn_tutor_turn(turn);
        Ok(message)
    }

    /// Stops the tutor's reply in progress; what it had written so far is
    /// dropped and the session goes back to `idle`. Returns whether a reply
    /// was in progress.
    pub fn tutor_cancel(&self, id: &str) -> bool {
        match lock(&self.inner.tutor).get(id) {
            Some(cancel) => {
                cancel.cancel();
                true
            }
            None => false,
        }
    }

    /// Deletes a session and its conversation, stopping its reply in
    /// progress if there is one.
    pub fn tutor_delete_session(&self, id: &str) -> Result<()> {
        {
            let mut turns = lock(&self.inner.tutor);
            tutor::store::delete(&self.vault(), id)?;
            // The turn thread finds its entry gone and leaves no trace.
            if let Some(cancel) = turns.remove(id) {
                cancel.cancel();
            }
        }
        // The notes' mastery may have changed.
        self.emit(Event::VaultChanged);
        Ok(())
    }

    fn spawn_tutor_turn(&self, turn: TutorTurn) {
        let this = self.clone();
        let spawned = thread::Builder::new()
            .name("postgrad-tutor".into())
            .spawn(move || this.run_tutor_turn(&turn));
        if let Err(err) = spawned {
            // The closure (and with it the turn) is gone; all that is left
            // to do is to say so. The session shows as failed on next open.
            eprintln!("postgrad: could not start the tutor thread: {err}");
        }
    }

    /// Applies the end of a turn to the stored session, unless the session
    /// was deleted meanwhile. `change` returns the tutor's message, if the
    /// turn produced one. Emits the resulting events.
    fn settle_tutor_turn(
        &self,
        turn: &TutorTurn,
        change: impl FnOnce(&mut StoredSession) -> Option<TutorMessage>,
    ) {
        let (session, message, mastery_changed) = {
            let mut turns = lock(&self.inner.tutor);
            if turns.remove(&turn.session_id).is_none() {
                return; // deleted while the turn ran
            }
            let Ok(mut stored) = tutor::store::load(&turn.vault, &turn.session_id) else {
                return;
            };
            let skills_before = stored.session.skills.clone();
            let message = change(&mut stored);
            if let Some(message) = &message {
                stored.messages.push(message.clone());
            }
            stored.session.updated_at = now_string();
            if let Err(err) = tutor::store::save(&turn.vault, &stored) {
                stored.session.status = TutorStatus::Failed;
                stored.session.error = Some(format!("could not save the session: {err}"));
            }
            let mastery_changed = stored.session.skills != skills_before;
            (stored.session, message, mastery_changed)
        };
        if let Some(message) = message {
            self.emit(Event::TutorMessageAdded {
                session_id: session.id.clone(),
                message,
            });
        }
        self.emit(Event::TutorSessionUpdated(session));
        if mastery_changed {
            self.emit(Event::VaultChanged);
        }
    }

    /// One reply of the agent in a chat: one agent process, which opens the
    /// conversation or resumes the CLI's own record of it. Read-only for a
    /// tutoring session; a graph chat turn writes the vault, after which the
    /// notes marked for removal are moved to the trash and the cards synced.
    fn run_tutor_turn(&self, turn: &TutorTurn) {
        let mut guard = TutorTurnGuard {
            app: self,
            turn,
            finished: false,
        };
        let fail = |error: String| {
            turn.release_vault();
            self.settle_tutor_turn(turn, |stored| {
                stored.session.status = TutorStatus::Failed;
                stored.session.error = Some(error);
                None
            });
        };
        let stored = match tutor::store::load(&turn.vault, &turn.session_id) {
            Ok(stored) => stored,
            Err(err) => {
                guard.finished = true;
                return fail(err.to_string());
            }
        };
        let agent = stored.session.agent;
        let Some(binary) = self.agents().path(agent).map(PathBuf::from) else {
            guard.finished = true;
            return fail(format!(
                "this session runs on `{0}`, which was not found: install it, or start a new session",
                agent.binary_name()
            ));
        };

        let curator = stored.session.kind == TutorKind::Curator;
        let web_access = self.get_settings().agent_web_access;
        let system_prompt = if curator {
            tutor::prompt::curator_prompt(web_access, Local::now().date_naive())
        } else {
            tutor::prompt::system_prompt(
                &stored.session.topic,
                &stored.session.note_ids,
                stored.session.target_level,
            )
        };
        let last_user = stored
            .messages
            .iter()
            .rposition(|message| message.role == TutorRole::User);
        // What the user said, preceded by the notes they have open.
        let said =
            last_user.map(|i| tutor::prompt::with_context(&stored.messages[i].text, &turn.context));
        let text = match (&stored.agent_session_id, said, last_user) {
            // The agent holds the conversation: it only needs what is new.
            (Some(_), Some(said), _) => said,
            // A graph chat with no conversation with the agent yet: its
            // first message, or the agent lost (or never had) the rest.
            (None, Some(said), Some(i)) if curator => {
                tutor::prompt::curator_turn(&said, &stored.messages[..i])
            }
            (_, None, _) if curator => {
                guard.finished = true;
                return fail("there is no message to answer".to_string());
            }
            // No conversation with the tutor yet (the first turn, or every
            // earlier one failed before the agent answered).
            (_, said, _) => tutor::prompt::opening_turn(said.as_deref(), &stored.session.skills),
        };
        let command = build_tutor_command(&TutorInvocation {
            kind: agent,
            access: if curator {
                ChatAccess::Write { web: web_access }
            } else {
                ChatAccess::ReadOnly
            },
            binary: &binary,
            vault: turn.vault.root(),
            system_prompt: &system_prompt,
            text: &text,
            resume: stored.agent_session_id.as_deref(),
            path_env: std::env::var_os("PATH"),
            home: home_dir(),
        });
        let options = RunOptions {
            timeout: *lock(&self.inner.tutor_timeout),
            log_path: Some(tutor::store::log_path(&turn.vault, &turn.session_id)),
            append_log: true,
            cancel: turn.cancel.clone(),
        };

        let mut stream = TutorStream::new(agent, turn.vault.root());
        let mut shown = String::new();
        let (end, mut log) = run_process(&command, &options, &mut |source, raw| {
            let changed = stream.feed(source, raw);
            if curator {
                for line in stream.activity() {
                    self.emit(Event::TutorActivity {
                        session_id: turn.session_id.clone(),
                        line: line.clone(),
                    });
                }
            }
            if !changed {
                return;
            }
            let visible = skillmap::visible(&stream.text());
            if !visible.is_empty() && visible != shown {
                shown.clone_from(&visible);
                self.emit(Event::TutorDelta {
                    session_id: turn.session_id.clone(),
                    message_id: turn.message_id.clone(),
                    text: visible,
                });
            }
        });
        let extracted = skillmap::extract(&stream.text());
        if let Some(Err(reason)) = &extracted.map {
            log.line(&format!(
                "[postgrad] ignored a skill map that could not be read: {reason}"
            ));
        }
        let outcome = conclude(end, &stream, &options, log);
        // The agent ran but never got as far as resuming: it no longer has
        // the conversation (its history was cleared, say).
        let lost = stored.agent_session_id.is_some()
            && outcome.exit_code.is_some()
            && outcome.status == RunStatus::Failed
            && !stream.started();

        // Whatever a graph chat turn did to the vault, and however it ended:
        // the notes it marked for removal leave the vault and the cards
        // follow the notes, before the vault is free for the next writer.
        let vault_error = if curator {
            let swept = sweep_trash(&turn.vault)
                .err()
                .or(self.normalize_vault(&turn.vault).err());
            let synced = self.sync_cards().err();
            turn.release_vault();
            swept.or(synced).map(|err| err.to_string())
        } else {
            None
        };

        // The tutor names notes by path, and may remember a path from before
        // a note was renamed.
        let index = VaultIndex::scan(&turn.vault).ok();
        guard.finished = true;
        self.settle_tutor_turn(turn, |stored| {
            if let Some(id) = stream.session_id() {
                stored.agent_session_id = Some(id.to_string());
            }
            match outcome.status {
                RunStatus::Succeeded if !extracted.text.is_empty() => {
                    if let (Some(Ok(map)), false) = (extracted.map, curator) {
                        stored.session.apply(map);
                        if let Some(index) = &index {
                            tutor::store::canonicalize_skills(&mut stored.session.skills, index);
                        }
                    }
                    stored.session.status = TutorStatus::Idle;
                    // The reply stands; what went wrong afterwards is shown
                    // with it.
                    stored.session.error = vault_error.map(|err| {
                        format!("the vault could not be tidied after this reply: {err}")
                    });
                    Some(TutorMessage {
                        id: turn.message_id.clone(),
                        role: TutorRole::Tutor,
                        text: extracted.text,
                        created_at: now_string(),
                    })
                }
                RunStatus::Cancelled => {
                    stored.session.status = TutorStatus::Idle;
                    stored.session.error = None;
                    None
                }
                _ => {
                    stored.session.status = TutorStatus::Failed;
                    let error = outcome.error.unwrap_or_else(|| {
                        if curator {
                            "the agent did not reply".to_string()
                        } else {
                            "the tutor did not reply".to_string()
                        }
                    });
                    stored.session.error = Some(if lost {
                        // Open a new conversation next time instead of
                        // failing the same way for ever.
                        stored.agent_session_id = None;
                        let restart = if curator {
                            "with a recap of this chat"
                        } else {
                            "from the skill map"
                        };
                        format!(
                            "{error} (the agent no longer has this conversation; \
                             your next message starts it again {restart})"
                        )
                    } else {
                        error
                    });
                    None
                }
            }
        });
        if curator {
            self.emit(Event::VaultChanged);
            // Captures that arrived while the chat held the vault.
            self.auto_process();
        }
    }

    // ----- reviews ------------------------------------------------------

    /// The review queue: due cards, then new cards within today's allowance.
    pub fn list_due_cards(&self, limit: usize) -> Result<Vec<Card>> {
        self.refresh()?;
        let new_per_day = self.get_settings().new_cards_per_day;
        lock(&self.inner.srs).list_due(Clock::system(), limit, new_per_day)
    }

    /// Grades a card: 1 again, 2 hard, 3 good, 4 easy.
    pub fn grade_card(&self, card_id: &str, rating: u8) -> Result<Card> {
        lock(&self.inner.srs).grade(card_id, rating, Clock::system())
    }

    pub fn get_review_stats(&self) -> Result<ReviewStats> {
        self.refresh()?;
        let new_per_day = self.get_settings().new_cards_per_day;
        lock(&self.inner.srs).stats(Clock::system(), new_per_day)
    }
}
