use super::super::args::{Cli, validate_cli_conflicts};

#[test]
fn host_flag_requires_print_and_round_trips() {
    let cli = Cli::try_parse_from(["oir", "hi", "--host", "agy", "-p"]).expect("host parse");
    assert_eq!(cli.host.as_deref(), Some("agy"));
    assert_eq!(cli.overrides().host.as_deref(), Some("agy"));
    assert!(validate_cli_conflicts(&cli).is_ok());
    let bare = Cli::try_parse_from(["oir", "hi", "--host", "agy"]).unwrap();
    let err = validate_cli_conflicts(&bare).unwrap_err();
    assert!(err.contains("--print"), "{err}");
    assert!(Cli::try_parse_from(["oir", "hi", "--host"]).is_err());
}
