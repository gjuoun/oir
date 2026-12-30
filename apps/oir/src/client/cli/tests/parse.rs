use super::super::args::{
    Cli, Command, OutputFormat, ServeAction, SessionCommand, validate_cli_conflicts,
};
use super::super::prompt::{assemble_prompt, assemble_prompt_parts, read_prompt_file};
use crate::kernel::config;

#[test]
fn cli_parses_positional_prompt_and_flags() {
    let cli =
        Cli::try_parse_from(["oir", "hello", "-m", "acme", "-s", "sess-1", "--fast"]).unwrap();
    assert_eq!(cli.prompt.as_deref(), Some("hello"));
    assert_eq!(cli.model.as_deref(), Some("acme"));
    assert_eq!(cli.session.as_deref(), Some("sess-1"));
    assert!(cli.fast);
    assert_eq!(cli.command, None);
    let overrides = cli.overrides();
    assert_eq!(overrides.model.as_deref(), Some("acme"));
    assert_eq!(overrides.session.as_deref(), Some("sess-1"));
    assert!(!overrides.continue_last);

    // Removed flags are unexpected arguments.
    for flag in [
        "-g",
        "--global",
        "--new",
        "-i",
        "--interactive",
        "--file",
        "--no-save",
        "--yolo",
        "--read-only",
        "--yes",
        "-y",
    ] {
        assert!(
            Cli::try_parse_from(["oir", flag]).is_err(),
            "removed flag {flag}"
        );
    }
}

#[test]
fn cli_db_flag_removed() {
    let err =
        Cli::try_parse_from(["oir", "--db", "x.db", "hi"]).expect_err("--db must no longer parse");
    let text = err.to_string();
    assert!(
        text.contains("unexpected argument"),
        "--db error text: {text}"
    );
    assert!(text.contains("--db"), "--db error names the flag: {text}");
}

#[test]
fn cli_flags_conflicts_and_values() {
    let cli = Cli::try_parse_from(["oir", "hi", "--prompt-file", "p.txt"]).unwrap();
    let err = validate_cli_conflicts(&cli).unwrap_err();
    assert!(
        err.contains("cannot use both a prompt and --prompt-file"),
        "{err}"
    );

    // --effort accepts the five values and rejects others; --fast parses.
    for value in ["low", "medium", "high", "xhigh", "max"] {
        let cli =
            Cli::try_parse_from(["oir", "hi", "--effort", value, "--fast"]).expect("effort value");
        assert_eq!(cli.effort.expect("effort").as_str(), value);
        assert!(cli.fast);
    }
    assert!(Cli::try_parse_from(["oir", "hi", "--effort", "bogus"]).is_err());

    // --output-format values.
    for (value, want) in [
        ("text", OutputFormat::Text),
        ("json", OutputFormat::Json),
        ("stream-json", OutputFormat::StreamJson),
    ] {
        let cli = Cli::try_parse_from(["oir", "hi", "--output-format", value])
            .expect("output-format value");
        assert_eq!(cli.output_format, Some(want));
    }
    assert!(Cli::try_parse_from(["oir", "hi", "--output-format", "yaml"]).is_err());
}

#[test]
fn cli_overrides_config_effort_fast_format() {
    let cli = Cli::try_parse_from([
        "oir",
        "-p",
        "hi",
        "--effort",
        "max",
        "--fast",
        "--output-format",
        "json",
    ])
    .unwrap();
    validate_cli_conflicts(&cli).unwrap();
    let dir = std::env::temp_dir().join(format!("oir-cli-flags-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    // Explicit temp HOME: never resolve config from the real env (OIR-191 rework).
    let env = std::collections::BTreeMap::from([("HOME".to_string(), dir.display().to_string())]);
    let cfg = config::load_with(&dir, &cli.overrides(), &env).expect("load config");
    assert_eq!(cfg.effort, "max");
    assert!(cfg.fast);
    assert_eq!(cfg.output_format, "json");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cli_prompt_file_reads_and_rejects_empty() {
    let dir = std::env::temp_dir().join(format!("oir-cli-prompt6-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let prompt_path = dir.join("p.txt");
    std::fs::write(&prompt_path, "hello prompt\r\n").expect("prompt file");
    assert_eq!(
        read_prompt_file(&prompt_path).expect("read prompt"),
        "hello prompt"
    );
    let cli = Cli::try_parse_from([
        "oir",
        "--prompt-file",
        prompt_path.to_str().expect("utf8 path"),
    ])
    .expect("parse");
    let parts = assemble_prompt_parts(&cli).expect("assemble parts");
    assert_eq!(parts.base, "hello prompt");
    assert_eq!(assemble_prompt(&cli).expect("assemble"), "hello prompt");

    let empty_path = dir.join("empty.txt");
    std::fs::write(&empty_path, "  \n").expect("empty prompt");
    let err = read_prompt_file(&empty_path).unwrap_err();
    assert!(err.contains("is empty"), "{err}");

    let err = Cli::try_parse_from(["oir", "hi", "--image", "pic.png"])
        .expect_err("--image must be an unexpected argument");
    assert!(err.to_string().contains("unexpected argument"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cli_positional_dash_reads_stdin_placeholder() {
    let cli = Cli::try_parse_from(["oir", "-"]).expect("parse dash");
    assert_eq!(cli.prompt.as_deref(), Some("-"));
}

#[test]
fn cli_serve_actions_parse() {
    for (args, expected) in [
        (["oir", "serve", "start"], ServeAction::Start),
        (["oir", "serve", "stop"], ServeAction::Stop),
        (["oir", "serve", "restart"], ServeAction::Restart),
        (["oir", "serve", "status"], ServeAction::Status),
        (["oir", "serve", "list"], ServeAction::List),
    ] {
        let cli = Cli::try_parse_from(args).unwrap();
        assert_eq!(cli.command, Some(Command::Serve { action: expected }));
        assert!(cli.prompt.is_none());
        assert!(validate_cli_conflicts(&cli).is_ok());
    }
    assert!(Cli::try_parse_from(["oir", "serve"]).is_err());
    assert!(Cli::try_parse_from(["oir", "serve", "bogus"]).is_err());
}

#[test]
fn cli_serve_conflicts_with_prompt_file() {
    let cli = Cli::try_parse_from(["oir", "serve", "status", "--prompt-file", "p.md"]).unwrap();
    let err = validate_cli_conflicts(&cli).unwrap_err();
    assert!(err.contains("serve cannot be used with a prompt"), "{err}");
}

#[test]
fn cli_session_subcommands_parse() {
    assert!(
        Cli::try_parse_from(["oir", "session", "new"]).is_err(),
        "session new is removed"
    );
    assert!(
        Cli::try_parse_from(["oir", "session", "continue", "s_1"]).is_err(),
        "session continue is removed"
    );

    assert_eq!(
        Cli::try_parse_from(["oir", "session", "list"])
            .unwrap()
            .command,
        Some(Command::Session(SessionCommand::List))
    );
    assert_eq!(
        Cli::try_parse_from(["oir", "session", "show", "s_1"])
            .unwrap()
            .command,
        Some(Command::Session(SessionCommand::Show {
            id: "s_1".to_owned()
        }))
    );
    assert_eq!(
        Cli::try_parse_from(["oir", "session", "stop", "s_1"])
            .unwrap()
            .command,
        Some(Command::Session(SessionCommand::Stop {
            id: "s_1".to_owned()
        }))
    );
    assert_eq!(
        Cli::try_parse_from(["oir", "session", "steer", "s_1", "focus", "here"])
            .unwrap()
            .command,
        Some(Command::Session(SessionCommand::Steer {
            id: "s_1".to_owned(),
            text: "focus here".to_owned()
        }))
    );
    assert_eq!(
        Cli::try_parse_from(["oir", "session", "queue", "s_1", "later"])
            .unwrap()
            .command,
        Some(Command::Session(SessionCommand::Queue {
            id: "s_1".to_owned(),
            text: "later".to_owned()
        }))
    );
    assert!(Cli::try_parse_from(["oir", "session", "steer", "s_1"]).is_err());
    assert!(Cli::try_parse_from(["oir", "session", "show"]).is_err());
    assert!(Cli::try_parse_from(["oir", "session"]).is_err());
    assert!(Cli::try_parse_from(["oir", "session", "bogus"]).is_err());
}

#[test]
fn cli_init_parses_rejects_extras_and_conflicts() {
    use super::super::args::help_text;
    let cli = Cli::try_parse_from(["oir", "init"]).unwrap();
    assert_eq!(cli.command, Some(Command::Init));
    assert!(
        Cli::try_parse_from(["oir", "init", "extra"]).is_err(),
        "init takes no extra positionals"
    );
    let cli = Cli::try_parse_from(["oir", "--prompt-file", "p.txt", "init"]).unwrap();
    let err = validate_cli_conflicts(&cli).unwrap_err();
    assert!(err.contains("cannot be used with --prompt-file"), "{err}");
    assert!(
        help_text().contains("oir init"),
        "help lists init: {}",
        help_text()
    );
    assert!(!help_text().contains("setup"), "help omits setup");
    // `setup` is no longer a subcommand: it parses as a plain prompt.
    let cli = Cli::try_parse_from(["oir", "-p", "setup"]).unwrap();
    assert_eq!(cli.command, None);
    assert_eq!(cli.prompt.as_deref(), Some("setup"));
}

#[test]
fn cli_defaults_to_interactive_and_print_flag_parses() {
    // Default (no -p) is interactive; -p/--print parses as one-shot.
    let cli = Cli::try_parse_from(["oir"]).expect("bare oir is interactive");
    assert!(!cli.print);
    assert!(!cli.continue_last);
    let cli = Cli::try_parse_from(["oir", "-p", "hi"]).expect("short print");
    assert!(cli.print);
    assert_eq!(cli.prompt.as_deref(), Some("hi"));
    let cli = Cli::try_parse_from(["oir", "hi", "--print", "--model", "m"]).expect("long print");
    assert!(cli.print);
    assert!(validate_cli_conflicts(&cli).is_ok());
    // Non-text output formats require --print.
    let cli = Cli::try_parse_from(["oir", "hi", "--output-format", "json"]).unwrap();
    let err = validate_cli_conflicts(&cli).unwrap_err();
    assert!(err.contains("--output-format"), "{err}");
    assert!(err.contains("--print"), "{err}");
    let cli = Cli::try_parse_from(["oir", "hi", "-p", "--output-format", "json"]).unwrap();
    assert!(validate_cli_conflicts(&cli).is_ok());
    let cli = Cli::try_parse_from(["oir", "hi", "--output-format", "text"]).unwrap();
    assert!(validate_cli_conflicts(&cli).is_ok());
    for args in [
        vec!["oir", "-p", "init"],
        vec!["oir", "-p", "serve", "status"],
        vec!["oir", "-p", "session", "list"],
    ] {
        let cli = Cli::try_parse_from(args).unwrap();
        let err = validate_cli_conflicts(&cli).unwrap_err();
        assert!(err.contains("--print"), "{err}");
    }
    // Removed flags are unexpected arguments.
    for flag in ["-i", "--interactive", "-g", "--global", "--new"] {
        assert!(
            Cli::try_parse_from(["oir", flag]).is_err(),
            "removed flag {flag}"
        );
    }
}
