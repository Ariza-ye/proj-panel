use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Result;
use rusqlite::{Connection, OpenFlags};

use crate::model::{AgentKind, AgentProjectEntry};
use crate::scanner::AgentScanner;
use crate::scanner::paths::{home_dir, parse_timestamp_str};

pub struct T3CodeScanner;

impl AgentScanner for T3CodeScanner {
    /// 返回 T3 Code 对应的项目来源。
    fn agent(&self) -> AgentKind {
        AgentKind::T3Code
    }

    /// 从 T3 Code 的本地数据目录读取项目。
    fn scan(&self) -> Result<Vec<AgentProjectEntry>> {
        let configured_home = std::env::var("T3CODE_HOME").unwrap_or_default();
        let base_dir = match configured_home.trim() {
            "" => home_dir().map(|home| home.join(".t3")),
            "~" => home_dir(),
            path if path.starts_with("~/") || path.starts_with("~\\") => {
                home_dir().map(|home| home.join(&path[2..]))
            }
            path => Some(PathBuf::from(path)),
        };
        match base_dir {
            Some(dir) => scan_userdata(&dir.join("userdata")),
            None => Ok(Vec::new()),
        }
    }
}

/// 优先读取 V2 数据库，避免重复统计迁移前的项目和会话。
fn scan_userdata(userdata: &Path) -> Result<Vec<AgentProjectEntry>> {
    let current = userdata.join("statev2.sqlite");
    let (db, threads, source) = if current.is_file() {
        (
            current,
            "orchestration_v2_projection_threads",
            "T3 Code statev2.sqlite",
        )
    } else {
        let legacy = userdata.join("state.sqlite");
        if !legacy.is_file() {
            return Ok(Vec::new());
        }
        (legacy, "projection_threads", "T3 Code state.sqlite")
    };

    let connection = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    connection.busy_timeout(Duration::from_millis(200))?;
    let mut statement = connection.prepare(&format!(
        "SELECT projects.workspace_root, projects.title, projects.updated_at,
                COUNT(threads.thread_id), MAX(threads.updated_at)
         FROM projection_projects AS projects
         LEFT JOIN {threads} AS threads ON threads.project_id = projects.project_id
                                        AND threads.deleted_at IS NULL
         WHERE projects.deleted_at IS NULL
         GROUP BY projects.project_id"
    ))?;
    let rows = statement.query_map([], |row| {
        let path: String = row.get(0)?;
        let project_updated: String = row.get(2)?;
        let last_thread_update: Option<String> = row.get(4)?;
        Ok(AgentProjectEntry {
            agent: AgentKind::T3Code,
            path: path.into(),
            display_name: Some(row.get(1)?),
            last_active: parse_timestamp_str(&project_updated)
                .max(last_thread_update.as_deref().and_then(parse_timestamp_str)),
            session_count: Some(row.get(3)?),
            source: source.to_string(),
        })
    })?;

    let mut entries = Vec::new();
    for row in rows {
        let entry = row?;
        if entry.path.is_absolute() {
            entries.push(entry);
        }
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 验证旧库兼容、新库优先以及已删除记录的过滤。
    #[test]
    fn reads_current_or_legacy_projects() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let workspace = temp.path().join("workspace");
        let empty = temp.path().join("empty");
        let deleted = temp.path().join("deleted");

        for (file, threads, title) in [
            ("state.sqlite", "projection_threads", "Legacy name"),
            (
                "statev2.sqlite",
                "orchestration_v2_projection_threads",
                "Current name",
            ),
        ] {
            let connection = Connection::open(temp.path().join(file))?;
            connection.execute_batch(&format!(
                "CREATE TABLE projection_projects (
                    project_id TEXT PRIMARY KEY, workspace_root TEXT, title TEXT,
                    updated_at TEXT, deleted_at TEXT
                 );
                 CREATE TABLE {threads} (
                    thread_id TEXT PRIMARY KEY, project_id TEXT, updated_at TEXT, deleted_at TEXT
                 );
                 INSERT INTO {threads} VALUES
                    ('active', 'project', '2026-01-02T00:00:00.000Z', NULL),
                    ('deleted', 'project', '2026-01-03T00:00:00.000Z', '2026-01-03T00:00:00.000Z');"
            ))?;
            connection.execute(
                "INSERT INTO projection_projects VALUES
                    ('project', ?1, ?2, '2026-01-01T00:00:00.000Z', NULL),
                    ('empty', ?3, 'Empty', '2026-01-01T00:00:00.000Z', NULL),
                    ('deleted', ?4, 'Deleted', '2026-01-01T00:00:00.000Z', '2026-01-03T00:00:00.000Z');",
                [
                    workspace.to_str().unwrap(),
                    title,
                    empty.to_str().unwrap(),
                    deleted.to_str().unwrap(),
                ],
            )?;
            drop(connection);

            let entries = scan_userdata(temp.path())?;
            assert_eq!(entries.len(), 2);
            let project = entries
                .iter()
                .find(|entry| entry.path == workspace)
                .unwrap();
            assert_eq!(project.display_name.as_deref(), Some(title));
            assert_eq!(
                project.last_active,
                parse_timestamp_str("2026-01-02T00:00:00Z")
            );
            assert_eq!(project.session_count, Some(1));
            let empty_project = entries.iter().find(|entry| entry.path == empty).unwrap();
            assert_eq!(empty_project.session_count, Some(0));
        }
        Ok(())
    }
}
