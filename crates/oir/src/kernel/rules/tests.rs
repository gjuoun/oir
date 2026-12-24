use super::*;

mod matching;
mod parse;

pub(super) fn shell_call(cmd: &str) -> Call<'_> {
    Call {
        tool: "bash",
        kind: Kind::Shell,
        subject: cmd,
        cwd: "/w",
        home: "",
    }
}
