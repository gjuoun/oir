use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};

use super::{install, workspace_untrusted};
use crate::client::daemon::host_run::{ensure_host_session, run_host_turns};
use crate::client::daemon::proto::Line;
use crate::client::daemon::shared::Shared;
use crate::client::daemon::test_support::TempTree;
use crate::kernel::config::{CliOverrides, Config};

fn server() -> Value {
    json!({
        "command": "/fake/oir",
        "args": ["mcp-serve"],
        "env": { "OIR_HOST_TOKEN": "tok", "OIR_HOST_SESSION": "sid-1" },
    })
}

fn mcp_path(cwd: &Path) -> PathBuf {
    cwd.join(".kiro/settings/mcp.json")
}

#[test]
fn install_merges_into_existing_file_and_restores_bytes_on_drop() {
    let tree = TempTree::new("oir-host-kiro", "merge");
    let cwd = tree.work();
    let path = mcp_path(cwd);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let original = b"{\"custom\":1,\"mcpServers\":{\"other\":{\"command\":\"other\"}}}\n";
    std::fs::write(&path, original).unwrap();
    {
        let _guard = install(cwd, server()).expect("install");
        let during: Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).expect("merged json");
        assert_eq!(during["custom"], 1);
        assert_eq!(during["mcpServers"]["other"]["command"], "other");
        let oir = &during["mcpServers"]["oir"];
        assert_eq!(oir["command"], "/fake/oir");
        assert_eq!(oir["args"][0], "mcp-serve");
        assert_eq!(oir["env"]["OIR_HOST_SESSION"], "sid-1");
    }
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

#[test]
fn install_creates_then_removes_a_new_file() {
    let tree = TempTree::new("oir-host-kiro", "create");
    let cwd = tree.work();
    let path = mcp_path(cwd);
    {
        let _guard = install(cwd, server()).expect("install");
        assert!(path.exists());
    }
    assert!(!path.exists());
    assert!(!cwd.join(".kiro").exists());
}

#[test]
fn second_install_in_same_cwd_errors_until_first_guard_drops() {
    let tree = TempTree::new("oir-host-kiro", "concurrent");
    let cwd = tree.work();
    let first = install(cwd, server()).expect("first install");
    let err = install(cwd, server()).err().expect("second install fails");
    assert!(err.contains("already active"), "{err}");
    drop(first);
    let _again = install(cwd, server()).expect("install after drop");
}

#[test]
fn install_refuses_to_clobber_invalid_existing_file() {
    let tree = TempTree::new("oir-host-kiro", "invalid");
    let cwd = tree.work();
    let path = mcp_path(cwd);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "not json").unwrap();
    let err = install(cwd, server()).err().expect("install fails");
    assert!(err.contains("refusing to overwrite"), "{err}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "not json");
    // The failed install must not keep the cwd registered.
    std::fs::write(&path, "{}").unwrap();
    let _guard = install(cwd, server()).expect("install after fix");
}

#[test]
fn workspace_untrusted_detects_both_flag_forms_only() {
    let words = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    assert!(workspace_untrusted(&words(&[
        "kiro-cli",
        "acp",
        "--workspace-trust",
        "untrusted"
    ])));
    assert!(workspace_untrusted(&words(&[
        "kiro-cli",
        "--workspace-trust=untrusted"
    ])));
    assert!(!workspace_untrusted(&words(&[
        "kiro-cli",
        "--workspace-trust",
        "trusted"
    ])));
    assert!(!workspace_untrusted(&words(&["kiro-cli", "acp"])));
    assert!(!workspace_untrusted(&words(&[
        "kiro-cli",
        "--workspace-trust"
    ])));
}

struct KiroFixture {
    tree: TempTree,
    shared: Arc<Shared>,
    cfg: Arc<Config>,
    record: PathBuf,
}

fn kiro_fixture(tag: &str, extra_args: &[&str]) -> KiroFixture {
    let tree = TempTree::new("oir-host-kiro-run", tag);
    let record = tree.cfg().join("record.jsonl");
    let peers = tree.cfg().join("peers");
    std::fs::create_dir_all(&peers).unwrap();
    let fake = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/kernel/peer/tests/fake_acp.mjs"
    );
    // A shim whose program name contains "kiro" (so HarnessKind::Kiro)
    // but which execs the fake ACP harness.
    let shim = tree.cfg().join("kiro-fake");
    std::fs::write(
        &shim,
        format!("#!/bin/sh\nexec bun run \"{fake}\" \"$@\"\n"),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut command = vec![shim.to_string_lossy().into_owned()];
    command.extend(extra_args.iter().map(|s| (*s).to_owned()));
    let tpl = format!(
        "---\ntype: acp\ncommand: {}\nenv: {{FAKE_ACP_RECORD: \"{}\", FAKE_ACP_MODE: \"set_model\", FAKE_ACP_PROBE_MCP: \"1\"}}\ndescription: fake kiro host harness\n---\n",
        serde_json::to_string(&command).unwrap(),
        record.display()
    );
    std::fs::write(peers.join("kiro-fake.md"), tpl).unwrap();
    let env = BTreeMap::from([
        (
            "OIR_CONFIG_DIR".to_string(),
            tree.cfg().display().to_string(),
        ),
        ("HOME".to_string(), tree.home().display().to_string()),
    ]);
    let shared = Arc::new(Shared::default());
    let cfg = shared
        .config(tree.work(), &CliOverrides::default(), &env)
        .unwrap();
    KiroFixture {
        tree,
        shared,
        cfg,
        record,
    }
}

fn frames(record: &Path) -> Vec<Value> {
    std::fs::read_to_string(record)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

#[tokio::test]
async fn kiro_host_writes_workspace_mcp_and_passes_no_acp_servers() {
    let f = kiro_fixture("run", &[]);
    let cwd = f.tree.work().to_path_buf();
    let path = mcp_path(&cwd);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let original = b"{\"mcpServers\":{\"other\":{\"command\":\"other\"}}}\n";
    std::fs::write(&path, original).unwrap();
    let mut store = f.shared.store(&f.cfg).unwrap();
    let sid = ensure_host_session(&mut store, &f.cfg, Some("kiro-fake")).unwrap();
    let template = f.cfg.peer_templates[0].clone();
    assert_eq!(template.name, "kiro-fake");
    for text in ["first", "again"] {
        let lease = f.shared.sessions.begin_run(&sid).unwrap();
        let mut lines: Vec<Line> = Vec::new();
        run_host_turns(
            &f.cfg,
            &f.shared,
            &sid,
            lease,
            template.clone(),
            Some(text.to_owned()),
            &mut store,
            &mut |line| lines.push(line),
        )
        .await;
        assert!(lines.iter().any(|l| matches!(
            l,
            Line::Result {
                is_error: false,
                ..
            }
        )));
        // Restored after every run (fresh and resume alike).
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
    let recs = frames(&f.record);
    let new = recs
        .iter()
        .find(|r| r["method"] == "session/new")
        .expect("session/new");
    assert_eq!(new["params"]["mcpServers"], json!([]));
    let load = recs
        .iter()
        .find(|r| r["method"] == "session/load")
        .expect("session/load");
    assert_eq!(load["params"]["mcpServers"], json!([]));
    // The fake snapshot the workspace file at session start: written
    // before session/new and rewritten for the resume run.
    let probes: Vec<&Value> = recs.iter().filter_map(|r| r.get("kiro_mcp")).collect();
    assert_eq!(probes.len(), 2, "{probes:?}");
    for probe in probes {
        let oir = &probe["mcpServers"]["oir"];
        assert_eq!(oir["args"][0], "mcp-serve");
        assert_eq!(oir["env"]["OIR_HOST_SESSION"], sid.as_str());
        assert!(
            oir["env"]["OIR_HOST_TOKEN"]
                .as_str()
                .is_some_and(|t| t.len() == 64)
        );
        assert_eq!(probe["mcpServers"]["other"]["command"], "other");
    }
    let prompt = recs
        .iter()
        .find(|r| r["method"] == "session/prompt")
        .expect("session/prompt");
    let text = prompt["params"]["prompt"][0]["text"]
        .as_str()
        .expect("prompt text");
    assert!(text.contains("tool::oir::agent_prompt"), "{text}");
    assert!(text.contains("load_resource"), "{text}");
}

#[tokio::test]
async fn kiro_host_untrusted_template_errors_without_touching_the_file() {
    let f = kiro_fixture("untrusted", &["--workspace-trust", "untrusted"]);
    let path = mcp_path(f.tree.work());
    let mut store = f.shared.store(&f.cfg).unwrap();
    let sid = ensure_host_session(&mut store, &f.cfg, Some("kiro-fake")).unwrap();
    let template = f.cfg.peer_templates[0].clone();
    let lease = f.shared.sessions.begin_run(&sid).unwrap();
    let mut lines: Vec<Line> = Vec::new();
    run_host_turns(
        &f.cfg,
        &f.shared,
        &sid,
        lease,
        template,
        Some("hello".to_owned()),
        &mut store,
        &mut |line| lines.push(line),
    )
    .await;
    let joined = format!("{lines:?}");
    assert!(joined.contains("--workspace-trust untrusted"), "{joined}");
    assert!(!path.exists(), "workspace config must stay untouched");
    assert!(frames(&f.record).is_empty(), "harness must not spawn");
}
