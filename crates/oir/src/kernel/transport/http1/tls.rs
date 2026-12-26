//! TLS layer for the HTTP/1.1 client: rustls with the ring provider and the
//! embedded webpki root store (no platform verifier, no OS trust store).

use std::sync::{Arc, OnceLock};

use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use super::net::Stream;

static CONNECTOR: OnceLock<Result<TlsConnector, String>> = OnceLock::new();

fn connector() -> Result<&'static TlsConnector, String> {
    CONNECTOR
        .get_or_init(|| {
            // ring is the deliberate provider (smaller binary, OIR-103); rustls
            // deprecates it only for lacking post-quantum algorithms.
            #[allow(deprecated)]
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let roots =
                rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            let config = rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(|e| e.to_string())?
                .with_root_certificates(roots)
                .with_no_client_auth();
            Ok(TlsConnector::from(Arc::new(config)))
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// Build the shared TLS client config once (daemon startup warm-up).
pub(super) fn warm() -> Result<(), String> {
    connector().map(|_| ())
}

/// Run the TLS handshake over an established TCP socket.
pub(super) async fn connect(sock: TcpStream, host: &str) -> Result<Box<dyn Stream>, String> {
    let connector = connector()?;
    let name = rustls::pki_types::ServerName::try_from(host.to_owned())
        .map_err(|e| format!("invalid dns name: {e}"))?;
    let stream = connector
        .connect(name, sock)
        .await
        .map_err(|e| e.to_string())?;
    Ok(Box::new(stream))
}
