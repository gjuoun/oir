//! Live ACP child handles: one process-global list so daemon shutdown
//! can kill every harness child, including ones spawned by respawn
//! (which replaced an older registry handle).

use std::sync::{Arc, Mutex, OnceLock, Weak};

use tokio::process::Child;

fn live_children() -> &'static Mutex<Vec<Weak<Mutex<Child>>>> {
    static LIVE: OnceLock<Mutex<Vec<Weak<Mutex<Child>>>>> = OnceLock::new();
    LIVE.get_or_init(|| Mutex::new(Vec::new()))
}

/// Track a freshly spawned child handle (weak reference).
pub(super) fn register_child(child: &Arc<Mutex<Child>>) {
    if let Ok(mut live) = live_children().lock() {
        live.retain(|w| w.strong_count() > 0);
        live.push(Arc::downgrade(child));
    }
}

/// Drop the tracking entry for a child whose connection is gone.
pub(super) fn unregister_child(child: &Arc<Mutex<Child>>) {
    if let Ok(mut live) = live_children().lock() {
        live.retain(|w| match w.upgrade() {
            Some(handle) => w.strong_count() > 0 && !Arc::ptr_eq(&handle, child),
            None => false,
        });
    }
}

/// True while the child has not exited. Unix probes with waitid(WNOWAIT)
/// so the leader is never reaped here: its pid stays the process-group
/// id for a later group SIGKILL.
pub(super) fn child_running(child: &Arc<Mutex<Child>>) -> bool {
    #[cfg(unix)]
    {
        let Ok(handle) = child.lock() else {
            return false;
        };
        let Some(pid) = handle.id() else {
            return false;
        };
        let Ok(pid) = i32::try_from(pid) else {
            return false;
        };
        probe_exited(pid).is_some_and(|exited| !exited)
    }
    #[cfg(not(unix))]
    {
        let Ok(mut handle) = child.lock() else {
            return false;
        };
        matches!(handle.try_wait(), Ok(None))
    }
}

/// Some(true) = exited, Some(false) = still running, None = unknown.
#[cfg(unix)]
#[allow(unsafe_code)]
fn probe_exited(pid: i32) -> Option<bool> {
    // SAFETY: siginfo_t is a plain C struct; zeroed is a valid value.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let Ok(id) = libc::id_t::try_from(pid) else {
        return None;
    };
    // SAFETY: waitid with WNOWAIT only inspects the child's state and
    // leaves it waitable; info is a zeroed siginfo_t owned by this frame.
    let rc = loop {
        // SAFETY: same call as above; retried only when interrupted by
        // a signal before it could inspect the child.
        let rc = unsafe {
            libc::waitid(
                libc::P_PID,
                id,
                &raw mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        if rc == -1 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
            continue;
        }
        break rc;
    };
    if rc != 0 {
        return None;
    }
    #[cfg(target_os = "linux")]
    let si_pid = {
        // SAFETY: `info` was filled by a successful waitid above; si_pid()
        // only reads its pid field.
        unsafe { info.si_pid() }
    };
    #[cfg(not(target_os = "linux"))]
    let si_pid = info.si_pid;
    Some(si_pid != 0)
}

/// Kill one child: SIGKILL its process group and the child itself while
/// holding the child lock, so a concurrent `try_wait()` cannot reap the
/// leader (and free its pid for reuse) before the group signal goes out.
pub(super) fn kill_child_handle(child: &Arc<Mutex<Child>>) {
    if let Ok(mut handle) = child.lock() {
        if let Some(pid) = handle.id()
            && pid > 0
        {
            kill_process_group(pid);
        }
        let _ = handle.start_kill();
    }
}

/// SIGKILL a peer child's whole process group (children spawn as group
/// leaders; see AcpConn::spawn). Best-effort.
#[allow(unsafe_code)]
pub(super) fn kill_process_group(pid: u32) {
    if pid == 0 {
        return;
    }
    #[cfg(unix)]
    {
        if let Ok(pid) = i32::try_from(pid) {
            // SAFETY: plain kill(-pgid, SIGKILL) on a pid this module
            // spawned as a process-group leader (AcpConn::spawn).
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
    }
}

/// Kill every live ACP child (daemon shutdown).
pub(crate) fn kill_all_live_children() {
    let handles: Vec<Arc<Mutex<Child>>> = live_children().lock().map_or_else(
        |_| Vec::new(),
        |mut live| {
            live.retain(|w| w.strong_count() > 0);
            live.iter().filter_map(Weak::upgrade).collect()
        },
    );
    for handle in handles {
        kill_child_handle(&handle);
    }
}
