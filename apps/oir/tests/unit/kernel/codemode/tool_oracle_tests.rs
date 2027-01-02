//! Byte-for-byte differential tests of the Rust tool lookup table against
//! a byte-verified copy of the previous JS algorithms running in QuickJS.

use super::tool_spec::ToolSpecTable;
use serde_json::json;

const ORACLE_JS: &str = r#"
  const shortDesc = (d) => {
    const text = String(d ?? "").replace(/\s+/g, " ").trim();
    if (text === "") return "";
    let cut = text.length;
    for (let i = 0; i < text.length; i++) {
      const c = text[i];
      if (c === "." && (i + 1 === text.length || /\s/.test(text[i + 1]))) { cut = i; break; }
      if (c === ":" && /\s/.test(text[i + 1] ?? "")) { cut = i; break; }
      if (c === ";" && text[i - 1] === ")") { cut = i; break; }
    }
    let s = text.slice(0, cut).trim();
    if (s.endsWith(")")) {
      const open = s.lastIndexOf(" (");
      if (open >= 0) s = s.slice(0, open).trimEnd();
    }
    if (!/[.!?]$/.test(s)) s += ".";
    return s;
  };
  const editDistance = (a, b) => {
    const row = Array.from({ length: b.length + 1 }, (_, j) => j);
    for (let i = 1; i <= a.length; i++) {
      let prev = row[0];
      row[0] = i;
      for (let j = 1; j <= b.length; j++) {
        const tmp = row[j];
        row[j] = Math.min(row[j] + 1, row[j - 1] + 1, prev + (a[i - 1] === b[j - 1] ? 0 : 1));
        prev = tmp;
      }
    }
    return row[b.length];
  };
  const nearest = (toolList, name) => {
    const n = name.toLowerCase();
    const scored = toolList.map((t) => {
      const lower = t.name.toLowerCase();
      let score = -editDistance(n, lower) * 10;
      if (lower.startsWith(n) || n.startsWith(lower)) score += 5;
      if (lower.includes(n)) score += 2;
      return { score, name: t.name };
    }).sort((a, b) => b.score - a.score || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
    return scored.slice(0, 3).map((x) => x.name);
  };
  const apiGet = (toolList, ...names) => {
    if (names.length === 0) return "api.get(name): pass one or more tool names";
    return names.map((raw) => {
      const name = String(raw);
      const tool = toolList.find((t) => t.name === name);
      if (tool) {
        if (typeof tool.signature === "string" && tool.signature !== "") return tool.signature;
        return `/** ${shortDesc(tool.description)} */\n${tool.name}: (args: object) => Promise<string>;`;
      }
      const near = nearest(toolList, name);
      return near.length === 0 ? `unknown tool: ${name}` : `unknown tool: ${name} (closest: ${near.join(", ")})`;
    }).join("\n\n");
  };
  const apiSearch = (toolList, query) => {
    const q = String(query ?? "").trim();
    if (q === "") return 'api.search(prefixOrQuery): pass a tool-name prefix (e.g. "mcp__server") or keyword query';
    let matches;
    if (q.startsWith("mcp__")) {
      const prefix = q.endsWith("__") ? q : q + "__";
      matches = toolList.filter((t) => t.name === q || t.name.startsWith(prefix));
    } else {
      const terms = q.toLowerCase().split(/\s+/).filter(Boolean);
      const scored = [];
      toolList.forEach((t, idx) => {
        const name = t.name.toLowerCase();
        const desc = String(t.description ?? "").toLowerCase();
        let score = 0;
        for (const term of terms) {
          if (name === term) score += 8;
          else if (name.includes(term)) score += 4;
          if (desc.includes(term)) score += 1;
        }
        if (score > 0) scored.push({ score, idx, tool: t });
      });
      scored.sort((a, b) => b.score - a.score || a.idx - b.idx);
      matches = scored.map((x) => x.tool);
    }
    if (matches.length === 0) return `no tools match: ${q}`;
    return matches.map((t) => `${t.name} — ${shortDesc(t.description)}`).join("\n");
  };
"#;

fn run_oracle(tool_list_json: &str, exprs: &[String]) -> Vec<String> {
    let rt = rquickjs::Runtime::new().expect("runtime");
    let ctx = rquickjs::Context::full(&rt).expect("context");
    ctx.with(|ctx| {
        let mut src = String::from("(function () {\nconst toolList = ");
        src.push_str(tool_list_json);
        src.push_str(";\n");
        src.push_str(ORACLE_JS);
        src.push_str("\nreturn JSON.stringify([\n");
        src.push_str(&exprs.join(",\n"));
        src.push_str("\n]);\n})()\n");
        let raw: String = ctx.eval(src.as_str()).expect("oracle eval");
        serde_json::from_str(&raw).expect("json string array")
    })
}

pub(super) fn comparison_suite(
    label: &str,
    table: &ToolSpecTable,
    gets: &[Vec<String>],
    searches: &[String],
    descs: &[String],
) -> usize {
    let tool_json = json!(
        table
            .entries
            .iter()
            .map(|t| json!({
                "name": t.name, "description": t.description, "signature": t.signature,
            }))
            .collect::<Vec<_>>()
    )
    .to_string();
    let get_exprs: Vec<String> = gets
        .iter()
        .map(|n| format!("apiGet(toolList, ...{})", serde_json::to_string(n).unwrap()))
        .collect();
    let search_exprs: Vec<String> = searches
        .iter()
        .map(|q| format!("apiSearch(toolList, {})", serde_json::to_string(q).unwrap()))
        .collect();
    let all_exprs: Vec<String> = get_exprs
        .into_iter()
        .chain(search_exprs)
        .chain(
            descs
                .iter()
                .map(|d| format!("shortDesc({})", serde_json::to_string(d).unwrap())),
        )
        .collect();
    let expected = run_oracle(&tool_json, &all_exprs);
    let mut got: Vec<String> = gets.iter().map(|n| table.api_get(n)).collect();
    got.extend(searches.iter().map(|q| table.api_search(q)));
    got.extend(descs.iter().map(|d| super::short_description(d)));
    assert_eq!(got.len(), expected.len(), "{label} result count");
    assert_eq!(
        got.len(),
        gets.len() + searches.len() + descs.len(),
        "{label} checks"
    );

    let labels: Vec<String> = gets
        .iter()
        .map(|n| format!("{n:?}"))
        .chain(searches.iter().map(|q| format!("{q:?}")))
        .chain(descs.iter().map(|s| format!("{s:?}")))
        .collect();
    for (i, (g, w)) in got.iter().zip(&expected).enumerate() {
        assert_eq!(g, w, "{label} case #{i} mismatch for input {}", labels[i]);
    }
    eprintln!("ORACLE_{label}_COMPARISONS={}", expected.len());
    expected.len()
}
