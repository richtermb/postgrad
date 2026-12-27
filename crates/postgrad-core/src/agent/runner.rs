//! Running the agent as a child process: streaming its output, cancelling,
//! timing out and logging.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use super::command::AgentCommand;
use super::stream::StreamParser;
use super::{AgentKind, RunStatus};

pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const POLL: Duration = Duration::from_millis(50);
/// How long to keep reading output after the process has exited (a stray
/// grandchild can hold the pipe open forever).
const DRAIN_AFTER_EXIT: Duration = Duration::from_secs(2);
/// Grace period between asking the process group to stop and killing it.
const KILL_GRACE: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}

/// One line of agent output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentLine {
    pub stream: Stream,
    /// The line exactly as the agent printed it (without the newline).
    pub raw: String,
    /// A short human-readable rendering, when the line is worth showing.
    pub text: Option<String>,
}

/// Shared flag to stop a running agent from another thread.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Debug, Clone)]
pub struct RunOptions {
    pub timeout: Duration,
    /// Where to write the complete raw log of the run.
    pub log_path: Option<PathBuf>,
    /// Add to an existing log instead of replacing it (a conversation of
    /// several processes shares one log).
    pub append_log: bool,
    pub cancel: CancelToken,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            timeout: DEFAULT_TIMEOUT,
            log_path: None,
            append_log: false,
            cancel: CancelToken::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutcome {
    /// `Succeeded`, `Failed` or `Cancelled`; never `Running`.
    pub status: RunStatus,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub summary: Option<String>,
    pub error: Option<String>,
}

/// The raw log of a run. Writing is best effort: a log that cannot be
/// written never fails the run.
pub struct Log(Option<File>);

impl Log {
    fn open(path: Option<&Path>, append: bool) -> Self {
        let file = path.and_then(|path| {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if append {
                File::options().create(true).append(true).open(path).ok()
            } else {
                File::create(path).ok()
            }
        });
        Self(file)
    }

    pub fn line(&mut self, text: &str) {
        if let Some(file) = &mut self.0 {
            let _ = writeln!(file, "{text}");
        }
    }
}

fn spawn_reader(stream: Stream, pipe: impl Read + Send + 'static, tx: Sender<(Stream, String)>) {
    thread::spawn(move || {
        let mut reader = BufReader::new(pipe);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let line = String::from_utf8_lossy(&buf);
                    let line = line.trim_end_matches(['\n', '\r']).to_string();
                    if tx.send((stream, line)).is_err() {
                        break;
                    }
                }
            }
        }
    });
}

/// Stops the child and everything it started.
fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    {
        // The child leads its own process group (see `run_agent`), so a
        // negative pid signals the whole tree.
        let group = -(child.id() as i32);
        // SAFETY: plain syscall with integer arguments.
        unsafe { libc::kill(group, libc::SIGTERM) };
        let deadline = Instant::now() + KILL_GRACE;
        while Instant::now() < deadline {
            if matches!(child.try_wait(), Ok(Some(_))) {
                break;
            }
            thread::sleep(POLL);
        }
        // SAFETY: as above.
        unsafe { libc::kill(group, libc::SIGKILL) };
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn describe_exit(status: ExitStatus) -> String {
    match status.code() {
        Some(code) => format!("the agent exited with status {code}"),
        None => "the agent was terminated by a signal".to_string(),
    }
}

/// How a child process ended.
#[derive(Debug)]
pub enum ProcessEnd {
    /// It could not be started.
    NotStarted(String),
    Cancelled,
    TimedOut,
    Exited(ExitStatus),
    /// Waiting on it failed.
    Lost,
}

/// What the output of a run said about its result. Implemented by the
/// parsers of the agents' output.
pub trait Report {
    /// The agent's closing message.
    fn summary(&self) -> Option<String>;
    /// An error reported in the output, else the tail of stderr.
    fn error(&self) -> Option<String>;
    /// Whether the output itself reported failure (a process can exit 0 and
    /// still have failed).
    fn reported_error(&self) -> bool;
}

impl Report for StreamParser {
    fn summary(&self) -> Option<String> {
        StreamParser::summary(self)
    }

    fn error(&self) -> Option<String> {
        StreamParser::error(self)
    }

    fn reported_error(&self) -> bool {
        StreamParser::reported_error(self)
    }
}

/// Runs the command to completion in its own process group, logging every
/// line, with cancellation and a timeout. `on_line` is called on the calling
/// thread for every line of output, in order. Returns how the process ended
/// and the log, for [`conclude`] to finish.
pub fn run_process(
    command: &AgentCommand,
    options: &RunOptions,
    on_line: &mut dyn FnMut(Stream, &str),
) -> (ProcessEnd, Log) {
    let mut log = Log::open(options.log_path.as_deref(), options.append_log);
    log.line(&format!(
        "$ cd {} && {} {}",
        command.cwd.display(),
        command.program.display(),
        command
            .args
            .iter()
            .map(|arg| format!("{arg:?}"))
            .collect::<Vec<_>>()
            .join(" ")
    ));

    let mut process = Command::new(&command.program);
    process
        .args(&command.args)
        .current_dir(&command.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in &command.env_remove {
        process.env_remove(name);
    }
    for (name, value) in &command.env {
        process.env(name, value);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        process.process_group(0);
    }

    let mut child = match process.spawn() {
        Ok(child) => child,
        Err(err) => {
            let error = format!("could not start {}: {err}", command.program.display());
            return (ProcessEnd::NotStarted(error), log);
        }
    };

    let (tx, rx) = channel();
    if let Some(stdout) = child.stdout.take() {
        spawn_reader(Stream::Stdout, stdout, tx.clone());
    }
    if let Some(stderr) = child.stderr.take() {
        spawn_reader(Stream::Stderr, stderr, tx.clone());
    }
    drop(tx);

    let mut handle = |stream: Stream, raw: String, log: &mut Log| {
        log.line(&match stream {
            Stream::Stdout => raw.clone(),
            Stream::Stderr => format!("[stderr] {raw}"),
        });
        on_line(stream, &raw);
    };

    let deadline = Instant::now() + options.timeout;
    let mut pipes_open = true;
    let mut end: Option<ProcessEnd> = None;
    while end.is_none() {
        if pipes_open {
            match rx.recv_timeout(POLL) {
                Ok((stream, raw)) => handle(stream, raw, &mut log),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => pipes_open = false,
            }
        } else {
            thread::sleep(POLL);
        }
        if options.cancel.is_cancelled() {
            end = Some(ProcessEnd::Cancelled);
        } else if Instant::now() >= deadline {
            end = Some(ProcessEnd::TimedOut);
        } else {
            match child.try_wait() {
                Ok(Some(status)) => end = Some(ProcessEnd::Exited(status)),
                Ok(None) => {}
                Err(_) => end = Some(ProcessEnd::Lost),
            }
        }
    }
    let end = end.unwrap_or(ProcessEnd::Lost);

    if !matches!(end, ProcessEnd::Exited(_)) {
        kill_tree(&mut child);
    }
    // Collect whatever output is still in flight.
    let drain_deadline = Instant::now() + DRAIN_AFTER_EXIT;
    while pipes_open {
        let left = drain_deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match rx.recv_timeout(left) {
            Ok((stream, raw)) => handle(stream, raw, &mut log),
            Err(_) => pipes_open = false,
        }
    }
    (end, log)
}

/// Turns the way a process ended and what its output reported into the
/// outcome of the run, and closes the log with it.
pub fn conclude(
    end: ProcessEnd,
    report: &dyn Report,
    options: &RunOptions,
    mut log: Log,
) -> RunOutcome {
    let exit_code = match &end {
        ProcessEnd::Exited(status) => status.code(),
        _ => None,
    };
    let timed_out = matches!(end, ProcessEnd::TimedOut);
    let (status, error) = match end {
        ProcessEnd::NotStarted(error) => (RunStatus::Failed, Some(error)),
        ProcessEnd::Cancelled => (RunStatus::Cancelled, Some("cancelled".to_string())),
        ProcessEnd::TimedOut => {
            let minutes = options.timeout.as_secs_f64() / 60.0;
            (
                RunStatus::Failed,
                Some(format!(
                    "the agent timed out after {minutes:.0} min and was stopped"
                )),
            )
        }
        ProcessEnd::Exited(status) if status.success() && !report.reported_error() => {
            (RunStatus::Succeeded, None)
        }
        ProcessEnd::Exited(status) => {
            let detail = report.error().or_else(|| report.summary());
            let error = match (status.success(), detail) {
                (true, Some(detail)) => detail,
                (_, Some(detail)) => format!("{}: {detail}", describe_exit(status)),
                (_, None) => describe_exit(status),
            };
            (RunStatus::Failed, Some(error))
        }
        ProcessEnd::Lost => (
            RunStatus::Failed,
            Some("lost track of the agent process".to_string()),
        ),
    };
    log.line(&format!(
        "[postgrad] {}",
        match (&status, &error) {
            (RunStatus::Succeeded, _) => "finished successfully".to_string(),
            (_, Some(error)) => error.clone(),
            (_, None) => "failed".to_string(),
        }
    ));
    RunOutcome {
        status,
        exit_code,
        timed_out,
        summary: report.summary(),
        error,
    }
}

/// Runs the agent to completion. `on_line` is called on the calling thread
/// for every line of output, in order.
pub fn run_agent(
    kind: AgentKind,
    command: &AgentCommand,
    options: &RunOptions,
    on_line: &mut dyn FnMut(&AgentLine),
) -> RunOutcome {
    let mut parser = StreamParser::new(kind, &command.cwd);
    let (end, log) = run_process(command, options, &mut |stream, raw| {
        let text = parser.feed(stream, raw);
        on_line(&AgentLine {
            stream,
            raw: raw.to_string(),
            text,
        });
    });
    conclude(end, &parser, options, log)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::agent::detect::make_executable;
    use std::fs;

    fn script(dir: &Path, body: &str) -> AgentCommand {
        let program = dir.join("fake-agent");
        make_executable(&program, &format!("#!/bin/sh\n{body}\n"));
        AgentCommand {
            program,
            args: vec!["-p".into(), "the prompt".into()],
            cwd: dir.to_path_buf(),
            env: vec![("FAKE_VAR".into(), "from-env".into())],
            env_remove: vec![],
        }
    }

    fn run(command: &AgentCommand, options: &RunOptions) -> (RunOutcome, Vec<AgentLine>) {
        let mut lines = Vec::new();
        let outcome = run_agent(AgentKind::Claude, command, options, &mut |line| {
            lines.push(line.clone())
        });
        (outcome, lines)
    }

    #[test]
    fn streams_lines_and_extracts_summary_and_writes_log() {
        let dir = tempfile::tempdir().unwrap();
        let command = script(
            dir.path(),
            r#"echo '{"type":"system","subtype":"init","model":"m"}'
echo "args: $1 $2 env: $FAKE_VAR cwd: $(pwd -P)"
echo 'a warning' >&2
echo '{"type":"result","subtype":"success","is_error":false,"result":"All done."}'"#,
        );
        let log_path = dir.path().join("logs/run.log");
        let options = RunOptions {
            log_path: Some(log_path.clone()),
            ..Default::default()
        };
        let (outcome, lines) = run(&command, &options);
        assert_eq!(outcome.status, RunStatus::Succeeded, "{outcome:?}");
        assert_eq!(outcome.exit_code, Some(0));
        assert_eq!(outcome.summary.as_deref(), Some("All done."));
        assert_eq!(outcome.error, None);

        let stdout: Vec<&AgentLine> = lines
            .iter()
            .filter(|l| l.stream == Stream::Stdout)
            .collect();
        assert_eq!(stdout.len(), 3);
        assert_eq!(stdout[0].text.as_deref(), Some("Claude Code started (m)"));
        let real_cwd = fs::canonicalize(dir.path()).unwrap();
        assert_eq!(
            stdout[1].raw,
            format!(
                "args: -p the prompt env: from-env cwd: {}",
                real_cwd.display()
            )
        );
        assert_eq!(stdout[2].text.as_deref(), Some("Finished"));
        let stderr: Vec<&AgentLine> = lines
            .iter()
            .filter(|l| l.stream == Stream::Stderr)
            .collect();
        assert_eq!(stderr.len(), 1);
        assert_eq!(stderr[0].raw, "a warning");

        let log = fs::read_to_string(log_path).unwrap();
        assert!(log.starts_with("$ cd "));
        assert!(log.contains("\"the prompt\""));
        assert!(log.contains("\n[stderr] a warning\n"));
        assert!(log.contains("\"result\":\"All done.\""));
        assert!(log.trim_end().ends_with("[postgrad] finished successfully"));
    }

    #[test]
    fn nonzero_exit_fails_with_stderr_detail() {
        let dir = tempfile::tempdir().unwrap();
        let command = script(
            dir.path(),
            "echo 'partial output'\necho 'Error: not logged in' >&2\nexit 3",
        );
        let (outcome, _) = run(&command, &RunOptions::default());
        assert_eq!(outcome.status, RunStatus::Failed);
        assert_eq!(outcome.exit_code, Some(3));
        assert_eq!(
            outcome.error.as_deref(),
            Some("the agent exited with status 3: Error: not logged in")
        );
        assert_eq!(outcome.summary.as_deref(), Some("partial output"));
    }

    #[test]
    fn error_result_fails_even_with_exit_zero() {
        let dir = tempfile::tempdir().unwrap();
        let command = script(
            dir.path(),
            r#"echo '{"type":"result","subtype":"error_during_execution","is_error":true}'"#,
        );
        let (outcome, _) = run(&command, &RunOptions::default());
        assert_eq!(outcome.status, RunStatus::Failed);
        assert_eq!(outcome.error.as_deref(), Some("error during execution"));
    }

    #[test]
    fn missing_binary_is_a_failed_run() {
        let dir = tempfile::tempdir().unwrap();
        let mut command = script(dir.path(), "true");
        command.program = dir.path().join("does-not-exist");
        let log_path = dir.path().join("run.log");
        let options = RunOptions {
            log_path: Some(log_path.clone()),
            ..Default::default()
        };
        let (outcome, lines) = run(&command, &options);
        assert_eq!(outcome.status, RunStatus::Failed);
        assert!(outcome.error.unwrap().starts_with("could not start"));
        assert!(lines.is_empty());
        assert!(fs::read_to_string(log_path)
            .unwrap()
            .contains("could not start"));
    }

    #[test]
    fn timeout_kills_the_whole_process_group() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("grandchild-survived");
        // A grandchild that would create a file if it outlived the kill.
        let command = script(
            dir.path(),
            &format!(
                "echo started\n(sleep 2; touch '{}') &\nsleep 30",
                marker.display()
            ),
        );
        let options = RunOptions {
            timeout: Duration::from_millis(400),
            ..Default::default()
        };
        let started = Instant::now();
        let (outcome, lines) = run(&command, &options);
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(outcome.status, RunStatus::Failed);
        assert!(outcome.timed_out);
        assert!(outcome.error.unwrap().contains("timed out"));
        assert_eq!(lines[0].raw, "started");
        thread::sleep(Duration::from_millis(2500));
        assert!(!marker.exists(), "grandchild was not killed");
    }

    #[test]
    fn cancel_stops_a_running_agent() {
        let dir = tempfile::tempdir().unwrap();
        let command = script(dir.path(), "echo started\nsleep 30\necho never");
        let options = RunOptions::default();
        let cancel = options.cancel.clone();
        let canceller = thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            cancel.cancel();
        });
        let started = Instant::now();
        let (outcome, lines) = run(&command, &options);
        canceller.join().unwrap();
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(outcome.status, RunStatus::Cancelled);
        assert_eq!(outcome.error.as_deref(), Some("cancelled"));
        assert!(lines.iter().any(|l| l.raw == "started"));
        assert!(!lines.iter().any(|l| l.raw == "never"));
    }

    #[test]
    fn output_after_closing_stdout_and_lossy_utf8_are_handled() {
        let dir = tempfile::tempdir().unwrap();
        let command = script(
            dir.path(),
            "printf 'caf\\351 ok\\n'\nprintf 'no trailing newline'",
        );
        let (outcome, lines) = run(&command, &RunOptions::default());
        assert_eq!(outcome.status, RunStatus::Succeeded);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].raw.starts_with("caf") && lines[0].raw.ends_with(" ok"));
        assert_eq!(lines[1].raw, "no trailing newline");
    }
}
