use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
mod append_prompt;
mod integrations;
mod m2_keys;
mod media_read;
mod models;
mod peers;
mod precedence;
mod profile;
mod providers;
mod removed_keys;
mod resolve_value;
mod subagents;
pub(super) use crate::kernel::mcp::tests::fixtures::TempDir;
pub(super) fn write(path: &Path, body: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, body).unwrap();
}
pub(super) fn env_with(
    home: &Path,
    xdg_config: &Path,
    xdg_data: &Path,
) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("HOME".to_string(), home.display().to_string()),
        (
            "XDG_CONFIG_HOME".to_string(),
            xdg_config.display().to_string(),
        ),
        ("XDG_DATA_HOME".to_string(), xdg_data.display().to_string()),
    ])
}
pub(super) type TreeTuple = (
    TempDir,
    PathBuf,
    PathBuf,
    PathBuf,
    PathBuf,
    BTreeMap<String, String>,
);
pub(super) fn tree(tag: &str) -> Result<TreeTuple, std::io::Error> {
    let tmp = TempDir::new(tag);
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd)?;
    let env = env_with(&home, &xdg_config, &xdg_data);
    Ok((tmp, home, xdg_config, xdg_data, cwd, env))
}
pub(super) fn profile_dir(home: &Path) -> PathBuf {
    home.join(".oir").join("profile").join("default")
}
pub(super) fn user_config(home: &Path) -> PathBuf {
    profile_dir(home).join("config.json")
}
pub(super) fn project_config(cwd: &Path) -> PathBuf {
    cwd.join(".oir").join("config.json")
}
pub(super) fn load_with_config(body: &str) -> Result<super::Config, String> {
    let (tmp, home, _xdg_config, _xdg_data, cwd, env) = tree("models").expect("create tree");
    let _ = tmp;
    write(&user_config(&home), body);
    super::load::load_with(&cwd, &super::CliOverrides::default(), &env).map_err(|e| e.to_string())
}
