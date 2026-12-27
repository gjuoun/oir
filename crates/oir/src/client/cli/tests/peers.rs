//! oir peers CLI tests: parse + listing render (Step 6). Invalid
//! templates are listed as ERROR rows (scoped, non-fatal per the
//! answered plan question) rather than failing the listing.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use super::cfg_for;
use crate::kernel::peer::{PeerKind, PeerLoadError, PeerTemplate};

#[test]
fn peers_cli_parse() {
    let cli = super::super::args::Cli::try_parse_from(["oir", "peers"]).expect("parse peers");
    assert_eq!(
        cli.command,
        Some(super::super::args::Command::Peers),
        "oir peers must parse to Command::Peers"
    );
    assert!(
        super::super::args::Cli::try_parse_from(["oir", "peers", "extra"]).is_err(),
        "peers takes no extra arguments"
    );
}

#[test]
fn peers_cli_listing_rows_and_errors() {
    let mut cfg = cfg_for(
        PathBuf::from("/tmp/peers-cli.db"),
        PathBuf::from("/tmp"),
        None,
        false,
    );
    cfg.peer_templates = Arc::new(vec![PeerTemplate {
        name: "agy".to_owned(),
        kind: PeerKind::Acp,
        command: vec!["agy".to_owned(), "acp".to_owned()],
        model: Some("gemini-helium-low".to_owned()),
        effort: None,
        mode: None,
        description: "agy via ACP".to_owned(),
        env: BTreeMap::new(),
        prompt: "role".to_owned(),
    }]);
    cfg.peer_errors = Arc::new(vec![PeerLoadError {
        name: "broken".to_owned(),
        path: PathBuf::from("/tmp/peers/broken.md"),
        message: "peer template broken has unknown frontmatter key modle".to_owned(),
    }]);
    let rendered = super::super::run::render_peers(&cfg);
    assert!(rendered.contains("agy"), "{rendered}");
    assert!(rendered.contains("acp"), "{rendered}");
    assert!(rendered.contains("gemini-helium-low"), "{rendered}");
    assert!(rendered.contains("agy via ACP"), "{rendered}");
    assert!(rendered.contains("broken ERROR"), "{rendered}");
    assert!(rendered.contains("unknown frontmatter key"), "{rendered}");
}

#[test]
fn peers_cli_renders_oir_kind_and_sanitizes_control_chars() {
    let mut cfg = cfg_for(
        PathBuf::from("/tmp/peers-cli-oir.db"),
        PathBuf::from("/tmp"),
        None,
        false,
    );
    cfg.peer_templates = Arc::new(vec![PeerTemplate {
        name: "deep".to_owned(),
        kind: PeerKind::Oir,
        command: Vec::new(),
        model: None,
        effort: None,
        mode: None,
        description: "line1\nline2\u{2028}tail".to_owned(),
        env: BTreeMap::new(),
        prompt: String::new(),
    }]);
    let rendered = super::super::run::render_peers(&cfg);
    assert_eq!(rendered.lines().count(), 1, "{rendered:?}");
    let row = rendered.lines().next().unwrap_or("");
    assert!(row.starts_with("deep oir - "), "{rendered:?}");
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
fn peers_cli_empty_listing() {
    let cfg = cfg_for(
        PathBuf::from("/tmp/peers-cli-empty.db"),
        PathBuf::from("/tmp"),
        None,
        false,
    );
    let rendered = super::super::run::render_peers(&cfg);
    assert!(rendered.contains("no peers"), "{rendered}");
}
