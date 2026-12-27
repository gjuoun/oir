//! Wire shape of CLI flag overrides (split from proto.rs for the 300-line cap).

use serde::{Deserialize, Serialize};

/// CLI flag overrides applied inside the daemon.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunOverrides {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub continue_last: bool,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub fast: bool,
    #[serde(default)]
    pub output_format: Option<String>,
    #[serde(default)]
    pub global_mode: bool,
    #[serde(default)]
    pub new_session: bool,
    #[serde(default)]
    pub interactive: bool,
}

impl RunOverrides {
    /// Captures CLI overrides into the wire shape.
    pub fn from_cli(o: &crate::kernel::config::CliOverrides) -> Self {
        RunOverrides {
            model: o.model.clone(),
            session: o.session.clone(),
            continue_last: o.continue_last,
            effort: o.effort.clone(),
            fast: o.fast,
            output_format: o.output_format.clone(),
            global_mode: o.global_mode,
            new_session: o.new_session,
            interactive: o.interactive,
        }
    }

    /// Restores CLI overrides from the wire shape.
    pub fn to_cli(&self) -> crate::kernel::config::CliOverrides {
        crate::kernel::config::CliOverrides {
            model: self.model.clone(),
            session: self.session.clone(),
            continue_last: self.continue_last,
            effort: self.effort.clone(),
            fast: self.fast,
            output_format: self.output_format.clone(),
            global_mode: self.global_mode,
            new_session: self.new_session,
            interactive: self.interactive,
        }
    }
}
