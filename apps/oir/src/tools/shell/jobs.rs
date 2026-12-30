use std::io::Read;
use std::path::Path;
use std::process::{ChildStdout, Command as ProcessCommand, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Instant;

use crate::tools::files::{Capture, exit_code};

const MAX_JOBS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum JobStatus {
    Running,
    Completed { exit_code: i32 },
    Killed { exit_code: i32 },
    TimedOut { exit_code: i32 },
}

impl JobStatus {
    pub(super) fn label(&self) -> String {
        match self {
            JobStatus::Running => "running".to_string(),
            JobStatus::Completed { exit_code } => format!("completed (exit {exit_code})"),
            JobStatus::Killed { .. } => "killed".to_string(),
            JobStatus::TimedOut { .. } => "timeout".to_string(),
        }
    }
    pub(super) fn is_finished(&self) -> bool {
        !matches!(self, JobStatus::Running)
    }
    pub(super) fn exit_code(&self) -> Option<i32> {
        match self {
            JobStatus::Running => None,
            JobStatus::Completed { exit_code }
            | JobStatus::Killed { exit_code }
            | JobStatus::TimedOut { exit_code } => Some(*exit_code),
        }
    }
}

#[allow(clippy::struct_excessive_bools)]
pub(super) struct Job {
    pub(super) id: String,
    pub(super) pid: u32,
    pub(super) command: String,
    pub(super) owner: Option<String>,
    pub(super) started: Instant,
    pub(super) status: JobStatus,
    pub(super) output: Arc<Mutex<Capture>>,
    pub(super) kill_requested: Arc<AtomicBool>,
    pub(super) timed_out: bool,
    pub(super) notified: bool,
    pub(super) notify: bool,
    pub(super) foreground: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletedJob {
    pub id: String,
    pub command: String,
    pub exit_code: Option<i32>,
    pub status_label: String,
    pub tail: String,
    pub outcome: crate::kernel::jobs::JobOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobHandle {
    pub id: String,
    pub pid: u32,
}

pub(super) struct Registry {
    pub(super) jobs: Vec<Job>,
    pub(super) next: u64,
}

pub(super) fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        Mutex::new(Registry {
            jobs: Vec::new(),
            next: 1,
        })
    })
}

pub(super) fn shell_command(command: &str, cwd: &Path) -> ProcessCommand {
    let shell = std::env::var("SHELL")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/bin/sh".to_string());
    // No /bin/sh on Windows: `sh` resolves via PATH (Git Bash / MSYS2).
    let mut cmd = ProcessCommand::new(if cfg!(unix) { "/bin/sh" } else { "sh" });
    cmd.arg("-c")
        .arg("exec 2>&1; exec \"$1\" -c \"$2\"")
        .arg("oir-shell")
        .arg(&shell)
        .arg(command)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    super::new_process_group(&mut cmd);
    cmd
}

pub(super) fn spawn_reader(
    stdout: Option<ChildStdout>,
    output: Arc<Mutex<Capture>>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        if let Some(mut stdout) = stdout {
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                match stdout.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if let Ok(mut capture) = output.lock() {
                            capture.add(&buf[..n]);
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        }
    })
}

pub(super) fn eviction_position(jobs: &[Job]) -> Option<usize> {
    let first = |j: &Job| j.status.is_finished() && (j.notified || !j.notify);
    jobs.iter()
        .position(first)
        .or_else(|| jobs.iter().position(|j| j.status.is_finished()))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn push_job(
    command: &str,
    pid: u32,
    owner: Option<String>,
    output: Arc<Mutex<Capture>>,
    kill_requested: Arc<AtomicBool>,
    notify: bool,
    started: Instant,
    timeout_ms: Option<u64>,
    foreground: bool,
) -> Result<String, String> {
    let mut reg = registry()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let id = format!("j{}", reg.next);
    if !super::mirror_job_registered(&id, owner.as_deref(), command, notify, timeout_ms) {
        return Err("owner session is stopped or inactive".to_owned());
    }
    if reg.jobs.len() >= MAX_JOBS {
        let Some(pos) = eviction_position(&reg.jobs) else {
            super::mirror_job_removed(&id);
            return Err(format!("too many background jobs (max {MAX_JOBS})"));
        };
        let evicted = reg.jobs.remove(pos);
        super::mirror_job_removed(&evicted.id);
    }
    reg.next += 1;
    reg.jobs.push(Job {
        id: id.clone(),
        pid,
        command: command.to_string(),
        owner,
        started,
        status: JobStatus::Running,
        output,
        kill_requested,
        timed_out: false,
        notified: false,
        notify,
        foreground,
    });
    Ok(id)
}

/// Start a background shell; reader/waiter run on dedicated OS threads.
pub fn spawn_background(
    command: &str,
    cwd: &Path,
    owner_session: Option<String>,
    notify: bool,
) -> Result<JobHandle, String> {
    spawn_background_with_timeout(command, cwd, owner_session, notify, None)
}

/// Like [spawn_background] with an optional per-job timeout (ms from spawn).
pub fn spawn_background_with_timeout(
    command: &str,
    cwd: &Path,
    owner_session: Option<String>,
    notify: bool,
    timeout_ms: Option<u64>,
) -> Result<JobHandle, String> {
    let timeout_ms = timeout_ms.filter(|ms| crate::kernel::jobs::valid_timeout_ms(*ms));
    let started = Instant::now();
    let mut child = shell_command(command, cwd)
        .spawn()
        .map_err(|err| format!("failed to start shell: {err}"))?;
    let pid = child.id();
    let stdout = child.stdout.take();
    let output = Arc::new(Mutex::new(Capture::default()));
    let kill_requested = Arc::new(AtomicBool::new(false));
    let id = match push_job(
        command,
        pid,
        owner_session,
        output.clone(),
        kill_requested.clone(),
        notify,
        started,
        timeout_ms,
        false,
    ) {
        Ok(id) => id,
        Err(err) => {
            super::blocking::kill_group_sync(pid);
            let _ = child.wait();
            return Err(err);
        }
    };
    if let Some(deadline) =
        timeout_ms.and_then(|ms| started.checked_add(std::time::Duration::from_millis(ms)))
    {
        super::tail::spawn_watchdog(id.clone(), deadline);
    }
    let reader = spawn_reader(stdout, output);
    let waiter_id = id.clone();
    thread::spawn(move || {
        let status = child.wait().ok();
        let code = exit_code(status);
        let _ = reader.join();
        super::finish::record_finished(&waiter_id, code, kill_requested.load(Ordering::SeqCst));
    });
    Ok(JobHandle { id, pid })
}

pub(super) fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or("")
}
