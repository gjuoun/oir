use std::collections::BTreeMap;

use super::*;
use crate::kernel::turn::{HarnessKind, host_system_prompt};

fn host_cfg(tag: &str) -> (PathBuf, crate::kernel::config::Config) {
    let root = temp_dir(tag);
    let cwd = root.join("work");
    let cfg_dir = root.join("cfg");
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::create_dir_all(&cfg_dir).unwrap();
    let env = BTreeMap::from([(
        "OIR_CONFIG_DIR".to_owned(),
        cfg_dir.to_string_lossy().into_owned(),
    )]);
    let cfg = crate::kernel::config::load_base(&cwd, &env).expect("config");
    (root, cfg)
}

fn peer(name: &str) -> crate::kernel::peer::PeerTemplate {
    crate::kernel::peer::parse_peer_template(
        name,
        "---\ntype: acp\ncommand: [\"agy\", \"acp\"]\ndescription: test peer\n---\nrole\n",
    )
    .expect("peer template")
}

#[test]
fn harness_kind_from_command_picks_the_calling_form() {
    let agy = vec!["agy".to_owned(), "acp".to_owned()];
    assert_eq!(HarnessKind::from_command(&agy), HarnessKind::Agy);
    let claude = vec!["/usr/local/bin/claude-code".to_owned()];
    assert_eq!(HarnessKind::from_command(&claude), HarnessKind::Claude);
    let kiro = vec!["kiro-cli".to_owned(), "acp".to_owned()];
    assert_eq!(HarnessKind::from_command(&kiro), HarnessKind::Kiro);
    let kiro_path = vec!["/opt/homebrew/bin/kiro".to_owned()];
    assert_eq!(HarnessKind::from_command(&kiro_path), HarnessKind::Kiro);
    assert_eq!(HarnessKind::from_command(&[]), HarnessKind::Agy);
}

#[test]
fn host_prompt_agy_uses_call_mcp_tool_and_lists_presets_peers() {
    let (root, mut cfg) = host_cfg("host-prompt-agy");
    cfg.peer_templates = Arc::new(vec![peer("reviewer")]);
    cfg.subagent_templates = Arc::new(vec![
        crate::kernel::subagent::parse_template(
            "finder",
            "---\ndescription: finds things\n---\nFINDER BODY\n",
        )
        .expect("subagent template"),
    ]);
    let text = host_system_prompt(&cfg, HarnessKind::from_command(&["agy".to_owned()]));
    assert!(text.contains("executed by the host harness"), "{text}");
    assert!(text.contains("<oir-mcp>"), "{text}");
    assert!(text.contains("</oir-mcp>"), "{text}");
    assert!(
        text.contains("call_mcp_tool { ServerName: \"oir\""),
        "{text}"
    );
    assert!(text.contains("ToolName: \"agent_prompt\""), "{text}");
    assert!(text.contains("ToolName: \"peer_prompt\""), "{text}");
    assert!(text.contains("available presets: finder"), "{text}");
    assert!(text.contains("available peers: reviewer"), "{text}");
    assert!(text.contains("<rules>"), "{text}");
    assert!(
        text.contains(&format!("<cwd>\n{}\n</cwd>", cfg.cwd.display())),
        "{text}"
    );
    assert!(!text.contains("mcp__oir__"), "{text}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn host_prompt_claude_uses_mcp_tool_names() {
    let (root, cfg) = host_cfg("host-prompt-claude");
    let text = host_system_prompt(&cfg, HarnessKind::from_command(&["claude".to_owned()]));
    assert!(text.contains("mcp__oir__agent_prompt {"), "{text}");
    assert!(text.contains("mcp__oir__peer_kill {"), "{text}");
    assert!(!text.contains("call_mcp_tool"), "{text}");
    assert!(text.contains("available peers: none"), "{text}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn host_prompt_kiro_uses_deferred_resource_v2_names() {
    let (root, cfg) = host_cfg("host-prompt-kiro");
    let text = host_system_prompt(
        &cfg,
        HarnessKind::from_command(&["kiro-cli".to_owned(), "acp".to_owned()]),
    );
    assert!(text.contains("tool::oir::agent_prompt {"), "{text}");
    assert!(text.contains("tool::oir::peer_kill {"), "{text}");
    assert!(text.contains("load_resource"), "{text}");
    assert!(text.contains("tool::oir::<tool>"), "{text}");
    assert!(text.contains("@oir/<tool>"), "{text}");
    assert!(!text.contains("call_mcp_tool"), "{text}");
    assert!(!text.contains("mcp__oir__"), "{text}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn host_prompt_has_no_codemode_residue_and_keeps_append_and_context() {
    let (root, mut cfg) = host_cfg("host-prompt-residue");
    cfg.append_system_prompt = Some("APPENDED RULE".to_owned());
    std::fs::write(cfg.cwd.join("AGENTS.md"), "PROJECT CONTEXT").unwrap();
    let text = host_system_prompt(&cfg, HarnessKind::Agy);
    for banned in [
        "<codemode>",
        "Promise.all",
        "log(",
        "JavaScript",
        "await tools",
    ] {
        assert!(!text.contains(banned), "residue {banned}: {text}");
    }
    assert!(text.contains("APPENDED RULE"), "{text}");
    assert!(text.contains("PROJECT CONTEXT"), "{text}");
    let append_at = text.find("APPENDED RULE").expect("append");
    let mcp_at = text.find("<oir-mcp>").expect("mcp");
    let ctx_at = text.find("PROJECT CONTEXT").expect("context");
    let cwd_at = text.rfind("<cwd>").expect("cwd");
    assert!(
        mcp_at < append_at && append_at < ctx_at && ctx_at < cwd_at,
        "{text}"
    );
    let _ = std::fs::remove_dir_all(&root);
}
