use super::super::args::{Command, OutputFormat, ServeAction, SessionCommand, help_text};
use super::super::prompt::{assemble_prompt, assemble_prompt_parts, read_prompt_file};
use super::{conflict_err, env_for, parse, parse_err, temp_dir};
use crate::NamedEnum;
use crate::kernel::config;
#[test]
fn cli_parses_positional_prompt_and_flags() {
    let cli = parse(&["oir", "hello", "-m", "acme", "-s", "sess-1", "--fast"]);
    assert_eq!(cli.prompt.as_deref(), Some("hello"));
    assert_eq!(cli.model.as_deref(), Some("acme"));
    assert_eq!(cli.session.as_deref(), Some("sess-1"));
    assert!(cli.fast, "fast flag");
    assert_eq!(cli.command, None);
    let overrides = cli.overrides();
    assert_eq!(overrides.model.as_deref(), Some("acme"));
    assert_eq!(overrides.session.as_deref(), Some("sess-1"));
    assert!(!overrides.continue_last, "no continue override");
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
        let __a = parse_err(&["oir", flag]).contains("unexpected argument");
        assert!(__a, "removed flag {flag}");
    }
}
#[test]
fn cli_db_flag_removed() {
    let text = parse_err(&["oir", "--db", "x.db", "hi"]);
    let __a = text.contains("unexpected argument");
    assert!(__a, "--db error text: {text}");
    let __h1 = text.contains("--db");
    assert!(
        __h1,
        "--db must no longer parse; error names the flag: {text}"
    );
}
#[test]
fn cli_flags_conflicts_and_values() {
    let err = conflict_err(&["oir", "hi", "--prompt-file", "p.txt"]);
    let __a = err.contains("cannot use both a prompt and --prompt-file");
    assert!(__a, "{err}");
    // --effort accepts the five values and rejects others; --fast parses.
    for value in ["low", "medium", "high", "xhigh", "max"] {
        let cli = parse(&["oir", "hi", "--effort", value, "--fast"]);
        assert_eq!(
            cli.effort.expect("effort").as_str(),
            value,
            "effort {value}"
        );
        assert!(cli.fast, "fast with effort {value}");
    }
    let _ = parse_err(&["oir", "hi", "--effort", "bogus"]);
    // --output-format values.
    for (value, want) in [
        ("text", OutputFormat::Text),
        ("json", OutputFormat::Json),
        ("stream-json", OutputFormat::StreamJson),
    ] {
        let cli = parse(&["oir", "hi", "--output-format", value]);
        assert_eq!(cli.output_format, Some(want), "output-format {value}");
    }
    let _ = parse_err(&["oir", "hi", "--output-format", "yaml"]);
}
#[test]
fn cli_overrides_config_effort_fast_format() {
    let cli = parse(&[
        "oir",
        "-p",
        "hi",
        "--effort",
        "max",
        "--fast",
        "--output-format",
        "json",
    ]);
    assert!(super::super::args::validate_cli_conflicts(&cli).is_ok());
    let dir = temp_dir("flags");
    let cfg = config::load_with(&dir, &cli.overrides(), &env_for(&dir)).expect("load config");
    assert_eq!(cfg.effort, "max");
    assert!(cfg.fast, "fast override");
    assert_eq!(cfg.output_format, "json");
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn cli_prompt_file_reads_and_rejects_empty() {
    let dir = temp_dir("prompt6");
    let prompt_path = dir.join("p.txt");
    std::fs::write(&prompt_path, "hello prompt\r\n").expect("prompt file");
    let __h2 = read_prompt_file(&prompt_path).expect("read prompt");
    assert_eq!(__h2, "hello prompt");
    let cli = parse(&[
        "oir",
        "--prompt-file",
        prompt_path.to_str().expect("utf8 path"),
    ]);
    let parts = assemble_prompt_parts(&cli).expect("assemble parts");
    assert_eq!(parts.base, "hello prompt");
    assert_eq!(assemble_prompt(&cli).expect("assemble"), "hello prompt");
    let empty_path = dir.join("empty.txt");
    std::fs::write(&empty_path, "  \n").expect("empty prompt");
    let err = read_prompt_file(&empty_path).unwrap_err();
    assert!(err.contains("is empty"), "{err}");
    let text = parse_err(&["oir", "hi", "--image", "pic.png"]);
    assert!(text.contains("unexpected argument"), "--image: {text}");
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn cli_positional_dash_reads_stdin_placeholder() {
    let cli = parse(&["oir", "-"]);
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
        let cli = parse(&args);
        let __a = &cli.command;
        let __b = &Some(Command::Serve { action: expected });
        assert_eq!(__a, __b, "serve {args:?}");
        assert!(cli.prompt.is_none(), "serve prompt none {args:?}");
        let __a = super::super::args::validate_cli_conflicts(&cli).is_ok();
        assert!(__a, "serve conflicts ok {args:?}");
    }
    let _ = parse_err(&["oir", "serve"]);
    let _ = parse_err(&["oir", "serve", "bogus"]);
    // serve conflicts with --prompt-file
    let err = conflict_err(&["oir", "serve", "status", "--prompt-file", "p.md"]);
    assert!(err.contains("serve cannot be used with a prompt"), "{err}");
}
#[test]
fn cli_session_subcommands_parse() {
    for args in [
        &["oir", "session", "new"][..],
        &["oir", "session", "continue", "s_1"][..],
        &["oir", "session", "steer", "s_1"][..],
        &["oir", "session", "show"][..],
        &["oir", "session"][..],
        &["oir", "session", "bogus"][..],
    ] {
        let _ = parse_err(args);
    }
    // (case, args, expected command)
    let show = |id: &str| Command::Session(SessionCommand::Show { id: id.to_owned() });
    let stop = |id: &str| Command::Session(SessionCommand::Stop { id: id.to_owned() });
    let steer = |id: &str, text: &str| {
        Command::Session(SessionCommand::Steer {
            id: id.to_owned(),
            text: text.to_owned(),
        })
    };
    let queue = |id: &str, text: &str| {
        Command::Session(SessionCommand::Queue {
            id: id.to_owned(),
            text: text.to_owned(),
        })
    };
    let __t2 = Command::Session(SessionCommand::List);
    let __t1 = &["oir", "session", "steer", "s_1", "focus", "here"];
    let __t0 = &["oir", "session", "queue", "s_1", "later"];
    let cases: &[(&str, &[&str], Command)] = &[
        ("list", &["oir", "session", "list"], __t2),
        ("show", &["oir", "session", "show", "s_1"], show("s_1")),
        ("stop", &["oir", "session", "stop", "s_1"], stop("s_1")),
        ("steer", __t1, steer("s_1", "focus here")),
        ("queue", __t0, queue("s_1", "later")),
    ];
    for (case, args, expected) in cases {
        assert_eq!(parse(args).command, Some(expected.clone()), "{case}");
    }
}
#[test]
fn cli_init_parses_rejects_extras_and_conflicts() {
    let cli = parse(&["oir", "init"]);
    assert_eq!(cli.command, Some(Command::Init));
    let _ = parse_err(&["oir", "init", "extra"]);
    let err = conflict_err(&["oir", "--prompt-file", "p.txt", "init"]);
    assert!(err.contains("cannot be used with --prompt-file"), "{err}");
    let __a = help_text().contains("oir init");
    assert!(__a, "help lists init: {}", help_text());
    assert!(!help_text().contains("setup"), "help omits setup");
    // `setup` is no longer a subcommand: it parses as a plain prompt.
    let cli = parse(&["oir", "-p", "setup"]);
    assert_eq!(cli.command, None);
    assert_eq!(cli.prompt.as_deref(), Some("setup"));
}
#[test]
fn cli_defaults_to_interactive_and_print_flag_parses() {
    // Default (no -p) is interactive; -p/--print parses as one-shot.
    let cli = parse(&["oir"]);
    assert!(!cli.print, "bare oir is interactive");
    assert!(!cli.continue_last, "bare oir does not continue");
    let cli = parse(&["oir", "-p", "hi"]);
    assert!(cli.print, "short print");
    assert_eq!(cli.prompt.as_deref(), Some("hi"));
    let cli = parse(&["oir", "hi", "--print", "--model", "m"]);
    assert!(cli.print, "long print");
    assert!(super::super::args::validate_cli_conflicts(&cli).is_ok());
    // Non-text output formats require --print.
    let err = conflict_err(&["oir", "hi", "--output-format", "json"]);
    assert!(err.contains("--output-format"), "{err}");
    assert!(err.contains("--print"), "{err}");
    let cli = parse(&["oir", "hi", "-p", "--output-format", "json"]);
    assert!(super::super::args::validate_cli_conflicts(&cli).is_ok());
    let cli = parse(&["oir", "hi", "--output-format", "text"]);
    assert!(super::super::args::validate_cli_conflicts(&cli).is_ok());
    for args in [
        &["oir", "-p", "init"][..],
        &["oir", "-p", "serve", "status"][..],
        &["oir", "-p", "session", "list"][..],
    ] {
        let err = conflict_err(args);
        assert!(err.contains("--print"), "{args:?}: {err}");
    }
    // Removed flags are unexpected arguments.
    for flag in ["-i", "--interactive", "-g", "--global", "--new"] {
        let __a = parse_err(&["oir", flag]).contains("unexpected argument");
        assert!(__a, "removed flag {flag}");
    }
}
