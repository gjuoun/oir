use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use super::install;
use crate::client::daemon::host_run::{ensure_host_session, run_host_turns};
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

struct Fixture {
    tree: TempTree,
    shared: Arc<Shared>,
    cfg: Arc<Config>,
    record: PathBuf,
}

fn fixture(tag: &str) -> Fixture {
    let tree = TempTree::new("oir-host-kiro-guard", tag);
    let record = tree.cfg().join("record.jsonl");
    let peers = tree.cfg().join("peers");
    std::fs::create_dir_all(&peers).unwrap();
    let fake = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/kernel/peer/tests/fake_acp.mjs"
    );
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
    let tpl = format!(
        "---\ntype: acp\ncommand: {}\nenv: {{FAKE_ACP_RECORD: \"{}\", FAKE_ACP_MODE: \"ignore_cancel\", FAKE_ACP_DELAY_MS: \"1200\"}}\ndescription: fake kiro host harness\n---\n",
        serde_json::to_string(&vec![shim.to_string_lossy().into_owned()]).unwrap(),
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
    Fixture {
        tree,
        shared,
        cfg,
        record,
    }
}

#[tokio::test(flavor = "current_thread")]
async fn aborting_host_run_holds_guard_until_child_exits() {
    let f = fixture("abort");
    let cwd = f.tree.work().to_path_buf();
    let path = cwd.join(".kiro/settings/mcp.json");
    let original = b"{\"mcpServers\":{\"other\":{\"command\":\"other\"}}}\n";
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, original).unwrap();
    let mut store = f.shared.store(&f.cfg).unwrap();
    let sid = ensure_host_session(&mut store, &f.cfg, Some("kiro-fake")).unwrap();
    let template = f.cfg.peer_templates[0].clone();
    let lease = f.shared.sessions.begin_run(&sid).unwrap();
    drop(store);
    let shared = f.shared.clone();
    let cfg = f.cfg.clone();
    let record = f.record.clone();
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async move {
            let handle = tokio::task::spawn_local(async move {
                let mut store = shared.store(&cfg).unwrap();
                run_host_turns(
                    &cfg,
                    &shared,
                    &sid,
                    lease,
                    template,
                    Some("hello".to_owned()),
                    &mut store,
                    &mut |_line| {},
                )
                .await;
            });
            for _ in 0..500 {
                let rec = std::fs::read_to_string(&record).unwrap_or_default();
                if rec.contains("\"session/prompt\"") {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let rec = std::fs::read_to_string(&record).unwrap_or_default();
            assert!(rec.contains("\"session/prompt\""), "{rec}");
            assert!(
                std::fs::read_to_string(&path)
                    .unwrap()
                    .contains("OIR_HOST_TOKEN")
            );
            handle.abort();
            let _ = handle.await;
            // The detached round still owns the guard while the child lives.
            assert!(
                std::fs::read_to_string(&path)
                    .unwrap()
                    .contains("OIR_HOST_TOKEN")
            );
            let err = install(&cwd, server()).err().expect("guard still held");
            assert!(err.contains("already active"), "{err}");
            let mut restored = false;
            for _ in 0..250 {
                tokio::time::sleep(Duration::from_millis(40)).await;
                if std::fs::read(&path).unwrap_or_default() == original
                    && let Ok(guard) = install(&cwd, server())
                {
                    drop(guard);
                    restored = true;
                    break;
                }
            }
            assert!(restored, "guard must restore after the child exits");
        })
        .await;
}
