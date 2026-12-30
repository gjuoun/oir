//! Wire shape of CLI flag overrides (split from proto.rs for the 300-line cap).

use serde::{Deserialize, Serialize};

/// CLI flag overrides applied inside the daemon.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunOverrides {
    #[serde(default)]
    pub profile: Option<String>,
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
    pub interactive: bool,
}

impl RunOverrides {
    /// Captures CLI overrides into the wire shape.
    pub fn from_cli(o: &crate::kernel::config::CliOverrides) -> Self {
        RunOverrides {
            profile: o.profile.clone(),
            model: o.model.clone(),
            session: o.session.clone(),
            continue_last: o.continue_last,
            effort: o.effort.clone(),
            fast: o.fast,
            output_format: o.output_format.clone(),
            interactive: o.interactive,
        }
    }

    /// Restores CLI overrides from the wire shape.
    pub fn to_cli(&self) -> crate::kernel::config::CliOverrides {
        crate::kernel::config::CliOverrides {
            profile: self.profile.clone(),
            model: self.model.clone(),
            session: self.session.clone(),
            continue_last: self.continue_last,
            effort: self.effort.clone(),
            fast: self.fast,
            output_format: self.output_format.clone(),
            interactive: self.interactive,
        }
    }
}
