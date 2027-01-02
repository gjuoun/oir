//! Host-side callable-tool table backing `api.get` / `api.search` and the
//! input schemas used to shape tool arguments. Built once per run from the
//! caller's runtime-reachable `ToolDef` slice (excluding `codemode`).

use std::collections::HashMap;
use std::sync::Arc;

use rquickjs::{Ctx, Function};

use super::bridge::RunSlot;
use super::input_shape;
use super::tool_text;
use crate::kernel::llm::ToolDef;

pub(crate) struct ToolEntry {
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) signature: String,
}

pub(crate) struct ToolSpecTable {
    pub(crate) entries: Vec<ToolEntry>,
    pub(crate) arg_schemas: Arc<HashMap<String, serde_json::Value>>,
}

impl ToolSpecTable {
    pub(crate) fn from_defs(defs: &[ToolDef]) -> Self {
        let entries = defs
            .iter()
            .filter(|d| d.name != "codemode")
            .map(|def| ToolEntry {
                name: def.name.clone(),
                description: def.description.clone(),
                signature: super::declare_types::tool_line(def),
            })
            .collect();
        Self {
            entries,
            arg_schemas: input_shape::arg_schemas(defs),
        }
    }

    pub(crate) fn api_get(&self, names: &[String]) -> String {
        tool_text::api_get_impl(&self.entries, names)
    }

    pub(crate) fn api_search(&self, query: &str) -> String {
        tool_text::api_search_impl(&self.entries, query)
    }
}

/// Register synchronous host lookups reading the active run's table.
pub(super) fn register_api_bridges(ctx: &Ctx<'_>, slot: &RunSlot) -> Result<(), String> {
    let get_slot = slot.clone();
    let get_fn = Function::new(
        ctx.clone(),
        move |payload: String| -> rquickjs::Result<String> {
            let active = get_slot.borrow().clone();
            match active {
                Some(host) => {
                    let names: Vec<String> = serde_json::from_str(&payload).unwrap_or_default();
                    Ok(host.table.api_get(&names))
                }
                None => Ok("codemode sandbox is not active".to_owned()),
            }
        },
    )
    .map_err(|e| format!("register __host_api_get: {e}"))?;
    ctx.globals()
        .set("__host_api_get", get_fn)
        .map_err(|e| format!("set __host_api_get: {e}"))?;

    let search_slot = slot.clone();
    let search_fn = Function::new(
        ctx.clone(),
        move |query: String| -> rquickjs::Result<String> {
            let active = search_slot.borrow().clone();
            match active {
                Some(host) => Ok(host.table.api_search(&query)),
                None => Ok("codemode sandbox is not active".to_owned()),
            }
        },
    )
    .map_err(|e| format!("register __host_api_search: {e}"))?;
    ctx.globals()
        .set("__host_api_search", search_fn)
        .map_err(|e| format!("set __host_api_search: {e}"))
}
