//! oir peers CLI tests: parse + listing render (Step 6). Invalid
//! templates are listed as ERROR rows (scoped, non-fatal per the
//! answered plan question) rather than failing the listing.
use super::cfg_for;
use crate::kernel::config::Config;
use crate::kernel::peer::{PeerKind, PeerLoadError, PeerTemplate};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
fn template(name: &str, command: &[&str], model: Option<&str>, description: &str) -> PeerTemplate {
    PeerTemplate {
        name: name.to_owned(),
        kind: PeerKind::Acp,
        command: command.iter().map(|s| (*s).to_owned()).collect(),
        model: model.map(str::to_owned),
        effort: None,
        mode: None,
        description: description.to_owned(),
        env: BTreeMap::new(),
        prompt: "role".to_owned(),
    }
}
fn cfg_with(templates: Vec<PeerTemplate>, errors: Vec<PeerLoadError>) -> Config {
    let __a0 = PathBuf::from("/tmp/peers-cli.db");
    let mut cfg = cfg_for(__a0, PathBuf::from("/tmp"), None, false);
    cfg.peer_templates = Arc::new(templates);
    cfg.peer_errors = Arc::new(errors);
    cfg
}
#[test]
fn peers_cli_parse() {
    let cli = super::super::args::Cli::try_parse_from(["oir", "peers"]).expect("parse peers");
    let __a = &cli.command;
    let __b = &Some(super::super::args::Command::Peers);
    assert_eq!(__a, __b, "oir peers must parse to Command::Peers");
    let __a = super::super::args::Cli::try_parse_from(["oir", "peers", "extra"]).is_err();
    assert!(__a, "peers takes no extra arguments");
}
#[test]
fn peers_cli_listing_rows_and_errors() {
    let __a0 = Some("gemini-helium-low");
    let mut agy = template("agy", &["agy", "acp"], __a0, "agy via ACP");
    agy.prompt = "role".to_owned();
    let cfg = cfg_with(
        vec![agy],
        vec![PeerLoadError {
            name: "broken".to_owned(),
            path: PathBuf::from("/tmp/peers/broken.md"),
            message: "peer template broken has unknown frontmatter key modle".to_owned(),
        }],
    );
    let rendered = super::super::run::render_peers(&cfg);
    let row = rendered.lines().next().unwrap_or("");
    assert_eq!(
        row,
        "agy | acp | cmd: agy acp | desc: agy via ACP | model: gemini-helium-low"
    );
    assert!(rendered.contains("broken ERROR"), "error row: {rendered}");
    assert!(rendered.contains("unknown frontmatter key"), "{rendered}");
}
#[test]
fn peers_cli_renders_acp_kind_and_sanitizes_control_chars() {
    let __a0 = vec![template("deep", &["h"], None, "line1\nline2\u{2028}tail")];
    let mut cfg = cfg_with(__a0, Vec::new());
    Arc::make_mut(&mut cfg.peer_templates)[0].prompt = String::new();
    let rendered = super::super::run::render_peers(&cfg);
    assert_eq!(rendered.lines().count(), 1, "{rendered:?}");
    let row = rendered.lines().next().unwrap_or("");
    assert_eq!(
        row, "deep | acp | cmd: h | desc: line1 line2 tail",
        "{rendered:?}"
    );
    assert!(!rendered.contains('\u{2028}'), "{rendered:?}");
    cfg.peer_errors = Arc::new(vec![PeerLoadError {
        name: "bad\u{1b}name".to_owned(),
        path: PathBuf::from("/tmp/peers/bad.md"),
        message: "first\nsecond".to_owned(),
    }]);
    let rendered = super::super::run::render_peers(&cfg);
    assert_eq!(rendered.lines().count(), 2, "{rendered:?}");
    assert!(!rendered.contains('\u{1b}'), "{rendered:?}");
}
#[test]
fn peers_cli_acp_model_and_effort_do_not_fall_back_to_config() {
    let mut cfg = cfg_with(Vec::new(), Vec::new());
    cfg.model = Some("group/flash".to_owned());
    cfg.effort = "medium".to_owned();
    let mut hard = template("hard", &["h"], Some("gpt-x"), "d");
    hard.effort = Some("low".to_owned());
    hard.prompt = String::new();
    let mut helper = template("helper", &["h"], None, "d");
    helper.prompt = String::new();
    let mut plain = template("plain", &["h"], None, "d");
    plain.prompt = String::new();
    cfg.peer_templates = Arc::new(vec![helper, hard, plain]);
    let rendered = super::super::run::render_peers(&cfg);
    assert_eq!(
        rendered,
        "hard | acp | cmd: h | desc: d | model: gpt-x | effort: low\n\
         helper | acp | cmd: h | desc: d\n\
         plain | acp | cmd: h | desc: d\n"
    );
}
#[test]
fn peers_cli_empty_listing() {
    let cfg = cfg_with(Vec::new(), Vec::new());
    let rendered = super::super::run::render_peers(&cfg);
    assert!(rendered.contains("no peers"), "{rendered}");
}
