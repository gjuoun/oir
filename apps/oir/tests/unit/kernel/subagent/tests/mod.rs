mod suite {
    use crate::kernel::catalog::{ModelResolver, ResolvedModel, WireApi};
    use crate::kernel::mcp::tests::fixtures::model_spec;
    use crate::kernel::store::{AppendOptions, Event, SessionInfo, SessionOptions, Store};
    use crate::kernel::subagent::{Context, Template};
    use serde_json::json;
    use std::sync::Arc;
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
                spec: model_spec(id, WireApi::Completions, "", "test"),
                max_tokens: 0,
                context_window: 0,
            })
        })
    }
    pub(super) use crate::kernel::mcp::tests::fixtures::TempDir;
    use crate::kernel::mcp::tests::fixtures::event_in as ev;
    pub(super) fn tpl(name: &str, description: &str, prompt: &str) -> Template {
        Template {
            name: name.to_owned(),
            description: description.to_owned(),
            model: None,
            effort: None,
            context: Context::Fresh,
            tools: None,
            prompt: prompt.to_owned(),
        }
    }
    pub(super) fn worker_templates() -> Vec<Template> {
        vec![tpl("worker", "test worker", "WORKER BODY")]
    }
    pub(super) fn finder_templates() -> Vec<Template> {
        vec![tpl("finder", "finds things", "FINDER BODY")]
    }
    pub(super) fn child_of(store: &Store, job_id: &str) -> SessionInfo {
        store.get_session(job_id).unwrap().expect("child session")
    }
    pub(super) fn spawn_event_of(store: &Store, sid: &str) -> Event {
        store
            .head_path(sid)
            .unwrap()
            .into_iter()
            .find(|e| e.kind == crate::kernel::subagent::KIND_SPAWN)
            .expect("spawn event")
    }
    fn spawn_fixture(tag: &str) -> (TempDir, Store, String, Event) {
        let dir = TempDir::new(tag);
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
        let assistant = store.append(&sid, "assistant",
        &json!({"content":[{"type":"tool_use","id":"call_1","name":"agent","input":{"task":"find x"}},{"type":"tool_use","id":"call_2","name":"read","input":{"path":"a.txt"}}]}).to_string(),
        AppendOptions::default(),).unwrap();
        (dir, store, sid, assistant)
    }
}
