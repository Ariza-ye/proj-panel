use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Result;
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;

use crate::model::{AgentKind, AgentProjectEntry};
use crate::scanner::AgentScanner;
use crate::scanner::paths::{
    decode_file_uri, file_mtime_secs, home_dir, normalize_path, parse_timestamp_str,
};

const DEFAULT_CLI_PROJECT_ID: &str = "default-cli-project";
const OUTSIDE_OF_PROJECT_ID: &str = "outside-of-project";
const CLI_TRAJECTORY_SOURCE: &str = "CORTEX_TRAJECTORY_SOURCE_CLI";

/// Scans projects registered in the official Antigravity desktop app
/// (`~/.gemini/config/projects/*.json`) and enriches them with session counts
/// and activity timestamps from `~/.gemini/antigravity/conversation_summaries.db`.
pub struct AntigravityScanner;

impl AgentScanner for AntigravityScanner {
    fn agent(&self) -> AgentKind {
        AgentKind::Antigravity
    }

    fn scan(&self) -> Result<Vec<AgentProjectEntry>> {
        let Some(home) = home_dir() else {
            return Ok(Vec::new());
        };
        let gemini_dir = home.join(".gemini");
        Ok(scan_gemini_dir(&gemini_dir))
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct ProjectSessionStats {
    session_count: u32,
    last_active: Option<i64>,
}

/// Scans Antigravity desktop app projects under `<gemini_dir>/config/projects`
/// and enriches them with non-CLI session stats from
/// `<gemini_dir>/antigravity/conversation_summaries.db`.
pub(crate) fn scan_gemini_dir(gemini_dir: &Path) -> Vec<AgentProjectEntry> {
    let projects_dir = gemini_dir.join("config").join("projects");
    if !projects_dir.is_dir() {
        return Vec::new();
    }

    let db_path = gemini_dir
        .join("antigravity")
        .join("conversation_summaries.db");
    let session_stats = if db_path.is_file() {
        read_conversation_stats(&db_path).unwrap_or_default()
    } else {
        HashMap::new()
    };

    let Ok(entries) = fs::read_dir(&projects_dir) else {
        return Vec::new();
    };

    let mut by_path: HashMap<PathBuf, AgentProjectEntry> = HashMap::new();

    for entry in entries.flatten() {
        let file_path = entry.path();
        if !file_path.is_file()
            || file_path.extension().and_then(|ext| ext.to_str()) != Some("json")
        {
            continue;
        }

        let Ok(raw) = fs::read_to_string(&file_path) else {
            continue;
        };
        let Ok(root) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };

        if root.get("archived").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        if root.get("sidecar").is_some_and(Value::is_object) {
            continue;
        }

        let project_id = root
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                file_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            });

        if matches!(
            project_id.as_deref(),
            Some(DEFAULT_CLI_PROJECT_ID) | Some(OUTSIDE_OF_PROJECT_ID)
        ) {
            continue;
        }

        let local_paths = extract_local_resource_paths(&root);
        if local_paths.is_empty() {
            continue;
        }

        // Only attach the project-level display name when a project maps to a single local directory.
        let display_name = if local_paths.len() == 1 {
            root.get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        } else {
            None
        };

        let explicit_updated_at = root
            .get("updatedAt")
            .and_then(Value::as_str)
            .and_then(parse_timestamp_str);
        let db_stats = project_id
            .as_deref()
            .and_then(|id| session_stats.get(id).copied());
        let db_last_active = db_stats.and_then(|s| s.last_active);
        let session_count = db_stats
            .map(|s| s.session_count)
            .filter(|&count| count > 0);

        // Prefer real conversation or explicit project timestamps over the JSON file's mtime,
        // which may reflect a one-time migration rather than recent project activity.
        let last_active = [explicit_updated_at, db_last_active]
            .into_iter()
            .flatten()
            .max()
            .or_else(|| file_mtime_secs(&file_path));

        for path in local_paths {
            by_path
                .entry(path.clone())
                .and_modify(|existing| {
                    let is_newer = last_active > existing.last_active;
                    if is_newer {
                        existing.last_active = last_active;
                    }
                    if display_name.is_some() && (existing.display_name.is_none() || is_newer) {
                        existing.display_name = display_name.clone();
                    }
                    existing.session_count = match (existing.session_count, session_count) {
                        (Some(a), Some(b)) => Some(a.saturating_add(b)),
                        (a, b) => a.or(b),
                    };
                })
                .or_insert_with(|| AgentProjectEntry {
                    agent: AgentKind::Antigravity,
                    path,
                    display_name: display_name.clone(),
                    last_active,
                    session_count,
                    source: "Antigravity/projects".to_string(),
                });
        }
    }

    by_path.into_values().collect()
}

/// Extracts deduplicated local absolute directory paths from `projectResources.resources`.
fn extract_local_resource_paths(root: &Value) -> Vec<PathBuf> {
    let Some(resources) = root
        .get("projectResources")
        .and_then(|pr| pr.get("resources"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };

    let mut seen = HashSet::new();
    let mut paths = Vec::new();

    for resource in resources {
        let uri = resource
            .get("gitFolder")
            .and_then(|gf| gf.get("folderUri"))
            .and_then(Value::as_str)
            .or_else(|| resource.get("folderUri").and_then(Value::as_str));

        let Some(uri) = uri else {
            continue;
        };
        let Some(decoded) = decode_file_uri(uri) else {
            continue;
        };
        let norm = normalize_path(&decoded);
        if norm.is_absolute() && seen.insert(norm.clone()) {
            paths.push(norm);
        }
    }

    paths
}

/// Aggregates top-level non-CLI desktop app conversations per `project_id` from SQLite.
fn read_conversation_stats(db_path: &Path) -> Result<HashMap<String, ProjectSessionStats>> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(db_path, flags)?;
    let _ = conn.busy_timeout(Duration::from_millis(200));

    let mut stmt = conn.prepare(
        "SELECT project_id, COUNT(*), MAX(last_modified_time) \
         FROM conversation_summaries \
         WHERE project_id IS NOT NULL \
           AND project_id != '' \
           AND project_id != ?1 \
           AND project_id != ?2 \
           AND COALESCE(source, '') != ?3 \
           AND COALESCE(app_data_dir, '') IN ('', 'antigravity') \
           AND COALESCE(nesting_depth, 0) = 0 \
           AND COALESCE(parent_conversation_id, '') = '' \
         GROUP BY project_id",
    )?;

    let rows = stmt.query_map(
        [
            DEFAULT_CLI_PROJECT_ID,
            OUTSIDE_OF_PROJECT_ID,
            CLI_TRAJECTORY_SOURCE,
        ],
        |row| {
            let project_id: String = row.get(0)?;
            let count: i64 = row.get(1)?;
            let last_modified: Option<String> = row.get(2)?;
            Ok((project_id, count, last_modified))
        },
    )?;

    let mut stats = HashMap::new();
    for row in rows.flatten() {
        let (project_id, count, last_modified) = row;
        let project_id = project_id.trim();
        if project_id.is_empty() {
            continue;
        }
        let session_count = count.clamp(0, u32::MAX as i64) as u32;
        let last_active = last_modified.as_deref().and_then(parse_timestamp_str);
        stats.insert(
            project_id.to_string(),
            ProjectSessionStats {
                session_count,
                last_active,
            },
        );
    }

    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    /// 使用当前平台的绝对路径验证项目注册、会话统计和筛选。
    #[test]
    fn scans_app_projects_and_enriches_with_non_cli_conversations() -> Result<()> {
        let tmp = tempdir()?;
        let projects_dir = tmp.path().join("config").join("projects");
        let app_dir = tmp.path().join("antigravity");
        fs::create_dir_all(&projects_dir)?;
        fs::create_dir_all(&app_dir)?;
        let local_uri = if cfg!(windows) {
            "file:///C:/Users/demo"
        } else {
            "file:///Users/demo"
        };
        let expected_root = decode_file_uri(local_uri).unwrap();
        let write_project = |name: &str, json: &str| {
            fs::write(
                projects_dir.join(name),
                json.replace("${LOCAL_URI}", local_uri),
            )
        };

        // Standard gitFolder project with percent-encoded UTF-8 path and custom name.
        write_project(
            "proj-1.json",
            r#"{
                "id": "proj-1",
                "name": "福建海丝后台",
                "projectResources": {
                    "resources": [
                        {
                            "gitFolder": {
                                "folderUri": "${LOCAL_URI}/%E7%A6%8F%E5%BB%BA%E6%B5%B7%E4%B8%9D-boot",
                                "allowWrite": true
                            }
                        }
                    ]
                }
            }"#,
        )?;

        // Plain non-git folderUri project with explicit updatedAt and no sessions yet.
        write_project(
            "proj-2.json",
            r#"{
                "id": "proj-2",
                "name": "Plain Notes",
                "updatedAt": "2026-05-01T12:00:00Z",
                "projectResources": {
                    "resources": [
                        {
                            "folderUri": "${LOCAL_URI}/notes"
                        }
                    ]
                }
            }"#,
        )?;

        // Multi-folder project should not overwrite each directory's display name.
        write_project(
            "proj-multi.json",
            r#"{
                "id": "proj-multi",
                "name": "Monorepo Group",
                "projectResources": {
                    "resources": [
                        { "gitFolder": { "folderUri": "${LOCAL_URI}/frontend" } },
                        { "folderUri": "${LOCAL_URI}/backend" }
                    ]
                }
            }"#,
        )?;

        // Archived, CLI placeholder, sidecar, and remote-only projects must be skipped.
        write_project(
            "archived.json",
            r#"{
                "id": "proj-archived",
                "name": "Archived",
                "archived": true,
                "projectResources": {
                    "resources": [{ "folderUri": "${LOCAL_URI}/archived" }]
                }
            }"#,
        )?;
        write_project(
            "default-cli-project.json",
            r#"{
                "id": "default-cli-project",
                "name": "CLI Project",
                "projectResources": {
                    "resources": [{ "folderUri": "${LOCAL_URI}/cli-only" }]
                }
            }"#,
        )?;
        fs::write(
            projects_dir.join("sidecar.json"),
            r#"{
                "id": "proj-sidecar",
                "name": "swarm/swarm_board",
                "projectResources": {},
                "sidecar": { "sidecarId": "swarm/swarm_board" }
            }"#,
        )?;
        fs::write(
            projects_dir.join("remote.json"),
            r#"{
                "id": "proj-remote",
                "name": "Remote",
                "projectResources": {
                    "resources": [{ "folderUri": "file://remote-host/srv/app" }]
                }
            }"#,
        )?;

        let db_path = app_dir.join("conversation_summaries.db");
        let conn = Connection::open(&db_path)?;
        conn.execute(
            "CREATE TABLE conversation_summaries (
                conversation_id TEXT PRIMARY KEY,
                last_modified_time DATETIME NOT NULL,
                workspace_uris TEXT NOT NULL DEFAULT '',
                source TEXT NOT NULL DEFAULT '',
                project_id TEXT NOT NULL DEFAULT '',
                parent_conversation_id TEXT NOT NULL DEFAULT '',
                nesting_depth INTEGER NOT NULL DEFAULT 0,
                app_data_dir TEXT NOT NULL DEFAULT ''
            )",
            [],
        )?;
        conn.execute_batch(
            "INSERT INTO conversation_summaries VALUES
                ('c1', '2026-04-01 08:00:00.123456+00:00', '[]', '', 'proj-1', '', 0, 'antigravity'),
                ('c2', '2026-04-03 09:30:00.5+00:00', '[]', '', 'proj-1', '', 0, 'antigravity'),
                ('c-sub', '2026-04-04 09:30:00+00:00', '[]', '', 'proj-1', 'c2', 1, 'antigravity'),
                ('c-cli', '2026-12-04 05:30:00+00:00', '[]', 'CORTEX_TRAJECTORY_SOURCE_CLI', 'proj-1', '', 0, 'antigravity'),
                ('c-cli-default', '2026-12-04 05:30:00+00:00', '[]', 'CORTEX_TRAJECTORY_SOURCE_CLI', 'default-cli-project', '', 0, 'antigravity'),
                ('c-outside', '2026-03-01 00:00:00+00:00', '[]', '', 'outside-of-project', '', 0, 'antigravity');",
        )?;
        drop(conn);

        let entries = scan_gemini_dir(tmp.path());
        assert_eq!(entries.len(), 4);

        let proj1 = entries
            .iter()
            .find(|e| e.path == expected_root.join("福建海丝-boot"))
            .unwrap();
        assert_eq!(proj1.display_name.as_deref(), Some("福建海丝后台"));
        assert_eq!(proj1.session_count, Some(2));
        assert_eq!(
            proj1.last_active,
            parse_timestamp_str("2026-04-03 09:30:00.5+00:00")
        );

        let proj2 = entries
            .iter()
            .find(|e| e.path == expected_root.join("notes"))
            .unwrap();
        assert_eq!(proj2.display_name.as_deref(), Some("Plain Notes"));
        assert_eq!(proj2.session_count, None);
        assert_eq!(proj2.last_active, parse_timestamp_str("2026-05-01T12:00:00Z"));

        let frontend = entries
            .iter()
            .find(|e| e.path == expected_root.join("frontend"))
            .unwrap();
        assert_eq!(frontend.display_name, None);

        let backend = entries
            .iter()
            .find(|e| e.path == expected_root.join("backend"))
            .unwrap();
        assert_eq!(backend.display_name, None);

        Ok(())
    }
}
