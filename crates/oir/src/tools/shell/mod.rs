//! Background shell jobs + the 'process' tool (OIR-26 / M2-T8).
//!
//! A process-level registry (max 64 jobs) of background 'bash' jobs: each
//! job is spawned in its own process group with stdout/stderr merged into a
//! bounded capture fed by a reader thread; a waiter thread owns the child,
//! reaps it, and records running / completed (exit N) / killed.
//! 'process kill' signals the whole process group (kill -s KILL -- -<pid>).

mod jobs;
mod process;

#[cfg(test)]
mod tests;

pub use jobs::{
    CompletedJob, JobHandle, has_running_notify, spawn_background, take_completed, wait_completed,
};
pub use process::process;
