//! The facade: one object, one method per UI command.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use chrono::{Local, SecondsFormat, Utc};

use crate::agent::runner::DEFAULT_TIMEOUT;
use crate::agent::{
    build_command, choose_agent, detect_agents, prompts, run_agent, runs, AgentInvocation,
    AgentKind, AgentRun, CancelToken, DetectedAgents, Permissions, RunKind, RunOptions, RunStatus,
    Status,
};
use crate::capture::{self, Capture, CaptureStatus, NewCapture};
use crate::error::{Error, Result};
use crate::events::{Event, EventBus};
use crate::notes::{BrokenLink, Graph, Note, SearchHit, VaultIndex};
use crate::settings::{AppConfig, Settings};
use crate::shake::ShakeDetector;
use crate::srs::{Card, Clock, ReviewStats, SrsStore, SyncReport};
use crate::vault::{home_dir, Vault};

/// Most captures handed to the agent in one run.
pub const INGEST_BATCH_SIZE: usize = 5;

struct ActiveRun {
    id: String,
    cancel: CancelToken,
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
        let srs = SrsStore::open(&vault.db_path())?;

        // Clean up after a previous session that ended mid-run.
        runs::recover_interrupted(&vault, Utc::now())?;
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
    /// the other vault; this is refused while an agent run is in progress.
    pub fn set_settings(&self, settings: Settings) -> Result<Settings> {
        let settings = settings.normalized();
        let vault_changed = {
            let active = lock(&self.inner.active);
            let mut current = lock(&self.inner.settings);
            let vault_changed = current.vault_path != settings.vault_path;
            if vault_changed {
                if active.is_some() {
                    return Err(Error::AgentBusy);
                }
                let vault = settings.vault();
                vault.init()?;
                let srs = SrsStore::open(&vault.db_path())?;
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
        let (capture, created) = capture::add(&self.vault(), new, Utc::now())?;
        if created {
            self.emit(Event::CaptureCreated(capture.clone()));
            self.auto_process();
        }
        Ok(capture)
    }

    /// Captures, newest first.
    pub fn list_captures(&self) -> Result<Vec<Capture>> {
        capture::list(&self.vault())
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
            if active.is_some() {
                return Err(Error::AgentBusy);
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
                    events.push(Event::CaptureUpdated(capture.clone()));
                    captures.push(capture);
                }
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

        // Whatever the agent did not explicitly settle is settled here, so a
        // capture can never be left "processing" or be retried forever.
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
                self.emit(Event::CaptureUpdated(updated));
            }
        }

        let sync_error = self.sync_cards().err().map(|err| err.to_string());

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
        Ok(index.graph(&counts))
    }

    pub fn get_note(&self, id: &str) -> Result<Note> {
        let (index, _) = self.refresh()?;
        let canonical = index
            .get(id)
            .map(|note| note.id.clone())
            .ok_or_else(|| Error::NotFound(format!("note {id}")))?;
        let cards = lock(&self.inner.srs).cards_for_note(&canonical)?;
        index.note(&canonical, cards)
    }

    /// Top 20 notes matching the query, title matches first.
    pub fn search_notes(&self, query: &str) -> Result<Vec<SearchHit>> {
        Ok(VaultIndex::scan(&self.vault())?.search(query))
    }

    /// `[[links]]` that point at no note.
    pub fn broken_links(&self) -> Result<Vec<BrokenLink>> {
        Ok(VaultIndex::scan(&self.vault())?.broken_links().to_vec())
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
