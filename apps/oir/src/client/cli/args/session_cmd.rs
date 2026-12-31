use super::Cli;
use super::SessionCommand;
use super::types::{missing, unexpected};

impl Cli {
    pub(super) fn apply_session(&mut self, args: &[String]) -> Result<(), super::ParseError> {
        let Some(action) = args.first() else {
            return Err(missing("session command (list|show|steer|queue|stop)"));
        };
        let rest = &args[1..];
        let cmd = match action.as_str() {
            "list" => {
                if let Some(extra) = rest.first() {
                    return Err(unexpected(extra));
                }
                SessionCommand::List
            }
            "show" => SessionCommand::Show {
                id: rest.first().cloned().ok_or_else(|| missing("<ID>"))?,
            },
            "stop" => SessionCommand::Stop {
                id: rest.first().cloned().ok_or_else(|| missing("<ID>"))?,
            },
            "steer" | "queue" => {
                if rest.len() < 2 {
                    return Err(missing("<ID> <TEXT...>"));
                }
                let id = rest[0].clone();
                let text = rest[1..].join(" ");
                if action == "steer" {
                    SessionCommand::Steer { id, text }
                } else {
                    SessionCommand::Queue { id, text }
                }
            }
            other => return Err(unexpected(other)),
        };
        self.command = Some(super::Command::Session(cmd));
        Ok(())
    }
}
