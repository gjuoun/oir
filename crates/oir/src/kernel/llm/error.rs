use std::fmt;

use super::LlmError;
use crate::kernel::catalog::CatalogError;
use crate::kernel::secrets::SecretError;
use crate::kernel::transport::TransportError;
use crate::kernel::wire::WireError;

impl fmt::Display for LlmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LlmError::Catalog(e) => write!(f, "{e}"),
            LlmError::Secret(e) => write!(f, "{e}"),
            LlmError::MissingCredential(name) => {
                write!(f, "missing credential for secret {name}")
            }
            LlmError::Transport(e) => write!(f, "{e}"),
            LlmError::Wire(e) => write!(f, "{e}"),
            LlmError::Cancelled => f.write_str("cancelled"),
            LlmError::Provider { message, .. } => f.write_str(message),
        }
    }
}

impl std::error::Error for LlmError {}

impl From<CatalogError> for LlmError {
    fn from(e: CatalogError) -> Self {
        LlmError::Catalog(e)
    }
}

impl From<SecretError> for LlmError {
    fn from(e: SecretError) -> Self {
        LlmError::Secret(e)
    }
}

impl From<TransportError> for LlmError {
    fn from(e: TransportError) -> Self {
        LlmError::Transport(e)
    }
}

impl From<WireError> for LlmError {
    fn from(e: WireError) -> Self {
        LlmError::Wire(e)
    }
}
