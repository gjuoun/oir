//! Test-only temp tree: a unique directory with `cfg`/`work`/`home`
//! subdirectories, removed on drop so tests leave no `$TMPDIR` residue.
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
/// Unique temp tree; derefs to its `cfg` directory.
pub(crate) struct TempTree {
    root: PathBuf,
    cfg: PathBuf,
    work: PathBuf,
    home: PathBuf,
}
impl TempTree {
    pub(crate) fn new(prefix: &str, name: &str) -> Self {
        let __c1 = SystemTime::now().duration_since(UNIX_EPOCH);
        let nanos = __c1.map_or(0, |d| d.as_nanos());
        let root =
            std::env::temp_dir().join(format!("{prefix}-{name}-{}-{nanos}", std::process::id()));
        let tree = Self {
            cfg: root.join("cfg"),
            work: root.join("work"),
            home: root.join("home"),
            root,
        };
        for dir in [&tree.cfg, &tree.work, &tree.home] {
            std::fs::create_dir_all(dir).expect("create temp dir");
        }
        tree
    }
    pub(crate) fn cfg(&self) -> &Path {
        &self.cfg
    }
    pub(crate) fn work(&self) -> &Path {
        &self.work
    }
    pub(crate) fn home(&self) -> &Path {
        &self.home
    }
}
impl Deref for TempTree {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.cfg
    }
}
impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
use crate::client::daemon::proto::Request;
use crate::client::daemon::shared::Shared;
use crate::kernel::config::{CliOverrides, Config, ConfigError};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{Duration, Instant};
/// Env map pointing config/home at the temp tree (never the real env).
pub(crate) fn env_for(tree: &TempTree) -> BTreeMap<String, String> {
    BTreeMap::from([
        (
            "OIR_CONFIG_DIR".to_string(),
            tree.cfg().display().to_string(),
        ),
        ("HOME".to_string(), tree.home().display().to_string()),
    ])
}
/// Load (or hit the cached) config for a work dir with default overrides.
pub(crate) fn load_ok(shared: &Shared, work: &Path, env: &BTreeMap<String, String>) -> Arc<Config> {
    shared
        .config(work, &CliOverrides::default(), env)
        .expect("load config")
}
pub(crate) fn load(
    shared: &Shared,
    work: &Path,
    env: &BTreeMap<String, String>,
) -> Result<Arc<Config>, ConfigError> {
    shared.config(work, &CliOverrides::default(), env)
}
/// Unique temp dir (created), for tests that need raw daemon paths.
pub(crate) fn temp_dir(prefix: &str, name: &str) -> PathBuf {
    let __c2 = SystemTime::now().duration_since(UNIX_EPOCH);
    let nanos = __c2.map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("{prefix}-{name}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}
/// Temp tree + work path + env, with `config` written to cfg/config.json.
pub(crate) fn fixture_with_config(
    prefix: &str,
    name: &str,
    config: &str,
) -> (TempTree, PathBuf, BTreeMap<String, String>) {
    let tree = TempTree::new(prefix, name);
    std::fs::write(tree.cfg().join("config.json"), config).expect("write config");
    let work = tree.work().to_path_buf();
    let env = env_for(&tree);
    (tree, work, env)
}
/// Peer template file body with the given description.
pub(crate) fn peer_template_text(description: &str) -> String {
    format!(
        "---\ntype: acp\ncommand: [\"agy\"]\ndescription: {description}\nmodel: m/one\n---\nYou review.\n"
    )
}
/// Agent template file body with the given description.
pub(crate) fn agent_template_text(description: &str) -> String {
    format!("---\ndescription: {description}\n---\nYou review.\n")
}
pub(crate) fn write_template(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("template dir");
    }
    std::fs::write(path, text).expect("write template");
}
pub(crate) async fn wait_until(mut done: impl FnMut() -> bool, msg: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "{msg}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
pub(crate) async fn wait_bodies(bodies: &Arc<Mutex<Vec<String>>>, n: usize, msg: &str) {
    let bodies = bodies.clone();
    wait_until(move || bodies.lock().unwrap().len() >= n, msg).await;
}
/// A Run request (prompt "run") for `f`, reloading cfg through the shared
/// cache so template files written after fixture creation are picked up.
pub(crate) fn run_req(
    tree: &TempTree,
    shared: &Shared,
    overrides: crate::client::daemon::proto::RunOverrides,
) -> (Arc<crate::kernel::config::Config>, Request) {
    use crate::client::daemon::proto::{RunPrompt, VERSION};
    let env = env_for(tree);
    let cfg = shared
        .config(tree.work(), &CliOverrides::default(), &env)
        .unwrap();
    let req = Request::Run {
        version: VERSION.to_owned(),
        cwd: tree.work().to_string_lossy().into_owned(),
        overrides,
        prompt: RunPrompt {
            prefix: String::new(),
            base: "run".to_owned(),
            image_count: 0,
        },
        env,
    };
    (cfg, req)
}
fn find_bash_session(store: &crate::kernel::store::Store) -> Option<String> {
    store
        .list_sessions(10)
        .unwrap()
        .into_iter()
        .next()
        .filter(|info| {
            crate::kernel::jobs::list_for_owner(&info.id)
                .iter()
                .any(|r| {
                    r.kind == crate::kernel::jobs::JobKind::Bash
                        && r.state == crate::kernel::jobs::JobState::Running
                })
        })
        .map(|info| info.id)
}
/// Drive a Run connection until its background bash job is running (and
/// the pidfile exists), then disconnect; returns the session id.
pub(crate) async fn drive_until_bash(
    shared: Arc<Shared>,
    cfg: Arc<crate::kernel::config::Config>,
    req: Request,
    log: std::path::PathBuf,
    pidfile: std::path::PathBuf,
    bodies: Option<(Arc<Mutex<Vec<String>>>, usize)>,
) -> String {
    use tokio::io::AsyncWriteExt;
    let encoded = crate::client::daemon::proto::encode_request(&req).unwrap();
    tokio::task::LocalSet::new()
        .run_until(async move {
            let (mut client, server_stream) = tokio::net::UnixStream::pair().unwrap();
            let shutdown = std::rc::Rc::new(tokio::sync::Notify::new());
            let server =
                tokio::task::spawn_local(crate::client::daemon::connection::handle_connection(
                    server_stream,
                    shutdown,
                    log,
                    shared.clone(),
                ));
            client.write_all(encoded.as_bytes()).await.unwrap();
            client.write_all(b"\n").await.unwrap();
            client.flush().await.unwrap();
            let store = shared.store(&cfg).unwrap();
            let mut found = String::new();
            let pidfile2 = pidfile.clone();
            let bodies2 = bodies.clone();
            wait_until(
                || {
                    if found.is_empty() {
                        found = find_bash_session(&store).unwrap_or_default();
                    }
                    !found.is_empty()
                        && bodies2
                            .as_ref()
                            .is_none_or(|(b, n)| b.lock().unwrap().len() >= *n)
                        && std::fs::read_to_string(&pidfile2)
                            .is_ok_and(|s| s.trim().parse::<u32>().is_ok())
                },
                "bash job never started",
            )
            .await;
            let sid = found;
            drop(client);
            let _ = server.await;
            sid
        })
        .await
}
/// Assert the session is stopped and its bash job was killed (pid gone).
pub(crate) fn assert_bash_killed(shared: &Shared, sid: &str, pidfile: &std::path::Path) {
    use crate::kernel::jobs::{JobKind, JobOutcome, JobState};
    assert!(shared.sessions.is_stopped(sid), "session marked stopped");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let rows = crate::kernel::jobs::list_for_owner(sid);
        if let Some(row) = rows.iter().find(|r| r.kind == JobKind::Bash)
            && row.state == JobState::Cancelled
        {
            let d = crate::kernel::jobs::get(&row.id).unwrap();
            assert_eq!(d.outcome, Some(JobOutcome::Killed));
            break;
        }
        assert!(Instant::now() < deadline, "bash job not killed for {sid}");
        std::thread::sleep(Duration::from_millis(15));
    }
    #[cfg(unix)]
    {
        let __c3 = std::fs::read_to_string(pidfile).expect("pid");
        let pid = __c3.trim().to_owned();
        let __a = !crate::kernel::mcp::tests::fixtures::pid_alive(&pid);
        assert!(__a, "bash process group {pid} survived disconnect");
    }
}
