//! Daemon IPC transport.
//!
//! Unix builds use a filesystem Unix socket; Windows builds use a named
//! pipe (`\\.\pipe\oir-<hash>`, see `paths::socket_path`). The wire
//! protocol (one JSON request line, then JSON response lines) is
//! identical, so `connection::handle_connection` is generic over any
//! `AsyncRead + AsyncWrite + Unpin` stream and only this module knows
//! which concrete stream/listener types a platform provides.
//!
//! Windows note: there is no stale socket file to unlink — a pipe name
//! exists only while a server instance is alive, so a dead daemon's
//! name is free again immediately.

use std::path::Path;

#[cfg(windows)]
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
#[cfg(unix)]
use tokio::net::{UnixListener, UnixStream};

/// Client-side stream type for the current platform.
#[cfg(unix)]
pub(crate) type ClientStream = UnixStream;
#[cfg(windows)]
pub(crate) type ClientStream = NamedPipeClient;

/// Server-side accepted stream type for the current platform.
#[cfg(unix)]
pub(crate) type ServerStream = UnixStream;
#[cfg(windows)]
pub(crate) type ServerStream = NamedPipeServer;

/// Connects to the daemon listening at `socket` (a filesystem path on
/// Unix, a `\\.\pipe\...` name on Windows).
// Windows `ClientOptions::open` is synchronous; the async signature is
// kept so Unix and Windows call sites are identical.
#[allow(clippy::unused_async)]
pub(crate) async fn connect(socket: &Path) -> std::io::Result<ClientStream> {
    #[cfg(unix)]
    {
        UnixStream::connect(socket).await
    }
    #[cfg(windows)]
    {
        ClientOptions::new().open(socket.as_os_str())
    }
}

/// Removes the socket file left by a Unix daemon. No-op on Windows,
/// where named pipes are not filesystem entries.
pub(crate) fn remove_socket_file(socket: &Path) {
    #[cfg(unix)]
    {
        let _ = std::fs::remove_file(socket);
    }
    #[cfg(not(unix))]
    {
        let _ = socket;
    }
}

/// Creates the parent directory of the socket path (Unix only; a
/// Windows pipe name has no parent directory to create).
// Always Ok on Windows (no parent dir); the Result is real on Unix.
#[allow(clippy::unnecessary_wraps)]
pub(crate) fn create_socket_parent(socket: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        match socket.parent() {
            Some(parent) => std::fs::create_dir_all(parent),
            None => Ok(()),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = socket;
        Ok(())
    }
}

/// Platform listener for daemon connections.
pub(crate) struct DaemonListener {
    #[cfg(unix)]
    inner: UnixListener,
    #[cfg(windows)]
    name: std::path::PathBuf,
    /// Next pipe instance waiting for a client (Windows idiom: a fresh
    /// instance must exist before the connected one is handed off, or
    /// clients can race a missing pipe and fail with NotFound).
    #[cfg(windows)]
    pending: NamedPipeServer,
}

impl DaemonListener {
    /// Binds the daemon endpoint at `socket`.
    pub(crate) fn bind(socket: &Path) -> std::io::Result<Self> {
        #[cfg(unix)]
        {
            Ok(Self {
                inner: UnixListener::bind(socket)?,
            })
        }
        #[cfg(windows)]
        {
            let pending = ServerOptions::new()
                .first_pipe_instance(true)
                .create(socket.as_os_str())?;
            Ok(Self {
                name: socket.to_path_buf(),
                pending,
            })
        }
    }

    /// Waits for the next client connection and returns its stream.
    /// Cancel-safe: dropping the future mid-wait loses no connection
    /// (`NamedPipeServer::connect` is cancel-safe; a Unix accept is
    /// not consumed until a client arrives).
    pub(crate) async fn accept(&mut self) -> std::io::Result<ServerStream> {
        #[cfg(unix)]
        {
            Ok(self.inner.accept().await?.0)
        }
        #[cfg(windows)]
        {
            self.pending.connect().await?;
            let next = ServerOptions::new().create(self.name.as_os_str())?;
            Ok(std::mem::replace(&mut self.pending, next))
        }
    }
}
