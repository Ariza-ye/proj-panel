use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde_json::Value;

use crate::model::{AgentKind, AgentProjectEntry};
use crate::scanner::AgentScanner;
use crate::scanner::paths::{dedup_key, file_mtime_secs, home_dir, normalize_path};

/// Seconds between Unix epoch (1970-01-01) and Apple Cocoa reference date (2001-01-01).
const APPLE_REFERENCE_DATE_UNIX_OFFSET: i64 = 978_307_200;

pub struct MactermScanner;

impl AgentScanner for MactermScanner {
    fn agent(&self) -> AgentKind {
        AgentKind::Macterm
    }

    fn scan(&self) -> Result<Vec<AgentProjectEntry>> {
        #[cfg(target_os = "macos")]
        {
            let Some(app_support) = macterm_app_support_dir() else {
                return Ok(Vec::new());
            };
            Ok(scan_app_support_dir(&app_support))
        }
        #[cfg(not(target_os = "macos"))]
        {
            Ok(Vec::new())
        }
    }
}

/// Returns the release Macterm Application Support directory on macOS.
#[cfg(target_os = "macos")]
pub fn macterm_app_support_dir() -> Option<PathBuf> {
    crate::scanner::paths::app_config_dir("Macterm")
}

/// Parses a Macterm local project path, rejecting remote `[user@]host:dir` specs and relative paths.
pub fn parse_local_project_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Reject scp-style remote specs (`[user@]host:dir`) where `:` precedes the first `/`.
    if let Some(colon) = trimmed.find(':')
        && !trimmed[..colon].contains('/')
    {
        return None;
    }

    let expanded = if trimmed == "~" {
        home_dir()?
    } else if let Some(rest) = trimmed.strip_prefix("~/") {
        home_dir()?.join(rest)
    } else {
        PathBuf::from(trimmed)
    };

    let normalized = normalize_path(&expanded);
    normalized.is_absolute().then_some(normalized)
}

/// Looks up the first saved Macterm project UUID matching `target_dir` in `projects.json`.
pub fn find_project_id_in_dir(app_support_dir: &Path, target_dir: &Path) -> Option<String> {
    let projects_file = app_support_dir.join("projects.json");
    let rows = read_json(&projects_file)?.as_array()?.clone();
    let target_key = dedup_key(&normalize_path(target_dir));

    for row in rows {
        if row["kind"].as_str() == Some("group") {
            continue;
        }
        let Some(id) = row["id"].as_str().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(raw_path) = row["path"].as_str() else {
            continue;
        };
        let Some(path) = parse_local_project_path(raw_path) else {
            continue;
        };
        if dedup_key(&path) == target_key {
            return Some(id.to_string());
        }
    }
    None
}

/// Scans Macterm's `projects.json`, `workspaces_v3.json`, and `Memory/` directory in read-only mode.
fn scan_app_support_dir(app_support_dir: &Path) -> Vec<AgentProjectEntry> {
    let projects_file = app_support_dir.join("projects.json");
    let Some(rows) = read_json(&projects_file).and_then(|v| v.as_array().cloned()) else {
        return Vec::new();
    };

    let workspaces_file = app_support_dir.join("workspaces_v3.json");
    let workspace_meta = read_workspace_metadata(&workspaces_file);
    let memory_dir = app_support_dir.join("Memory");

    let mut entries = Vec::new();
    for row in rows {
        if row["kind"].as_str() == Some("group") {
            continue;
        }

        let Some(raw_path) = row["path"].as_str() else {
            continue;
        };
        let Some(path) = parse_local_project_path(raw_path) else {
            continue;
        };

        let project_id = row["id"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let display_name = row["name"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        let created_ts = row["createdAt"]
            .as_f64()
            .and_then(apple_reference_date_to_unix);
        let memory_ts =
            project_id.and_then(|id| file_mtime_secs(&memory_dir.join(format!("{id}.json"))));
        let active_ts = project_id
            .filter(|id| workspace_meta.active_project_ids.contains(*id))
            .and(workspace_meta.file_mtime);

        let last_active = [created_ts, memory_ts, active_ts].into_iter().flatten().max();
        let session_count = project_id
            .and_then(|id| workspace_meta.pane_counts.get(id).copied())
            .filter(|&count| count > 0);

        entries.push(AgentProjectEntry {
            agent: AgentKind::Macterm,
            path,
            display_name,
            last_active,
            session_count,
            source: "Macterm/projects.json".to_string(),
        });
    }

    entries
}

#[derive(Default)]
struct WorkspaceMetadata {
    pane_counts: HashMap<String, u32>,
    active_project_ids: HashSet<String>,
    file_mtime: Option<i64>,
}

/// Extracts per-project pane counts and active window project IDs from `workspaces_v3.json`.
fn read_workspace_metadata(file: &Path) -> WorkspaceMetadata {
    let mut meta = WorkspaceMetadata::default();
    let Some(root) = read_json(file) else {
        return meta;
    };
    meta.file_mtime = file_mtime_secs(file);

    // Support both the envelope format (`{ workspaces: [...] }`) and legacy bare array format.
    let workspaces = root["workspaces"]
        .as_array()
        .or_else(|| root.as_array());
    if let Some(workspaces) = workspaces {
        for ws in workspaces {
            let Some(project_id) = ws["projectID"].as_str().map(str::trim) else {
                continue;
            };
            if project_id.is_empty() {
                continue;
            }
            let count: u32 = ws["tabs"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|tab| count_split_panes(&tab["splitRoot"]))
                .sum();
            meta.pane_counts.insert(project_id.to_string(), count);
        }
    }

    if let Some(windows) = root["windows"].as_array() {
        for win in windows {
            if let Some(active_id) = win["activeProjectID"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                meta.active_project_ids.insert(active_id.to_string());
            }
        }
    }

    meta
}

/// Counts leaf panes inside a Macterm `SplitNodeSnapshot` tree.
fn count_split_panes(node: &Value) -> u32 {
    match node["type"].as_str() {
        Some("pane") => 1,
        Some("split") => {
            let split = &node["split"];
            count_split_panes(&split["first"]).saturating_add(count_split_panes(&split["second"]))
        }
        _ => 0,
    }
}

/// Converts a Swift `Date` numeric value (seconds since 2001-01-01T00:00:00Z) to Unix seconds.
fn apple_reference_date_to_unix(seconds: f64) -> Option<i64> {
    if !seconds.is_finite() {
        return None;
    }
    let unix = (seconds.floor() as i64).checked_add(APPLE_REFERENCE_DATE_UNIX_OFFSET)?;
    (unix > 0).then_some(unix)
}

fn read_json(file: &Path) -> Option<Value> {
    if !file.is_file() {
        return None;
    }
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn scans_projects_skips_groups_and_remotes_and_aggregates_workspace_metadata() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let proj_a = root.join("proj-a");
        let proj_b = root.join("proj-b");
        fs::create_dir_all(root.join("Memory")).unwrap();

        let created_a = 814_252_730.368804_f64;
        let created_b = 817_725_889.106161_f64;

        fs::write(
            root.join("projects.json"),
            json!([
                {
                    "id": "GROUP-1",
                    "kind": "group",
                    "name": "工作分组",
                    "path": "",
                    "sortOrder": 0,
                    "createdAt": created_a
                },
                {
                    "id": "PROJ-A",
                    "name": "后端服务",
                    "parent": "GROUP-1",
                    "path": proj_a,
                    "sortOrder": 0,
                    "createdAt": created_a
                },
                {
                    "id": "PROJ-B",
                    "name": "proj-b",
                    "path": proj_b,
                    "sortOrder": 1,
                    "createdAt": created_b
                },
                {
                    "id": "REMOTE-1",
                    "name": "prod",
                    "path": "deploy@10.0.0.5:/srv/app",
                    "sortOrder": 2,
                    "createdAt": created_b
                },
                {
                    "id": "REL-1",
                    "name": "relative",
                    "path": "relative/dir",
                    "sortOrder": 3,
                    "createdAt": created_b
                }
            ])
            .to_string(),
        )
        .unwrap();

        fs::write(
            root.join("workspaces_v3.json"),
            json!({
                "version": 6,
                "windows": [
                    { "activeProjectID": "PROJ-B", "isKey": true }
                ],
                "workspaces": [
                    {
                        "projectID": "PROJ-A",
                        "tabs": [
                            {
                                "id": "TAB-1",
                                "splitRoot": {
                                    "type": "split",
                                    "split": {
                                        "direction": "horizontal",
                                        "ratio": 0.5,
                                        "first": { "type": "pane", "pane": { "id": "P1" } },
                                        "second": { "type": "pane", "pane": { "id": "P2" } }
                                    }
                                }
                            },
                            {
                                "id": "TAB-2",
                                "splitRoot": { "type": "pane", "pane": { "id": "P3" } }
                            }
                        ]
                    },
                    {
                        "projectID": "PROJ-B",
                        "tabs": [
                            {
                                "id": "TAB-3",
                                "splitRoot": { "type": "pane", "pane": { "id": "P4" } }
                            }
                        ]
                    }
                ]
            })
            .to_string(),
        )
        .unwrap();

        fs::write(root.join("Memory/PROJ-A.json"), "{}").unwrap();

        let entries = scan_app_support_dir(root);
        assert_eq!(entries.len(), 2);

        let a = entries.iter().find(|e| e.path == proj_a).unwrap();
        assert_eq!(a.agent, AgentKind::Macterm);
        assert_eq!(a.display_name.as_deref(), Some("后端服务"));
        assert_eq!(a.session_count, Some(3));
        assert!(a.last_active.unwrap() >= created_a.floor() as i64 + APPLE_REFERENCE_DATE_UNIX_OFFSET);

        let b = entries.iter().find(|e| e.path == proj_b).unwrap();
        assert_eq!(b.display_name.as_deref(), Some("proj-b"));
        assert_eq!(b.session_count, Some(1));
        assert!(b.last_active.unwrap() >= created_b.floor() as i64 + APPLE_REFERENCE_DATE_UNIX_OFFSET);

        assert_eq!(
            find_project_id_in_dir(root, &proj_a).as_deref(),
            Some("PROJ-A")
        );
        assert_eq!(
            find_project_id_in_dir(root, &root.join("missing")),
            None
        );
    }

    #[test]
    fn handles_corrupted_projects_or_workspaces_gracefully() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join("projects.json"), "{invalid").unwrap();
        assert!(scan_app_support_dir(temp.path()).is_empty());

        let proj = temp.path().join("ok");
        fs::write(
            temp.path().join("projects.json"),
            json!([{ "id": "OK-1", "name": "ok", "path": proj, "createdAt": 800_000_000.0 }])
                .to_string(),
        )
        .unwrap();
        fs::write(temp.path().join("workspaces_v3.json"), "{broken").unwrap();

        let entries = scan_app_support_dir(temp.path());
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, proj);
        assert_eq!(entries[0].session_count, None);
        assert_eq!(
            entries[0].last_active,
            Some(800_000_000 + APPLE_REFERENCE_DATE_UNIX_OFFSET)
        );
    }

    #[test]
    fn parses_local_and_rejects_remote_project_paths() {
        assert_eq!(
            parse_local_project_path("/Users/demo/project/"),
            Some(PathBuf::from("/Users/demo/project"))
        );
        assert!(parse_local_project_path("devbox:~/dev/api").is_none());
        assert!(parse_local_project_path("deploy@10.0.0.5:/srv/app").is_none());
        assert!(parse_local_project_path("relative/path").is_none());
        assert!(parse_local_project_path("").is_none());
    }
}
