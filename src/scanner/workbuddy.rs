use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use rusqlite::{Connection, OpenFlags};

use crate::model::{AgentKind, AgentProjectEntry};
use crate::scanner::AgentScanner;
use crate::scanner::paths::{home_dir, normalize_unix_timestamp};

/// 读取 WorkBuddy 桌面端记录的本地工作区。
pub struct WorkBuddyScanner {
    agent: AgentKind,
    data_dir: &'static str,
}

impl WorkBuddyScanner {
    pub const DOMESTIC: Self = Self {
        agent: AgentKind::WorkBuddy,
        data_dir: ".workbuddy",
    };
    pub const INTERNATIONAL: Self = Self {
        agent: AgentKind::WorkBuddyAi,
        data_dir: ".workbuddy-ai",
    };

    /// 只读查询已登记的工作区及其未删除的会话。
    fn read_db(&self, path: &Path) -> Result<Vec<AgentProjectEntry>> {
        let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        connection.busy_timeout(Duration::from_millis(200))?;
        let mut statement = connection.prepare(
            "SELECT workspaces.path, workspaces.last_opened_at, COUNT(sessions.id),
                    MAX(COALESCE(sessions.last_activity_at, sessions.updated_at))
             FROM workspaces
             LEFT JOIN sessions ON sessions.cwd = workspaces.path
                                AND sessions.deleted_at IS NULL
             GROUP BY workspaces.path, workspaces.last_opened_at",
        )?;
        let source = format!("{}/workbuddy.db", self.data_dir);
        let rows = statement.query_map([], |row| {
            let path: String = row.get(0)?;
            let last_opened: Option<i64> = row.get(1)?;
            let session_count = row.get(2)?;
            let last_activity: Option<i64> = row.get(3)?;

            Ok(AgentProjectEntry {
                agent: self.agent,
                path: path.into(),
                display_name: None,
                last_active: last_opened
                    .and_then(normalize_unix_timestamp)
                    .max(last_activity.and_then(normalize_unix_timestamp)),
                session_count: Some(session_count),
                source: source.clone(),
            })
        })?;
        let entries = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(entries
            .into_iter()
            .filter(|entry| entry.path.is_absolute())
            .collect())
    }
}

impl AgentScanner for WorkBuddyScanner {
    /// 返回当前客户端版本对应的筛选项。
    fn agent(&self) -> AgentKind {
        self.agent
    }

    /// 从当前版本的数据目录加载已保存的工作区。
    fn scan(&self) -> Result<Vec<AgentProjectEntry>> {
        let Some(home) = home_dir() else {
            return Ok(Vec::new());
        };
        let db = home.join(self.data_dir).join("workbuddy.db");
        if !db.is_file() {
            return Ok(Vec::new());
        }
        self.read_db(&db)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 确认空工作区仍会显示，同时排除已删除会话和临时任务目录。
    #[test]
    fn reads_registered_workspaces_and_live_session_counts() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let db = temp.path().join("workbuddy.db");
        let workspace = temp.path().join("workspace");
        let empty = temp.path().join("empty");
        let scratch = temp.path().join("scratch");
        let connection = Connection::open(&db)?;
        connection.execute_batch(
            "CREATE TABLE workspaces (path TEXT PRIMARY KEY, last_opened_at INTEGER NOT NULL);
             CREATE TABLE sessions (id INTEGER PRIMARY KEY, cwd TEXT, updated_at INTEGER,
                                    last_activity_at INTEGER, deleted_at INTEGER);",
        )?;
        for path in [&workspace, &empty] {
            connection.execute(
                "INSERT INTO workspaces VALUES (?1, 1700000000000)",
                [path.to_str().unwrap()],
            )?;
        }
        connection.execute(
            "INSERT INTO sessions VALUES
                (1, ?1, 1700000001000, 1700000002000, NULL),
                (2, ?1, 1700000003000, NULL, NULL),
                (3, ?1, 1700000004000, NULL, 1700000005000),
                (4, ?2, 1700000006000, NULL, NULL)",
            [workspace.to_str().unwrap(), scratch.to_str().unwrap()],
        )?;
        drop(connection);

        let entries = WorkBuddyScanner::INTERNATIONAL.read_db(&db)?;
        assert_eq!(entries.len(), 2);
        let active = entries
            .iter()
            .find(|entry| entry.path == workspace)
            .unwrap();
        assert_eq!(active.agent, AgentKind::WorkBuddyAi);
        assert_eq!(active.session_count, Some(2));
        assert_eq!(active.last_active, Some(1_700_000_003));
        let inactive = entries.iter().find(|entry| entry.path == empty).unwrap();
        assert_eq!(inactive.session_count, Some(0));
        assert_eq!(inactive.last_active, Some(1_700_000_000));
        Ok(())
    }
}
