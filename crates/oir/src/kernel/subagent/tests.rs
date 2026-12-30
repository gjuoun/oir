mod suite {
    use serde_json::json;

    use std::sync::Arc;

    use crate::kernel::catalog::{
        Credential, ModelCaps, ModelResolver, ModelSpec, ResolvedModel, WireApi,
    };
    use crate::kernel::store::{AppendOptions, Event, SessionOptions, Store};

    mod payload;
    mod profile;
    mod report;
    mod spawn;
    mod template;
    mod workdir;

    /// Resolver stub: any id resolves to a dummy spec (OIR-174 tests
    /// that only need spawn to succeed past model resolution).
    pub(super) fn stub_resolver() -> ModelResolver {
        Arc::new(|id: &str| {
            Ok(ResolvedModel {
                spec: ModelSpec {
                    id: id.to_owned(),
                    wire: WireApi::Completions,
                    base_url: String::new(),
                    credential: Credential::ApiKey("test".to_owned()),
                    caps: ModelCaps::default(),
                },
                max_tokens: 0,
                context_window: 0,
            })
        })
    }

    fn ev(session: &str, kind: &str, payload: &str) -> Event {
        Event {
            id: 0,
            parent_id: None,
            seq: 0,
            depth: 0,
            session_id: session.to_owned(),
            ts_ns: 0,
            kind: kind.to_owned(),
            tokens_in: 0,
            tokens_out: 0,
            job_status: None,
            job_ref: None,
            cost_micro: 0,
            tainted: false,
            payload: payload.to_owned(),
        }
    }

    pub(super) struct TempDir(std::path::PathBuf);

    impl std::ops::Deref for TempDir {
        type Target = std::path::Path;

        fn deref(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn spawn_fixture(tag: &str) -> (TempDir, Store, String, Event) {
        let dir = std::env::temp_dir().join(format!(
            "oir-subagent-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = Store::open(dir.join("oir.db")).unwrap();
        let sid = store
            .create_session(&dir.to_string_lossy(), SessionOptions::default())
            .unwrap();
        store
            .append(
                &sid,
                "user",
                r#"{"text":"parent ask"}"#,
                AppendOptions::default(),
            )
            .unwrap();
        let assistant = store
            .append(
                &sid,
                "assistant",
                &json!({"content":[{"type":"tool_use","id":"call_1","name":"agent","input":{"task":"find x"}},{"type":"tool_use","id":"call_2","name":"read","input":{"path":"a.txt"}}]}).to_string(),
                AppendOptions::default(),
            )
            .unwrap();
        (TempDir(dir), store, sid, assistant)
    }
}
