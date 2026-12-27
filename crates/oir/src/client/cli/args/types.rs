#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OutputFormat {
    #[default]
    Text,
    Json,
    StreamJson,
}

impl OutputFormat {
    const NAMES: [&'static str; 3] = ["text", "json", "stream-json"];

    pub fn as_str(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    pub fn parse(s: &str) -> Option<OutputFormat> {
        Self::NAMES
            .iter()
            .position(|name| *name == s)
            .map(|i| [Self::Text, Self::Json, Self::StreamJson][i])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effort {
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

impl Effort {
    const NAMES: [&'static str; 5] = ["low", "medium", "high", "xhigh", "max"];

    pub fn as_str(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    pub fn parse(s: &str) -> Option<Effort> {
        Self::NAMES
            .iter()
            .position(|name| *name == s)
            .map(|i| [Self::Low, Self::Medium, Self::High, Self::XHigh, Self::Max][i])
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Non-interactive: generate a default config template (`oir init`).
    Init,
    /// Interactive first-provider setup for humans (`oir setup`).
    Setup,
    /// Control the local daemon (start, stop, restart, status)
    Serve { action: ServeAction },
    /// Session lifecycle and control subcommands.
    Session(SessionCommand),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionCommand {
    New,
    Continue { id: Option<String> },
    List,
    Show { id: String },
    Steer { id: String, text: String },
    Queue { id: String, text: String },
    Stop { id: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServeAction {
    Start,
    Stop,
    Restart,
    Status,
}
