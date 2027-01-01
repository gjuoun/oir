//! Wire shape of CLI flag overrides (split from proto.rs for the 300-line cap).
//! `RunOverrides` is exactly `CliOverrides` (serde-derived there): one
//! field list, no duplicate struct or hand-written converters.

use crate::kernel::config::CliOverrides;

/// CLI flag overrides applied inside the daemon.
pub type RunOverrides = CliOverrides;

impl CliOverrides {
    /// Captures CLI overrides into the wire shape (identity: same type).
    pub fn from_cli(o: &CliOverrides) -> Self {
        o.clone()
    }

    /// Restores CLI overrides from the wire shape (identity: same type).
    #[must_use]
    pub fn to_cli(&self) -> CliOverrides {
        self.clone()
    }
}
