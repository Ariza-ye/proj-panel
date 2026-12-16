use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use anyhow::Result;
use serde_json::Value;

use crate::model::{AgentKind, AgentProjectEntry};
use crate::scanner::AgentScanner;
use crate::scanner::paths::{app_config_dir, normalize_path};

pub struct OpenIdeaScanner;

impl AgentScanner for OpenIdeaScanner {
    /// 标识 OpenIDEA 项目来源。
    fn agent(&self) -> AgentKind {
        AgentKind::OpenIdea
    }

    /// 只读取 OpenIDEA 的最近项目，首次打开项目前可能没有记录文件。
    fn scan(&self) -> Result<Vec<AgentProjectEntry>> {
        let Some(dir) = app_config_dir("ai.l0ng.openidea") else {
            return Ok(Vec::new());
        };
        match fs::read(dir.join("recent.json")) {
            Ok(bytes) => parse_recent(&bytes),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(Vec::new()),
            Err(err) => Err(err.into()),
        }
    }
}

/// 跳过缺少本地绝对路径的记录，将打开时间从毫秒转换为秒。
fn parse_recent(bytes: &[u8]) -> Result<Vec<AgentProjectEntry>> {
    let projects: Vec<Value> = serde_json::from_slice(bytes)?;
    Ok(projects
        .iter()
        .filter_map(|project| {
            let path = Path::new(project.get("path")?.as_str()?);
            if !path.is_absolute() {
                return None;
            }
            Some(AgentProjectEntry {
                agent: AgentKind::OpenIdea,
                path: normalize_path(path),
                display_name: project["name"].as_str().map(str::to_owned),
                last_active: project["openedAtMs"]
                    .as_f64()
                    .filter(|ms| *ms > 0.0)
                    .map(|ms| (ms / 1000.0) as i64),
                session_count: None,
                source: "ai.l0ng.openidea/recent.json".into(),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 校验自定义项目名、浮点毫秒时间及异常记录的处理。
    #[test]
    fn reads_local_recent_projects() {
        let path = std::env::temp_dir().join("OpenIDEA demo");
        let records = serde_json::json!([
            {"path": path, "name": "示例", "openedAtMs": 1700000000123.5},
            {"path": "relative"}, {"path": null}
        ]);
        let entries = parse_recent(records.to_string().as_bytes()).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, normalize_path(&path));
        assert_eq!(entries[0].display_name.as_deref(), Some("示例"));
        assert_eq!(entries[0].last_active, Some(1700000000));
    }
}
