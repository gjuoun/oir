use super::Cli;
use super::types::{Command, ServeAction, SessionCommand, missing, unexpected};

impl Cli {
    pub(super) fn apply_positionals(&mut self, pos: &[String]) -> super::PResult<()> {
        if pos.is_empty() {
            return Ok(());
        }
        match pos[0].as_str() {
            "init" => {
                if pos.len() > 1 {
                    return Err(unexpected(&pos[1]));
                }
                self.command = Some(Command::Init);
                Ok(())
            }
            "ui" => {
                if pos.len() > 1 {
                    return Err(unexpected(&pos[1]));
                }
                self.command = Some(Command::Ui);
                Ok(())
            }
            "peers" => {
                if pos.len() > 1 {
                    return Err(unexpected(&pos[1]));
                }
                self.command = Some(Command::Peers);
                Ok(())
            }
            "models" => {
                if pos.len() > 1 {
                    return Err(unexpected(&pos[1]));
                }
                self.command = Some(Command::Models);
                Ok(())
            }
            "serve" => {
                if pos.len() < 2 {
                    return Err(missing("serve action (start|stop|restart|status|list)"));
                }
                if pos.len() > 2 {
                    return Err(unexpected(&pos[2]));
                }
                let action = match pos[1].as_str() {
                    "start" => ServeAction::Start,
                    "stop" => ServeAction::Stop,
                    "restart" => ServeAction::Restart,
                    "status" => ServeAction::Status,
                    "list" => ServeAction::List,
                    other => return Err(unexpected(other)),
                };
                self.command = Some(Command::Serve { action });
                Ok(())
            }
            "session" => self.apply_session(&pos[1..]),
            _ => {
                self.prompt = Some(pos.join(" "));
                Ok(())
            }
        }
    }

    fn apply_session(&mut self, args: &[String]) -> super::PResult<()> {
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
        self.command = Some(Command::Session(cmd));
        Ok(())
    }
}
