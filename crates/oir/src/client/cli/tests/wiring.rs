use clap::Parser as _;
use serde_json::Value;

use super::super::args::Cli;
use super::super::prompt::{
    PromptParts, assemble_prompt_parts, prepare_command_prompt, select_turn_model,
};
use super::super::turn::{check_image_input, limit_params};
use super::{cfg_for, commands_wiring_foo_set};
use crate::kernel::turn::{self, TurnParams};

#[test]
fn commands_wiring_expand_records_command_in_payload() {
    let set = commands_wiring_foo_set("group/pinned");
    let parts = PromptParts {
        prefix: String::new(),
        base: "/foo bar baz".to_owned(),
        image_count: 0,
    };
    let prepared = prepare_command_prompt(&set, &parts);
    assert_eq!(prepared.text, "EXPANDED [bar baz] bar");
    assert_eq!(prepared.command.as_deref(), Some("/foo bar baz"));
    let payload = turn::user_event_payload(&prepared.text, prepared.command.as_deref());
    let value: Value = serde_json::from_str(&payload).expect("payload json");
    assert_eq!(value["text"], "EXPANDED [bar baz] bar");
    assert_eq!(value["command"], "/foo bar baz");
    let params = TurnParams {
        model: "group/flash".to_owned(),
        max_steps: 1,
        max_tokens: 1,
        compact_threshold: 0,
        context_window: 0,
        hooks: Vec::new(),
        system_prompt: None,
        command: prepared.command.clone(),
    };
    assert_eq!(params.command.as_deref(), Some("/foo bar baz"));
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
fn config_bind_image_input() {
    use crate::kernel::catalog::{InputModality, ModelCaps};

    let text_only = ModelCaps::default();
    let err = check_image_input("group/flash", &text_only, 1).unwrap_err();
    assert!(
        err.contains("does not accept image input"),
        "text model error: {err}"
    );
    assert!(err.contains("models.group/flash.input"), "{err}");

    let vision = ModelCaps {
        input: vec![InputModality::Text, InputModality::Image],
        ..ModelCaps::default()
    };
    assert!(check_image_input("vision", &vision, 1).is_ok());

    // No --image attachment: text-only models are unaffected.
    assert!(check_image_input("group/flash", &text_only, 0).is_ok());
}

#[test]
fn commands_wiring_no_expansion_keeps_payload_byte_identical() {
    let set = commands_wiring_foo_set("group/pinned");
    let parts = PromptParts {
        prefix: String::new(),
        base: "/nope keep me".to_owned(),
        image_count: 0,
    };
    let prepared = prepare_command_prompt(&set, &parts);
    assert_eq!(prepared.text, "/nope keep me");
    assert_eq!(prepared.command, None);
    let payload = turn::user_event_payload(&prepared.text, prepared.command.as_deref());
    assert_eq!(payload, crate::kernel::agent::user_payload("/nope keep me"));
    assert_eq!(payload, "{\"text\":\"/nope keep me\"}");
}

#[test]
fn commands_wiring_model_pin_and_fallback() {
    let mut cfg = cfg_for(
        std::path::PathBuf::from(":memory:"),
        std::path::PathBuf::from("/tmp/work"),
        None,
        false,
    );
    cfg.model = Some("group/flash".to_owned());
    cfg.models.insert(
        "group/pinned".to_owned(),
        crate::kernel::config::ModelConfig {
            provider: "magpie".to_owned(),
            caps: crate::kernel::catalog::ModelCaps::default(),
        },
    );
    let (model, warning) = select_turn_model(&cfg, Some("group/pinned"));
    assert_eq!(model.as_deref(), Some("group/pinned"));
    assert_eq!(warning, None);

    let (model, warning) = select_turn_model(&cfg, Some("not-a-model"));
    assert_eq!(model.as_deref(), Some("group/flash"));
    assert_eq!(
        warning.as_deref(),
        Some("oir: command model not-a-model not found")
    );

    let (model, warning) = select_turn_model(&cfg, None);
    assert_eq!(model.as_deref(), Some("group/flash"));
    assert_eq!(warning, None);

    let (model, warning) = select_turn_model(&cfg, Some(""));
    assert_eq!(model.as_deref(), Some("group/flash"));
    assert_eq!(warning, None);

    cfg.model = None;
    let (model, _) = select_turn_model(&cfg, None);
    assert_eq!(model, None);
}

#[test]
fn commands_wiring_prompt_file_expands_through_same_call() {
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

    let set = commands_wiring_foo_set("");
    let prepared = prepare_command_prompt(&set, &parts);
    assert!(
        prepared.text.contains("EXPANDED [from file alpha] from"),
        "{}",
        prepared.text
    );
    assert!(prepared.text.contains("NOTES-42"), "{}", prepared.text);
    assert_eq!(prepared.command.as_deref(), Some("/foo from file alpha"));

    let _ = std::fs::remove_dir_all(&dir);
}
