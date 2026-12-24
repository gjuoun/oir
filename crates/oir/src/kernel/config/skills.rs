use std::path::Path;

use serde_json::Value;

use super::apply::is_project_subpath;
use super::types::{Config, ConfigError, SkillRoot};

pub(super) fn apply_skills(
    cfg: &mut Config,
    path: &Path,
    value: &Value,
    trusted: bool,
) -> Result<(), ConfigError> {
    let err = |key: &str, message: String| ConfigError::InvalidValue {
        path: path.to_path_buf(),
        key: key.to_string(),
        message,
    };
    let Some(obj) = value.as_object() else {
        return Err(err("skills", "skills must be an object".to_string()));
    };
    if let Some(v) = obj.get("shared_roots") {
        match v {
            Value::Bool(on) => {
                if trusted || !*on {
                    cfg.skills.shared_roots = *on;
                }
            }
            _ => {
                return Err(err(
                    "skills.shared_roots",
                    "skills.shared_roots must be true or false".to_string(),
                ));
            }
        }
    }
    if let Some(v) = obj.get("exclude") {
        let Some(arr) = v.as_array() else {
            return Err(err(
                "skills.exclude",
                "skills.exclude must be a list of skill names".to_string(),
            ));
        };
        for item in arr {
            let Some(name) = item.as_str().filter(|s| !s.is_empty()) else {
                return Err(err(
                    "skills.exclude",
                    "skills.exclude must be a list of skill names".to_string(),
                ));
            };
            if !cfg.skills.exclude.iter().any(|x| x == name) {
                cfg.skills.exclude.push(name.to_owned());
            }
        }
    }
    if let Some(v) = obj.get("roots") {
        let Some(arr) = v.as_array() else {
            return Err(err(
                "skills.roots",
                "skills.roots must be a list of directory paths".to_string(),
            ));
        };
        for item in arr {
            let Some(p) = item.as_str().filter(|s| !s.is_empty()) else {
                return Err(err(
                    "skills.roots",
                    "skills.roots must be a list of directory paths".to_string(),
                ));
            };
            if !trusted && !is_project_subpath(&cfg.cwd, p) {
                continue;
            }
            cfg.skills.roots.push(SkillRoot {
                path: p.to_owned(),
                trusted,
            });
        }
    }
    Ok(())
}
