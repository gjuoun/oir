use super::super::args::Cli;
use super::super::prompt::{PromptParts, assemble_prompt_parts};
use super::super::turn::turn_max_tokens;
use super::cfg_for;
use crate::kernel::turn::{self, TurnParams};
use serde_json::Value;
use std::sync::Arc;
#[test]
fn prompt_sent_verbatim_without_command_expansion() {
    let parts = PromptParts {
        prefix: String::new(),
        base: "/foo bar baz".to_owned(),
    };
    let payload = turn::user_event_payload(&parts.joined());
    let value: Value = serde_json::from_str(&payload).expect("payload json");
    assert_eq!(value["text"], "/foo bar baz");
    assert!(value.get("command").is_none(), "{value}");
    let params = TurnParams {
        model: "group/flash".to_owned(),
        media_read: std::collections::BTreeMap::new(),
        max_tokens: 1,
        context_window: 0,
        hooks: Arc::new(Vec::new()),
        system_prompt: None,
        append_system_prompt: None,
        system_prebuilt: None,
        steer: crate::kernel::turn::SteerQueue::default(),
        model_resolver: None,
        session_run: None,
    };
    assert_eq!(params.model, "group/flash");
    // Slash payload is byte-identical to the agent payload.
    let payload = turn::user_event_payload("/nope keep me");
    assert_eq!(payload, crate::kernel::agent::user_payload("/nope keep me"));
    assert_eq!(payload, "{\"text\":\"/nope keep me\"}");
}
#[test]
fn config_bind_turn_params_reads_limits() {
    let __a0 = std::path::PathBuf::from(":memory:");
    let mut cfg = cfg_for(__a0, std::path::PathBuf::from("/tmp/work"), None, false);
    // (case, global max_tokens, model max_tokens, expected)
    let cases: &[(&str, u32, u32, u32)] = &[
        ("default-fallback", 0, 16_384, 16_384),
        ("model-overrides-default", 0, 512, 512),
        ("global-wins-over-model", 1234, 512, 1234),
        ("unset-global-falls-back", 0, 512, 512),
        ("unset-global-default-again", 0, 16_384, 16_384),
    ];
    for (case, global, model, want) in cases {
        cfg.max_tokens = *global;
        let caps = crate::kernel::catalog::ModelCaps {
            max_tokens: *model,
            ..Default::default()
        };
        assert_eq!(turn_max_tokens(&cfg, &caps), *want, "{case}");
    }
}
#[test]
fn prompt_file_assembles_verbatim() {
    let dir = super::temp_dir("commands-wiring-prompt");
    let prompt_path = dir.join("p.txt");
    std::fs::write(&prompt_path, "/foo from file alpha\n").expect("prompt file");
    let cli = Cli::try_parse_from([
        "oir",
        "--prompt-file",
        prompt_path.to_str().expect("utf8 path"),
    ])
    .expect("parse");
    let parts = assemble_prompt_parts(&cli).expect("assemble parts");
    assert_eq!(parts.base, "/foo from file alpha");
    assert_eq!(parts.joined(), "/foo from file alpha");
    let _ = std::fs::remove_dir_all(&dir);
}
