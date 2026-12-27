//! The persisted list of agent runs (`.postgrad/runs/index.json`) and their
//! raw logs (`.postgrad/runs/<run id>.log`).

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

use chrono::{DateTime, SecondsFormat, Utc};

use super::{AgentRun, RunStatus};
use crate::capture::validate_id;
use crate::error::{Error, Result};
use crate::vault::{atomic_write, Vault};

pub const MAX_RUNS: usize = 50;
/// Upper bound on what `read_log` returns; stream-json logs get large.
pub const MAX_LOG_BYTES: u64 = 512 * 1024;

fn index_path(vault: &Vault) -> PathBuf {
    vault.runs_dir().join("index.json")
}

pub fn log_path(vault: &Vault, run_id: &str) -> PathBuf {
    vault.runs_dir().join(format!("{run_id}.log"))
}

/// All recorded runs, newest first.
pub fn list(vault: &Vault) -> Vec<AgentRun> {
    fs::read(index_path(vault))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write(vault: &Vault, runs: &[AgentRun]) -> Result<()> {
    atomic_write(&index_path(vault), &serde_json::to_vec_pretty(runs)?)
}

/// Inserts or updates a run, keeping the newest [`MAX_RUNS`] and removing
/// the logs of the runs that fall off the end.
pub fn save(vault: &Vault, run: &AgentRun) -> Result<()> {
    let mut runs = list(vault);
    match runs.iter_mut().find(|existing| existing.id == run.id) {
        Some(existing) => *existing = run.clone(),
        None => runs.insert(0, run.clone()),
    }
    runs.sort_by(|a, b| {
        b.started_at
            .cmp(&a.started_at)
            .then_with(|| b.id.cmp(&a.id))
    });
    for dropped in runs.iter().skip(MAX_RUNS) {
        let _ = fs::remove_file(log_path(vault, &dropped.id));
    }
    runs.truncate(MAX_RUNS);
    write(vault, &runs)
}

/// Marks runs that were still `running` when the app last stopped as failed.
/// Returns the runs that were changed.
pub fn recover_interrupted(vault: &Vault, now: DateTime<Utc>) -> Result<Vec<AgentRun>> {
    let mut runs = list(vault);
    let mut changed = Vec::new();
    for run in runs
        .iter_mut()
        .filter(|run| run.status == RunStatus::Running)
    {
        run.status = RunStatus::Failed;
        run.finished_at = Some(now.to_rfc3339_opts(SecondsFormat::Secs, true));
        run.error = Some("interrupted: the app quit while the agent was running".to_string());
        changed.push(run.clone());
    }
    if !changed.is_empty() {
        write(vault, &runs)?;
    }
    Ok(changed)
}

/// The raw log of a run (its last [`MAX_LOG_BYTES`] if it is larger).
pub fn read_log(vault: &Vault, run_id: &str) -> Result<String> {
    validate_id(run_id)?;
    let mut file = fs::File::open(log_path(vault, run_id))
        .map_err(|_| Error::NotFound(format!("log of run {run_id}")))?;
    let len = file.metadata()?.len();
    let mut bytes = Vec::new();
    if len > MAX_LOG_BYTES {
        file.seek(SeekFrom::Start(len - MAX_LOG_BYTES))?;
        file.read_to_end(&mut bytes)?;
        // Drop the partial first line.
        let start = bytes.iter().position(|&b| b == b'\n').map_or(0, |i| i + 1);
        let mut text = String::from("[… earlier output omitted …]\n");
        text.push_str(&String::from_utf8_lossy(&bytes[start..]));
        Ok(text)
    } else {
        file.read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::{AgentKind, RunKind};
    use chrono::{Duration, TimeZone};

    fn vault() -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::new(dir.path());
        vault.init().unwrap();
        (dir, vault)
    }

    fn run(n: i64, status: RunStatus) -> AgentRun {
        let started = Utc.with_ymd_and_hms(2026, 3, 1, 0, 0, 0).unwrap() + Duration::minutes(n);
        AgentRun {
            id: format!("run-{n:03}"),
            kind: RunKind::Ingest,
            started_at: started.to_rfc3339_opts(SecondsFormat::Secs, true),
            finished_at: None,
            status,
            agent: AgentKind::Claude,
            capture_ids: vec![format!("c{n}")],
            summary: None,
            error: None,
        }
    }

    #[test]
    fn save_upserts_and_lists_newest_first() {
        let (_dir, vault) = vault();
        assert!(list(&vault).is_empty());
        save(&vault, &run(1, RunStatus::Running)).unwrap();
        save(&vault, &run(2, RunStatus::Running)).unwrap();
        let mut finished = run(1, RunStatus::Succeeded);
        finished.summary = Some("done".into());
        save(&vault, &finished).unwrap();
        let runs = list(&vault);
        assert_eq!(
            runs.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            ["run-002", "run-001"]
        );
        assert_eq!(runs[1], finished);
        // The file is a camelCase JSON array.
        let raw: serde_json::Value =
            serde_json::from_slice(&fs::read(index_path(&vault)).unwrap()).unwrap();
        assert_eq!(raw[0]["captureIds"][0], "c2");
    }

    #[test]
    fn keeps_last_50_and_removes_old_logs() {
        let (_dir, vault) = vault();
        for n in 0..55 {
            fs::write(log_path(&vault, &format!("run-{n:03}")), "log").unwrap();
            save(&vault, &run(n, RunStatus::Succeeded)).unwrap();
        }
        let runs = list(&vault);
        assert_eq!(runs.len(), MAX_RUNS);
        assert_eq!(runs[0].id, "run-054");
        assert_eq!(runs.last().unwrap().id, "run-005");
        assert!(!log_path(&vault, "run-004").exists());
        assert!(log_path(&vault, "run-005").exists());
    }

    #[test]
    fn corrupt_index_is_treated_as_empty() {
        let (_dir, vault) = vault();
        fs::write(index_path(&vault), "not json").unwrap();
        assert!(list(&vault).is_empty());
        save(&vault, &run(1, RunStatus::Running)).unwrap();
        assert_eq!(list(&vault).len(), 1);
    }

    #[test]
    fn interrupted_runs_are_marked_failed() {
        let (_dir, vault) = vault();
        save(&vault, &run(1, RunStatus::Succeeded)).unwrap();
        save(&vault, &run(2, RunStatus::Running)).unwrap();
        let now = Utc.with_ymd_and_hms(2026, 3, 2, 0, 0, 0).unwrap();
        let changed = recover_interrupted(&vault, now).unwrap();
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].id, "run-002");
        let runs = list(&vault);
        assert_eq!(runs[0].status, RunStatus::Failed);
        assert_eq!(runs[0].finished_at.as_deref(), Some("2026-03-02T00:00:00Z"));
        assert!(runs[0].error.as_deref().unwrap().contains("interrupted"));
        assert_eq!(runs[1].status, RunStatus::Succeeded);
        assert!(recover_interrupted(&vault, now).unwrap().is_empty());
    }

    #[test]
    fn read_log_validates_ids_and_truncates_large_logs() {
        let (_dir, vault) = vault();
        fs::write(log_path(&vault, "run-001"), "line one\nline two\n").unwrap();
        assert_eq!(read_log(&vault, "run-001").unwrap(), "line one\nline two\n");
        assert!(matches!(
            read_log(&vault, "run-999"),
            Err(Error::NotFound(_))
        ));
        assert!(matches!(
            read_log(&vault, "../index"),
            Err(Error::Invalid(_))
        ));

        let big: String = (0..40_000)
            .map(|i| format!("line number {i:08}\n"))
            .collect();
        assert!(big.len() as u64 > MAX_LOG_BYTES);
        fs::write(log_path(&vault, "run-002"), &big).unwrap();
        let text = read_log(&vault, "run-002").unwrap();
        assert!(text.len() as u64 <= MAX_LOG_BYTES + 64);
        assert!(text.starts_with("[… earlier output omitted …]\nline number "));
        assert!(text.ends_with("line number 00039999\n"));
    }
}
