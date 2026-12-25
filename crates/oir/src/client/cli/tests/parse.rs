use clap::Parser as _;
use std::path::PathBuf;

use super::super::args::{Cli, Command, OutputFormat, ServeAction, validate_cli_conflicts};
use super::super::prompt::{assemble_prompt, assemble_prompt_parts, read_prompt_file};
use crate::kernel::config;
use crate::kernel::types::PermissionMode;

#[test]
fn cli_parses_flags() {
    let cli = Cli::try_parse_from([
        "oir", "-p", "hello", "-m", "magpie", "-s", "sess-1", "-c", "-y",
    ])
    .unwrap();
    assert_eq!(cli.prompt.as_deref(), Some("hello"));
    assert_eq!(cli.model.as_deref(), Some("magpie"));
    assert_eq!(cli.session.as_deref(), Some("sess-1"));
    assert!(cli.continue_last);
    assert!(cli.yes);
    assert!(!cli.yolo);
    assert!(!cli.read_only);
    let overrides = cli.overrides();
    assert_eq!(overrides.mode, Some(PermissionMode::Auto));
    assert_eq!(overrides.model.as_deref(), Some("magpie"));
    assert_eq!(overrides.session.as_deref(), Some("sess-1"));
    assert!(overrides.continue_last);

    // Permission-mode flags map to their modes.
    let yolo = Cli::try_parse_from(["oir", "--yolo"]).unwrap();
    assert_eq!(yolo.overrides().mode, Some(PermissionMode::Yolo));
    let ro = Cli::try_parse_from(["oir", "--read-only"]).unwrap();
    assert_eq!(ro.overrides().mode, Some(PermissionMode::ReadOnly));

    // The three mode flags are mutually exclusive.
    for args in [
        ["oir", "--read-only", "--yes"],
        ["oir", "--yolo", "--yes"],
        ["oir", "--yolo", "--read-only"],
    ] {
        assert!(
            Cli::try_parse_from(args).is_err(),
            "expected conflict for {args:?}"
        );
    }
}

#[test]
fn cli_db_flag_removed() {
    let err = Cli::try_parse_from(["oir", "--db", "x.db", "-p", "hi"])
        .expect_err("--db must no longer parse");
    let text = err.to_string();
    assert!(
        text.contains("unexpected argument"),
        "--db error text: {text}"
    );
    assert!(text.contains("--db"), "--db error names the flag: {text}");
}

#[test]
fn cli_flags_conflicts_and_values() {
    // --prompt-file conflicts with -p (oi phrasing).
    let cli = Cli::try_parse_from(["oir", "-p", "hi", "--prompt-file", "p.txt"]).unwrap();
    let err = validate_cli_conflicts(&cli).unwrap_err();
    assert!(
        err.contains("cannot use both -p and --prompt-file"),
        "{err}"
    );

    // --no-save conflicts with -c / -s (oi phrasing).
    for (args, needle) in [
        (
            vec!["oir", "--no-save", "-c"],
            "--no-save cannot be used with --continue",
        ),
        (
            vec!["oir", "--no-save", "-s", "s1"],
            "--no-save cannot be used with --session",
        ),
    ] {
        let cli = Cli::try_parse_from(args.clone()).unwrap();
        let err = validate_cli_conflicts(&cli).unwrap_err();
        assert!(err.contains(needle), "{args:?}: {err}");
    }

    // --prompt-file with a positional argument is rejected by clap.
    assert!(
        Cli::try_parse_from(["oir", "--prompt-file", "p.txt", "extra"]).is_err(),
        "positional with --prompt-file must be rejected"
    );

    // --file accumulates in order.
    let cli =
        Cli::try_parse_from(["oir", "-p", "hi", "--file", "a.txt", "--file", "b.txt"]).unwrap();
    assert_eq!(cli.file, [PathBuf::from("a.txt"), PathBuf::from("b.txt")]);

    // --effort accepts the five values and rejects others; --fast parses.
    for value in ["low", "medium", "high", "xhigh", "max"] {
        let cli = Cli::try_parse_from(["oir", "-p", "hi", "--effort", value, "--fast"])
            .expect("effort value");
        assert_eq!(cli.effort.expect("effort").as_str(), value);
        assert!(cli.fast);
    }
    assert!(Cli::try_parse_from(["oir", "-p", "hi", "--effort", "bogus"]).is_err());

    // --output-format values.
    for (value, want) in [
        ("text", OutputFormat::Text),
        ("json", OutputFormat::Json),
        ("stream-json", OutputFormat::StreamJson),
    ] {
        let cli = Cli::try_parse_from(["oir", "-p", "hi", "--output-format", value])
            .expect("output-format value");
        assert_eq!(cli.output_format, Some(want));
    }
    assert!(Cli::try_parse_from(["oir", "-p", "hi", "--output-format", "yaml"]).is_err());
}

#[test]
fn cli_no_save_config_is_memory() {
    let cli = Cli::try_parse_from([
        "oir",
        "-p",
        "hi",
        "--no-save",
        "--effort",
        "max",
        "--fast",
        "--output-format",
        "json",
    ])
    .unwrap();
    validate_cli_conflicts(&cli).unwrap();
    let dir = std::env::temp_dir().join(format!("oir-cli-nosave-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let cfg = config::load(&dir, &cli.overrides()).expect("load config");
    assert!(cfg.no_save);
    assert_eq!(cfg.db, PathBuf::from(":memory:"));
    assert_eq!(cfg.effort, "max");
    assert!(cfg.fast);
    assert_eq!(cfg.output_format, "json");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cli_prompt_file_and_attachments() {
    let dir = std::env::temp_dir().join(format!("oir-cli-prompt6-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let prompt_path = dir.join("p.txt");
    let notes_path = dir.join("notes.txt");
    std::fs::write(&prompt_path, "hello prompt\r\n").expect("prompt file");
    std::fs::write(&notes_path, "NOTES-1\n").expect("notes file");

    assert_eq!(
        read_prompt_file(&prompt_path).expect("read prompt"),
        "hello prompt"
    );

    let cli = Cli::try_parse_from([
        "oir",
        "--prompt-file",
        prompt_path.to_str().expect("utf8 path"),
        "--file",
        notes_path.to_str().expect("utf8 path"),
    ])
    .expect("parse");
    let parts = assemble_prompt_parts(&cli).expect("assemble parts");
    assert!(
        parts.prefix.starts_with("<attached file path="),
        "{}",
        parts.prefix
    );
    let assembled = assemble_prompt(&cli).expect("assemble");
    assert!(assembled.contains("NOTES-1"), "{assembled}");
    assert!(
        assembled.contains(&format!(
            "<attached file path=\"{}\">",
            notes_path.display()
        )),
        "{assembled}"
    );
    assert!(assembled.ends_with("hello prompt"), "{assembled}");

    // Empty prompt file is an error naming the file.
    let empty_path = dir.join("empty.txt");
    std::fs::write(&empty_path, "  \n").expect("empty prompt");
    let err = read_prompt_file(&empty_path).unwrap_err();
    assert!(err.contains("is empty"), "{err}");

    // Binary --file is rejected.
    let bin_path = dir.join("bin.dat");
    std::fs::write(&bin_path, [b'a', 0, b'b']).expect("binary file");
    let cli = Cli::try_parse_from([
        "oir",
        "-p",
        "hi",
        "--file",
        bin_path.to_str().expect("utf8 path"),
    ])
    .expect("parse");
    let err = assemble_prompt(&cli).unwrap_err();
    assert!(err.contains("binary"), "{err}");

    // Oversized --file (> 1 MiB) is rejected.
    let big_path = dir.join("big.txt");
    std::fs::write(&big_path, vec![b'x'; (1 << 20) + 1]).expect("big file");
    let cli = Cli::try_parse_from([
        "oir",
        "-p",
        "hi",
        "--file",
        big_path.to_str().expect("utf8 path"),
    ])
    .expect("parse");
    let err = assemble_prompt(&cli).unwrap_err();
    assert!(err.contains("exceeds 1 MiB"), "{err}");

    // --image is gone: clap rejects it as an unexpected argument.
    let err = Cli::try_parse_from(["oir", "-p", "hi", "--image", "pic.png"])
        .expect_err("--image must be an unexpected argument");
    let msg = err.to_string();
    assert!(
        msg.contains("unexpected argument"),
        "unexpected argument: {msg}"
    );

    // --file without any prompt is an error.
    let cli = Cli::try_parse_from(["oir", "--file", notes_path.to_str().expect("utf8 path")])
        .expect("parse");
    let err = assemble_prompt(&cli).unwrap_err();
    assert_eq!(err, "--file needs a prompt (-p or --prompt-file)");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cli_serve_actions_parse() {
    for (args, expected) in [
        (["oir", "serve", "start"], ServeAction::Start),
        (["oir", "serve", "stop"], ServeAction::Stop),
        (["oir", "serve", "restart"], ServeAction::Restart),
        (["oir", "serve", "status"], ServeAction::Status),
    ] {
        let cli = Cli::try_parse_from(args).unwrap();
        assert_eq!(cli.command, Some(Command::Serve { action: expected }));
        assert!(cli.prompt.is_none());
        assert!(validate_cli_conflicts(&cli).is_ok());
    }
    assert!(
        Cli::try_parse_from(["oir", "serve"]).is_err(),
        "serve requires an action"
    );
    assert!(
        Cli::try_parse_from(["oir", "serve", "bogus"]).is_err(),
        "unknown serve action must fail"
    );
}

#[test]
fn cli_serve_conflicts_with_prompt() {
    let cli = Cli::try_parse_from(["oir", "-p", "hi", "serve", "status"]).unwrap();
    let err = validate_cli_conflicts(&cli).unwrap_err();
    assert!(err.contains("serve cannot be used with -p"), "{err}");
}
