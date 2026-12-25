use std::sync::Arc;

use serde_json::Value;

use super::super::args::Cli;
use super::super::prompt::{PromptParts, assemble_prompt_parts, select_turn_model};
use super::super::turn::limit_params;
use super::cfg_for;
use crate::kernel::turn::{self, TurnParams};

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
        max_steps: 1,
        max_tokens: 1,
        context_window: 0,
        hooks: Arc::new(Vec::new()),
        system_prompt: None,
        append_system_prompt: None,
    };
    assert_eq!(params.model, "group/flash");
}

#[test]
fn config_bind_turn_params_reads_limits() {
    let mut cfg = cfg_for(
        std::path::PathBuf::from(":memory:"),
        std::path::PathBuf::from("/tmp/work"),
        None,
        false,
    );
    let default_caps = crate::kernel::catalog::ModelCaps::default();
    assert_eq!(limit_params(&cfg, &default_caps), (200, 16_384));

    // Model maxTokens overrides the default when global max_tokens is unset.
    let mut model_caps = default_caps.clone();
    model_caps.max_tokens = 512;
    assert_eq!(limit_params(&cfg, &model_caps), (200, 512));

    // Explicit global max_tokens wins over the model maxTokens.
    cfg.max_steps = 1;
    cfg.max_tokens = 1234;
    assert_eq!(limit_params(&cfg, &model_caps), (1, 1234));

    // Unset global max_tokens falls back to the model maxTokens again.
    cfg.max_tokens = 0;
    assert_eq!(limit_params(&cfg, &model_caps), (1, 512));
    assert_eq!(limit_params(&cfg, &default_caps), (1, 16_384));
}

#[test]
fn slash_prompt_payload_is_byte_identical() {
    let payload = turn::user_event_payload("/nope keep me");
    assert_eq!(payload, crate::kernel::agent::user_payload("/nope keep me"));
    assert_eq!(payload, "{\"text\":\"/nope keep me\"}");
}

#[test]
fn select_turn_model_returns_configured_model() {
    let mut cfg = cfg_for(
        std::path::PathBuf::from(":memory:"),
        std::path::PathBuf::from("/tmp/work"),
        None,
        false,
    );
    let (model, warning) = select_turn_model(&cfg);
    assert_eq!(model, None);
    assert_eq!(warning, None);
    cfg.model = Some("group/flash".to_owned());
    let (model, warning) = select_turn_model(&cfg);
    assert_eq!(model.as_deref(), Some("group/flash"));
    assert_eq!(warning, None);
}

#[test]
fn prompt_file_assembles_verbatim_with_attachments() {
    let dir =
        std::env::temp_dir().join(format!("oir-commands-wiring-prompt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let prompt_path = dir.join("p.txt");
    let notes_path = dir.join("notes.txt");
    std::fs::write(&prompt_path, "/foo from file alpha\n").expect("prompt file");
    std::fs::write(&notes_path, "NOTES-42\n").expect("notes file");

    let cli = Cli::try_parse_from([
        "oir",
        "--prompt-file",
        prompt_path.to_str().expect("utf8 path"),
        "--file",
        notes_path.to_str().expect("utf8 path"),
    ])
    .expect("parse");
    let parts = assemble_prompt_parts(&cli).expect("assemble parts");
    assert_eq!(parts.base, "/foo from file alpha");

    let joined = parts.joined();
    assert!(joined.contains("/foo from file alpha"), "{joined}");
    assert!(joined.contains("NOTES-42"), "{joined}");

    let _ = std::fs::remove_dir_all(&dir);
}
