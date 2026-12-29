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
}

impl JobStatus {
    pub(super) fn label(&self) -> String {
        match self {
            JobStatus::Running => "running".to_string(),
            JobStatus::Completed { exit_code } => format!("completed (exit {exit_code})"),
            JobStatus::Killed { .. } => "killed".to_string(),
        }
    }
    fn is_finished(&self) -> bool {
        !matches!(self, JobStatus::Running)
    }
    fn exit_code(&self) -> Option<i32> {
        match self {
            JobStatus::Running => None,
            JobStatus::Completed { exit_code } | JobStatus::Killed { exit_code } => {
                Some(*exit_code)
            }
        }
    }
}

pub(super) struct Job {
    pub(super) id: String,
    pub(super) pid: u32,
    pub(super) command: String,
    pub(super) owner: Option<String>,
    pub(super) started: Instant,
    pub(super) status: JobStatus,
    pub(super) output: Arc<Mutex<Capture>>,
    pub(super) kill_requested: Arc<AtomicBool>,
    pub(super) notified: bool,
    pub(super) notify: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletedJob {
    pub id: String,
    pub command: String,
    pub exit_code: Option<i32>,
    pub status_label: String,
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

pub(super) fn push_job(
    command: &str,
    pid: u32,
    owner: Option<String>,
    output: Arc<Mutex<Capture>>,
    kill_requested: Arc<AtomicBool>,
    notify: bool,
) -> Result<String, String> {
    let mut reg = registry()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if reg.jobs.len() >= MAX_JOBS {
        if let Some(pos) = reg.jobs.iter().position(|j| j.status.is_finished()) {
            let evicted = reg.jobs.remove(pos);
            super::mirror_job_removed(&evicted.id);
        } else {
            return Err(format!("too many background jobs (max {MAX_JOBS})"));
        }
    }
    let id = format!("j{}", reg.next);
    reg.next += 1;
    super::mirror_job_registered(&id, owner.as_deref(), command, notify);
    reg.jobs.push(Job {
        id: id.clone(),
        pid,
        command: command.to_string(),
        owner,
        started: Instant::now(),
        status: JobStatus::Running,
        output,
        kill_requested,
        notified: false,
        notify,
    });
    Ok(id)
}

pub(super) fn record_finished(id: &str, code: i32, killed: bool) {
    let mut notify_waiter = false;
    {
        if let Ok(mut reg) = registry().lock()
            && let Some(job) = reg.jobs.iter_mut().find(|j| j.id == id)
        {
            job.status = if killed {
                JobStatus::Killed { exit_code: code }
            } else {
                JobStatus::Completed { exit_code: code }
            };
            notify_waiter = job.notify;
        }
    }
    super::mirror_job_finished(id, code, killed);
    // Wake turn loops waiting on this job (lock already released).
    if notify_waiter {
        completion_notify().notify_waiters();
    }
}

/// Starts a background shell: only the quick fork/exec runs on the caller
/// thread; stdout reading and exit waiting live on dedicated OS threads, so
/// no async runtime thread ever blocks on the job.
pub fn spawn_background(
    command: &str,
    cwd: &Path,
    owner_session: Option<String>,
    notify: bool,
) -> Result<JobHandle, String> {
    let mut child = shell_command(command, cwd)
        .spawn()
        .map_err(|err| format!("failed to start shell: {err}"))?;
    let pid = child.id();
    let stdout = child.stdout.take();
    let output = Arc::new(Mutex::new(Capture::default()));
    let kill_requested = Arc::new(AtomicBool::new(false));
    let id = push_job(
        command,
        pid,
        owner_session,
        output.clone(),
        kill_requested.clone(),
        notify,
    )?;
    let reader = spawn_reader(stdout, output);
    let waiter_id = id.clone();
    thread::spawn(move || {
        let status = child.wait().ok();
        let code = exit_code(status);
        let _ = reader.join();
        record_finished(&waiter_id, code, kill_requested.load(Ordering::SeqCst));
    });
    Ok(JobHandle { id, pid })
}

pub(super) fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or("")
}

fn completion_notify() -> &'static tokio::sync::Notify {
    static NOTIFY: OnceLock<tokio::sync::Notify> = OnceLock::new();
    NOTIFY.get_or_init(tokio::sync::Notify::new)
}

pub fn take_completed(owner: Option<&str>) -> Vec<CompletedJob> {
    let mut reg = registry()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut done = Vec::new();
    for job in &mut reg.jobs {
        if job.notified || !job.notify || !job.status.is_finished() {
            continue;
        }
        let belongs = match owner {
            Some(want) => job.owner.as_deref() == Some(want),
            None => job.owner.is_none(),
        };
        if !belongs {
            continue;
        }
        job.notified = true;
        done.push(CompletedJob {
            id: job.id.clone(),
            command: first_line(&job.command).to_string(),
            exit_code: job.status.exit_code(),
            status_label: job.status.label(),
        });
    }
    done
}

/// True when the session still has a running background job with notify=true.
pub fn has_running_notify(owner: &str) -> bool {
    let reg = registry()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    reg.jobs
        .iter()
        .any(|job| job.notify && job.owner.as_deref() == Some(owner) && !job.status.is_finished())
}

/// Waits for any notify=true job owned by `owner` to finish (completed or
/// killed), returning at once when none is running. Event-driven: the job
/// waiter thread calls `notify_waiters` after recording the status.
pub async fn wait_completed(owner: &str) {
    loop {
        let notified = completion_notify().notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        let (running, ready) = {
            let reg = registry()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut running = false;
            let mut ready = false;
            for job in &reg.jobs {
                if !job.notify || job.owner.as_deref() != Some(owner) {
                    continue;
                }
                if job.status.is_finished() {
                    ready |= !job.notified;
                } else {
                    running = true;
                }
            }
            (running, ready)
        };
        if !running || ready {
            return;
        }
        notified.await;
    }
}
