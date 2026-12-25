//! Per-connection request dispatch for the daemon server.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::{Notify, mpsc};

use crate::client::cli::PromptParts;

use super::proto::{self, ErrorKind, Line, Request, VERSION};
use super::server::append_log;
use super::session::run_session;
use super::shared::Shared;

/// Resolves when the client closes its side of the socket.
async fn wait_disconnect(reader: &mut BufReader<OwnedReadHalf>) {
    let mut buf = [0u8; 64];
    while matches!(reader.read(&mut buf).await, Ok(n) if n > 0) {}
}

async fn send_line(writer: &mut OwnedWriteHalf, line: &Line) -> std::io::Result<()> {
    let encoded = proto::encode_line(line).map_err(std::io::Error::other)?;
    writer.write_all(encoded.as_bytes()).await?;
    writer.write_all(b"\n").await?;
    writer.flush().await
}

/// Handles one client connection: a run request streams session lines, a
/// shutdown request flushes every store, acks, and wakes the daemon loop.
pub(crate) async fn handle_connection(
    stream: UnixStream,
    shutdown: Rc<Notify>,
    log_path: PathBuf,
    shared: Arc<Shared>,
) {
    let (read_half, mut write_half) = stream.into_split();
    // Small buffer (OIR-73): the request line is read once; an 8 KiB
    // BufReader per concurrent session costs measurable peak RSS.
    let mut reader = BufReader::with_capacity(1024, read_half);
    let mut line = String::new();
    match reader.read_line(&mut line).await {
        Ok(0) | Err(_) => return,
        Ok(_) => {}
    }
    let request = match proto::decode_request(line.trim_end()) {
        Ok(request) => request,
        Err(e) => {
            let _ = send_line(
                &mut write_half,
                &Line::Error {
                    kind: ErrorKind::Config,
                    message: format!("invalid request: {e}"),
                },
            )
            .await;
            return;
        }
    };
    drop(line);
    let Request::Run {
        version,
        cwd,
        overrides,
        prompt,
        env,
    } = request
    else {
        shared.flush_stores();
        let _ = send_line(&mut write_half, &Line::Shutdown).await;
        shutdown.notify_one();
        return;
    };
    if version != VERSION {
        let message = format!("daemon version {VERSION} does not match client version {version}");
        append_log(&log_path, &format!("version mismatch: {message}"));
        let _ = send_line(
            &mut write_half,
            &Line::Error {
                kind: ErrorKind::VersionMismatch,
                message,
            },
        )
        .await;
        shutdown.notify_one();
        return;
    }
    let cfg = match shared.config(Path::new(&cwd), &overrides.to_cli(), &env) {
        Ok(cfg) => cfg,
        Err(e) => {
            let _ = send_line(
                &mut write_half,
                &Line::Error {
                    kind: ErrorKind::Config,
                    message: e.to_string(),
                },
            )
            .await;
            return;
        }
    };
    drop(env);
    let prompt = PromptParts {
        prefix: prompt.prefix,
        base: prompt.base,
    };
    let (tx, mut rx) = mpsc::unbounded_channel::<Line>();
    let writer = tokio::task::spawn_local(async move {
        while let Some(line) = rx.recv().await {
            if send_line(&mut write_half, &line).await.is_err() {
                break;
            }
        }
    });
    let mut emit = {
        let tx = tx;
        move |line: Line| {
            let _ = tx.send(line);
        }
    };
    {
        let session = run_session(&cfg, &shared, &prompt, &mut emit);
        tokio::pin!(session);
        let closed = wait_disconnect(&mut reader);
        tokio::pin!(closed);
        tokio::select! {
            () = &mut session => {}
            () = &mut closed => append_log(&log_path, "client disconnected; session aborted"),
        }
    }
    drop(emit);
    let _ = writer.await;
}
