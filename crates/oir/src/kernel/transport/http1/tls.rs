//! TLS connection wrapping for the HTTP/1.1 transport (tokio-rustls).

use std::sync::{Arc, OnceLock};

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use super::net::Stream;

static CONFIG: OnceLock<Result<Arc<ClientConfig>, String>> = OnceLock::new();

fn config() -> Result<Arc<ClientConfig>, String> {
    let result = CONFIG.get_or_init(|| {
        let roots = RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        let provider = rustls::crypto::aws_lc_rs::default_provider();
        let config = ClientConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()
            .map_err(|err| err.to_string())?
            .with_root_certificates(roots)
            .with_no_client_auth();
        Ok(Arc::new(config))
    });
    result.as_ref().map(Arc::clone).map_err(Clone::clone)
}

pub(super) fn warm() -> Result<(), String> {
    config().map(|_| ())
}

/// Wrap a connected TCP socket in TLS, authenticating `host` against webpki roots.
pub(super) async fn connect(sock: TcpStream, host: &str) -> Result<Stream, String> {
    let connector = TlsConnector::from(config()?);
    let name = ServerName::try_from(host.to_owned())
        .map_err(|err| format!("invalid TLS server name {host}: {err}"))?;
    let stream = connector
        .connect(name, sock)
        .await
        .map_err(|err| format!("TLS handshake failed: {err}"))?;
    Ok(Box::new(stream))
}
