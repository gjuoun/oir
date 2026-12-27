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
