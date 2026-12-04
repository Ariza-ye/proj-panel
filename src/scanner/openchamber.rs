use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Map, Value, json};

use crate::model::{AgentKind, AgentProjectEntry};
use crate::scanner::AgentScanner;
use crate::scanner::paths::{
    app_config_dir, dedup_key, file_mtime_secs, home_dir, normalize_path, normalize_unix_timestamp,
};

const ARCHIVED_KEY_PREFIX: &str = "__archived__:";
const DEFAULT_DESKTOP_LOCAL_PORT: u16 = 57123;

/// Scans OpenChamber configuration (`settings.json`), per-project configs (`projects/*.json`),
/// session folder groupings (`sessions-directories.json`), and enriches discovered projects
/// with session counts and timestamps from `message-search.sqlite`.
pub struct OpenChamberScanner;

impl AgentScanner for OpenChamberScanner {
    fn agent(&self) -> AgentKind {
        AgentKind::OpenChamber
    }

    fn scan(&self) -> Result<Vec<AgentProjectEntry>> {
        let mut by_path: HashMap<PathBuf, AgentProjectEntry> = HashMap::new();
        for base in openchamber_config_candidates() {
            if !base.is_dir() {
                continue;
            }
            scan_openchamber_dir(&base, &mut by_path);
        }
        Ok(by_path.into_values().collect())
    }
}

fn openchamber_config_candidates() -> Vec<PathBuf> {
    let mut dirs_out = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if !dirs_out.contains(&p) {
            dirs_out.push(p);
        }
    };

    if let Some(custom) = env::var_os("OPENCHAMBER_DATA_DIR") {
        let trimmed = custom.to_string_lossy().trim().to_string();
        if !trimmed.is_empty() {
            push_unique(PathBuf::from(trimmed));
        }
    }

    if let Some(home) = home_dir() {
        push_unique(home.join(".config").join("openchamber"));
    }

    if let Some(xdg) = env::var_os("XDG_CONFIG_HOME") {
        let trimmed = xdg.to_string_lossy().trim().to_string();
        if !trimmed.is_empty() {
            push_unique(PathBuf::from(trimmed).join("openchamber"));
        }
    }

    if let Some(cfg) = app_config_dir("openchamber") {
        push_unique(cfg);
    }

    dirs_out
}

pub(crate) fn scan_openchamber_dir(base: &Path, by_path: &mut HashMap<PathBuf, AgentProjectEntry>) {
    // 1. Primary project registry: `settings.json` (`projects` array and `lastDirectory`).
    let settings_file = base.join("settings.json");
    if settings_file.is_file() {
        scan_settings_json(&settings_file, by_path);
    }

    // 2. Per-project settings files: `projects/*.json`.
    let projects_dir = base.join("projects");
    if projects_dir.is_dir() {
        scan_projects_dir(&projects_dir, by_path);
    }

    // 3. Session directory groupings: `sessions-directories.json` (`foldersMap`).
    let session_dirs_file = base.join("sessions-directories.json");
    if session_dirs_file.is_file() {
        scan_sessions_directories_json(&session_dirs_file, by_path);
    }

    // 4. Enrich discovered OpenChamber projects with session count and activity timestamps
    //    from `message-search.sqlite` without importing unrelated OpenCode global sessions.
    let search_db = base.join("message-search.sqlite");
    if search_db.is_file() && !by_path.is_empty() {
        let _ = enrich_from_message_search_db(&search_db, by_path);
    }
}

fn scan_settings_json(settings_file: &Path, by_path: &mut HashMap<PathBuf, AgentProjectEntry>) {
    let fallback_mtime = file_mtime_secs(settings_file);
    let Ok(raw) = fs::read_to_string(settings_file) else {
        return;
    };
    let Ok(root) = serde_json::from_str::<Value>(&raw) else {
        return;
    };

    if let Some(projects) = root.get("projects").and_then(|v| v.as_array()) {
        for item in projects {
            let Some(path_str) = item.get("path").and_then(|v| v.as_str()) else {
                continue;
            };
            let norm = normalize_path(Path::new(path_str));
            if !norm.is_absolute() {
                continue;
            }
            let display_name = item
                .get("label")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let last_active = item
                .get("lastOpenedAt")
                .and_then(|v| v.as_i64())
                .and_then(normalize_unix_timestamp)
                .or_else(|| {
                    item.get("addedAt")
                        .and_then(|v| v.as_i64())
                        .and_then(normalize_unix_timestamp)
                })
                .or(fallback_mtime);

            upsert_entry(
                by_path,
                norm,
                display_name,
                last_active,
                None,
                "openchamber/settings.json",
            );
        }
    }

    if let Some(last_dir) = root.get("lastDirectory").and_then(|v| v.as_str()) {
        let norm = normalize_path(Path::new(last_dir));
        if norm.is_absolute() {
            upsert_entry(
                by_path,
                norm,
                None,
                fallback_mtime,
                None,
                "openchamber/settings.json",
            );
        }
    }
}

fn scan_projects_dir(projects_dir: &Path, by_path: &mut HashMap<PathBuf, AgentProjectEntry>) {
    let Ok(entries) = fs::read_dir(projects_dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let mtime = file_mtime_secs(&path);

        let mut project_path: Option<PathBuf> = None;
        if let Ok(raw) = fs::read_to_string(&path)
            && let Ok(val) = serde_json::from_str::<Value>(&raw)
            && let Some(raw_p) = val.get("projectPath").and_then(|v| v.as_str())
        {
            let norm = normalize_path(Path::new(raw_p));
            if norm.is_absolute() {
                project_path = Some(norm);
            }
        }

        if project_path.is_none()
            && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
            && let Some(decoded) = decode_project_id_path(stem)
        {
            let norm = normalize_path(&decoded);
            if norm.is_absolute() {
                project_path = Some(norm);
            }
        }

        if let Some(norm) = project_path {
            upsert_entry(by_path, norm, None, mtime, None, "openchamber/projects");
        }
    }
}

fn scan_sessions_directories_json(
    file_path: &Path,
    by_path: &mut HashMap<PathBuf, AgentProjectEntry>,
) {
    let fallback_mtime = file_mtime_secs(file_path);
    let Ok(raw) = fs::read_to_string(file_path) else {
        return;
    };
    let Ok(root) = serde_json::from_str::<Value>(&raw) else {
        return;
    };
    let Some(folders_map) = root.get("foldersMap").and_then(|v| v.as_object()) else {
        return;
    };

    let mut sessions_by_dir: HashMap<PathBuf, (HashSet<String>, Option<i64>)> = HashMap::new();

    for (raw_key, folders_val) in folders_map {
        let dir_str = raw_key
            .strip_prefix(ARCHIVED_KEY_PREFIX)
            .unwrap_or(raw_key.as_str());
        let norm = normalize_path(Path::new(dir_str));
        if !norm.is_absolute() {
            continue;
        }

        let entry = sessions_by_dir
            .entry(norm)
            .or_insert_with(|| (HashSet::new(), None));

        if let Some(folders) = folders_val.as_array() {
            for folder in folders {
                if let Some(ts) = folder
                    .get("createdAt")
                    .and_then(|v| v.as_i64())
                    .and_then(normalize_unix_timestamp)
                    && entry.1.is_none_or(|cur| ts > cur)
                {
                    entry.1 = Some(ts);
                }
                if let Some(session_ids) = folder.get("sessionIds").and_then(|v| v.as_array()) {
                    for sid in session_ids.iter().filter_map(|v| v.as_str()) {
                        if !sid.is_empty() {
                            entry.0.insert(sid.to_string());
                        }
                    }
                }
            }
        }
    }

    for (norm, (session_ids, ts)) in sessions_by_dir {
        let count = if session_ids.is_empty() {
            None
        } else {
            Some(session_ids.len() as u32)
        };
        upsert_entry(
            by_path,
            norm,
            None,
            ts.or(fallback_mtime),
            count,
            "openchamber/sessions-directories.json",
        );
    }
}

fn enrich_from_message_search_db(
    db_path: &Path,
    by_path: &mut HashMap<PathBuf, AgentProjectEntry>,
) -> Result<()> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(db_path, flags)?;
    let _ = conn.busy_timeout(Duration::from_millis(200));

    let mut stmt = conn.prepare(
        "SELECT directory, COUNT(*), MAX(COALESCE(synced_updated_at, created_at)) \
         FROM sessions \
         WHERE directory IS NOT NULL AND directory != '' \
         GROUP BY directory",
    )?;

    let rows = stmt.query_map([], |row| {
        let dir: String = row.get(0)?;
        let count: i64 = row.get(1)?;
        let latest_ts: Option<i64> = row.get(2)?;
        Ok((dir, count, latest_ts))
    })?;

    for row in rows.flatten() {
        let (dir, count, latest_ts) = row;
        let norm = normalize_path(Path::new(&dir));
        let Some(existing) = by_path.get_mut(&norm) else {
            continue;
        };

        if let Some(ts) = latest_ts.and_then(normalize_unix_timestamp)
            && existing.last_active.is_none_or(|cur| ts > cur)
        {
            existing.last_active = Some(ts);
        }
        if count > 0 {
            let count_u32 = count.min(u32::MAX as i64) as u32;
            existing.session_count = Some(
                existing
                    .session_count
                    .map_or(count_u32, |c| c.max(count_u32)),
            );
        }
    }

    Ok(())
}

fn upsert_entry(
    by_path: &mut HashMap<PathBuf, AgentProjectEntry>,
    path: PathBuf,
    display_name: Option<String>,
    last_active: Option<i64>,
    session_count: Option<u32>,
    source: &str,
) {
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
            if let Some(n) = session_count {
                existing.session_count = Some(existing.session_count.map_or(n, |cur| cur.max(n)));
            }
        })
        .or_insert_with(|| AgentProjectEntry {
            agent: AgentKind::OpenChamber,
            path,
            display_name,
            last_active,
            session_count,
            source: source.to_string(),
        });
}

/// Returns the configured OpenChamber desktop local server port, falling back to 57123.
pub(crate) fn configured_local_port() -> u16 {
    for base in openchamber_config_candidates() {
        let settings_file = base.join("settings.json");
        let Ok(raw) = fs::read_to_string(&settings_file) else {
            continue;
        };
        let Ok(root) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        if let Some(port) = root
            .get("desktopLocalPort")
            .and_then(|v| v.as_u64())
            .and_then(|p| u16::try_from(p).ok())
            .filter(|&p| p > 0)
        {
            return port;
        }
    }
    DEFAULT_DESKTOP_LOCAL_PORT
}

/// Finds the most recently active OpenChamber session ID for `project_dir`, preferring
/// non-archived sessions from `message-search.sqlite` and falling back to
/// `sessions-directories.json`.
pub(crate) fn find_latest_session_id_for_project(project_dir: &Path) -> Option<String> {
    let target_key = dedup_key(&normalize_path(project_dir));
    for base in openchamber_config_candidates() {
        if !base.is_dir() {
            continue;
        }
        if let Some(id) = find_latest_session_id_in_dir(&base, &target_key) {
            return Some(id);
        }
    }
    None
}

pub(crate) fn find_latest_session_id_in_dir(base: &Path, target_key: &str) -> Option<String> {
    let search_db = base.join("message-search.sqlite");
    if search_db.is_file()
        && let Some(id) = find_latest_session_in_db(&search_db, target_key)
    {
        return Some(id);
    }

    let session_dirs_file = base.join("sessions-directories.json");
    if session_dirs_file.is_file()
        && let Some(id) = find_latest_session_in_dirs_json(&session_dirs_file, target_key)
    {
        return Some(id);
    }

    None
}

fn find_latest_session_in_db(db_path: &Path, target_key: &str) -> Option<String> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(db_path, flags).ok()?;
    let _ = conn.busy_timeout(Duration::from_millis(200));

    let sql_with_archived = "SELECT id, directory FROM sessions \
        WHERE directory IS NOT NULL AND directory != '' \
        ORDER BY (archived_at IS NOT NULL) ASC, COALESCE(synced_updated_at, created_at) DESC";
    let sql_legacy = "SELECT id, directory FROM sessions \
        WHERE directory IS NOT NULL AND directory != '' \
        ORDER BY COALESCE(synced_updated_at, created_at) DESC";

    let mut stmt = conn
        .prepare(sql_with_archived)
        .or_else(|_| conn.prepare(sql_legacy))
        .ok()?;
    let mut rows = stmt.query([]).ok()?;
    while let Ok(Some(row)) = rows.next() {
        let Ok(id) = row.get::<_, String>(0) else {
            continue;
        };
        let Ok(dir) = row.get::<_, String>(1) else {
            continue;
        };
        let id = id.trim();
        if id.is_empty() {
            continue;
        }
        if dedup_key(&normalize_path(Path::new(&dir))) == target_key {
            return Some(id.to_string());
        }
    }
    None
}

fn find_latest_session_in_dirs_json(path: &Path, target_key: &str) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let root = serde_json::from_str::<Value>(&raw).ok()?;
    let folders_map = root.get("foldersMap").and_then(|v| v.as_object())?;

    let mut best_active: Option<(i64, String)> = None;
    let mut best_archived: Option<(i64, String)> = None;

    for (raw_key, folders_val) in folders_map {
        let (is_archived, dir_str) = match raw_key.strip_prefix(ARCHIVED_KEY_PREFIX) {
            Some(stripped) => (true, stripped),
            None => (false, raw_key.as_str()),
        };
        if dedup_key(&normalize_path(Path::new(dir_str))) != target_key {
            continue;
        }
        let Some(folders) = folders_val.as_array() else {
            continue;
        };
        for folder in folders {
            let Some(session_ids) = folder.get("sessionIds").and_then(|v| v.as_array()) else {
                continue;
            };
            let Some(last_id) = session_ids
                .iter()
                .rev()
                .filter_map(|v| v.as_str().map(str::trim))
                .find(|s| !s.is_empty())
            else {
                continue;
            };
            let ts = folder
                .get("updatedAt")
                .or_else(|| folder.get("createdAt"))
                .and_then(|v| v.as_i64())
                .and_then(normalize_unix_timestamp)
                .unwrap_or(0);
            let slot = if is_archived {
                &mut best_archived
            } else {
                &mut best_active
            };
            if slot.as_ref().is_none_or(|(best_ts, _)| ts >= *best_ts) {
                *slot = Some((ts, last_id.to_string()));
            }
        }
    }

    best_active.or(best_archived).map(|(_, id)| id)
}

/// Ensures `project_dir` is registered and marked active in OpenChamber's `settings.json`
/// so a cold launch opens directly into that project.
pub(crate) fn ensure_active_project_in_settings(project_dir: &Path) -> std::io::Result<()> {
    let candidates = openchamber_config_candidates();
    let base = candidates
        .iter()
        .find(|dir| dir.join("settings.json").is_file())
        .or_else(|| candidates.iter().find(|dir| dir.is_dir()))
        .or_else(|| candidates.first())
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "OpenChamber config directory not found",
            )
        })?;
    fs::create_dir_all(base)?;
    upsert_active_project_in_settings_file(&base.join("settings.json"), project_dir)
}

pub(crate) fn upsert_active_project_in_settings_file(
    settings_file: &Path,
    project_dir: &Path,
) -> std::io::Result<()> {
    let norm = normalize_path(project_dir);
    let norm_str = norm.to_string_lossy().into_owned();
    let target_key = dedup_key(&norm);
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);

    let mut root = if settings_file.is_file() {
        let raw = fs::read_to_string(settings_file)?;
        serde_json::from_str::<Value>(&raw).map_err(|err| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, err.to_string())
        })?
    } else {
        Value::Object(Map::new())
    };

    let Some(obj) = root.as_object_mut() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "OpenChamber settings.json root is not an object",
        ));
    };

    let projects_entry = obj
        .entry("projects".to_string())
        .or_insert_with(|| Value::Array(Vec::new()));
    if !projects_entry.is_array() {
        *projects_entry = Value::Array(Vec::new());
    }
    let projects = projects_entry.as_array_mut().expect("projects is an array");

    let mut project_id = None;
    for item in projects.iter_mut() {
        let Some(item_obj) = item.as_object_mut() else {
            continue;
        };
        let Some(path_str) = item_obj.get("path").and_then(|v| v.as_str()) else {
            continue;
        };
        if dedup_key(&normalize_path(Path::new(path_str))) == target_key {
            let id = item_obj
                .get("id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| encode_project_id(&norm_str));
            item_obj.insert("id".to_string(), Value::String(id.clone()));
            item_obj.insert("lastOpenedAt".to_string(), json!(now_ms));
            project_id = Some(id);
            break;
        }
    }

    let active_id = match project_id {
        Some(id) => id,
        None => {
            let id = encode_project_id(&norm_str);
            projects.push(json!({
                "id": id,
                "path": norm_str,
                "addedAt": now_ms,
                "lastOpenedAt": now_ms,
            }));
            id
        }
    };

    obj.insert("activeProjectId".to_string(), Value::String(active_id));
    obj.insert("lastDirectory".to_string(), Value::String(norm_str));

    let serialized = serde_json::to_string_pretty(&root)
        .map_err(|err| std::io::Error::other(err.to_string()))?;
    let tmp_path = settings_file.with_extension(format!("json.tmp.{}", std::process::id()));
    fs::write(&tmp_path, serialized)?;
    if let Err(err) = fs::rename(&tmp_path, settings_file) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

/// Encodes a filesystem path into OpenChamber's `path_<base64url>` project identifier.
fn encode_project_id(path: &str) -> String {
    format!("path_{}", encode_base64url(path.as_bytes()))
}

fn encode_base64url(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        }
    }
    out
}

/// Decodes OpenChamber's `path_<base64url>` project identifier back to a filesystem path.
fn decode_project_id_path(id: &str) -> Option<PathBuf> {
    let encoded = id.strip_prefix("path_")?;
    let bytes = decode_base64url(encoded)?;
    let s = String::from_utf8(bytes).ok()?;
    if s.is_empty() {
        return None;
    }
    Some(PathBuf::from(s))
}

fn decode_base64url(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity((input.len() * 3) / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;

    for b in input.bytes() {
        if b == b'=' {
            break;
        }
        let val: u32 = match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'a'..=b'z' => (b - b'a' + 26) as u32,
            b'0'..=b'9' => (b - b'0' + 52) as u32,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        };
        buf = (buf << 6) | val;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }

    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn decodes_base64url_project_id() {
        let decoded = decode_project_id_path("path_L1VzZXJzL2RlbW8vYXBw").unwrap();
        assert_eq!(decoded, PathBuf::from("/Users/demo/app"));
        assert!(decode_project_id_path("other_id").is_none());
    }

    #[test]
    fn scans_settings_projects_session_dirs_and_sqlite() {
        let tmp = tempdir().unwrap();

        fs::write(
            tmp.path().join("settings.json"),
            r#"{
                "projects": [
                    {
                        "id": "path_L1VzZXJzL2RlbW8vYXBw",
                        "path": "/Users/demo/app",
                        "label": "Demo App",
                        "addedAt": 1770000000000,
                        "lastOpenedAt": 1770000500000
                    }
                ],
                "lastDirectory": "/Users/demo/recent"
            }"#,
        )
        .unwrap();

        let projects_dir = tmp.path().join("projects");
        fs::create_dir_all(&projects_dir).unwrap();
        fs::write(
            projects_dir.join("path_L1VzZXJzL2RlbW8vY29uZmln.json"),
            r#"{"projectPath": "/Users/demo/config"}"#,
        )
        .unwrap();
        // Encodes `/Users/demo/legacy` via base64url without an explicit projectPath field.
        fs::write(
            projects_dir.join("path_L1VzZXJzL2RlbW8vbGVnYWN5.json"),
            r#"{"version": 1, "scheduledTasks": []}"#,
        )
        .unwrap();

        fs::write(
            tmp.path().join("sessions-directories.json"),
            r#"{
                "version": 1,
                "foldersMap": {
                    "__archived__:/Users/demo/archived": [
                        {
                            "id": "f1",
                            "name": "root",
                            "sessionIds": ["s1", "s2", "s3"],
                            "createdAt": 1770000100000
                        }
                    ]
                }
            }"#,
        )
        .unwrap();

        let db_path = tmp.path().join("message-search.sqlite");
        let conn = Connection::open(&db_path).unwrap();
        conn.execute(
            "CREATE TABLE sessions (
                id TEXT PRIMARY KEY,
                directory TEXT NOT NULL,
                created_at INTEGER NOT NULL DEFAULT 0,
                synced_updated_at INTEGER
            )",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sessions (id, directory, created_at, synced_updated_at) VALUES
                ('s1', '/Users/demo/app', 1770000000000, 1770000900000),
                ('s2', '/Users/demo/app', 1770000100000, 1770000800000),
                ('s3', '/Users/demo/unrelated-opencode', 1770000200000, 1770000999000)",
            [],
        )
        .unwrap();
        drop(conn);

        let mut by_path = HashMap::new();
        scan_openchamber_dir(tmp.path(), &mut by_path);

        assert_eq!(by_path.len(), 5);
        assert!(!by_path.contains_key(&PathBuf::from("/Users/demo/unrelated-opencode")));

        let app = by_path.get(&PathBuf::from("/Users/demo/app")).unwrap();
        assert_eq!(app.display_name.as_deref(), Some("Demo App"));
        assert_eq!(app.session_count, Some(2));
        assert_eq!(app.last_active, Some(1_770_000_900));

        let archived = by_path.get(&PathBuf::from("/Users/demo/archived")).unwrap();
        assert_eq!(archived.session_count, Some(3));
        assert_eq!(archived.last_active, Some(1_770_000_100));

        assert!(by_path.contains_key(&PathBuf::from("/Users/demo/recent")));
        assert!(by_path.contains_key(&PathBuf::from("/Users/demo/config")));
        assert!(by_path.contains_key(&PathBuf::from("/Users/demo/legacy")));
    }

    #[test]
    fn encodes_and_decodes_project_id_round_trip() {
        let path = "/Users/ariza/work_space/项目/demo";
        let id = encode_project_id(path);
        assert!(id.starts_with("path_"));
        assert!(!id.contains('='));
        assert_eq!(decode_project_id_path(&id), Some(PathBuf::from(path)));
    }

    #[test]
    fn finds_latest_non_archived_session_and_updates_settings() {
        let tmp = tempdir().unwrap();

        let db_path = tmp.path().join("message-search.sqlite");
        let conn = Connection::open(&db_path).unwrap();
        conn.execute(
            "CREATE TABLE sessions (
                id TEXT PRIMARY KEY,
                directory TEXT NOT NULL,
                created_at INTEGER NOT NULL DEFAULT 0,
                synced_updated_at INTEGER,
                archived_at INTEGER
            )",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sessions (id, directory, created_at, synced_updated_at, archived_at) VALUES
                ('ses_archived_newer', '/Users/demo/app', 1770000000000, 1770009999000, 1770009999500),
                ('ses_active_latest', '/Users/demo/app', 1770000100000, 1770000800000, NULL),
                ('ses_active_older', '/Users/demo/app', 1770000000000, 1770000500000, NULL)",
            [],
        )
        .unwrap();
        drop(conn);

        let key = dedup_key(&normalize_path(Path::new("/Users/demo/app")));
        assert_eq!(
            find_latest_session_id_in_dir(tmp.path(), &key).as_deref(),
            Some("ses_active_latest")
        );

        let settings_file = tmp.path().join("settings.json");
        fs::write(&settings_file, r#"{"desktopLocalPort": 57123, "projects": []}"#).unwrap();
        upsert_active_project_in_settings_file(&settings_file, Path::new("/Users/demo/new-proj"))
            .unwrap();

        let updated: Value =
            serde_json::from_str(&fs::read_to_string(&settings_file).unwrap()).unwrap();
        let expected_id = encode_project_id("/Users/demo/new-proj");
        assert_eq!(
            updated.get("activeProjectId").and_then(|v| v.as_str()),
            Some(expected_id.as_str())
        );
        assert_eq!(
            updated.get("lastDirectory").and_then(|v| v.as_str()),
            Some("/Users/demo/new-proj")
        );
        assert_eq!(
            updated.get("desktopLocalPort").and_then(|v| v.as_u64()),
            Some(57123)
        );
        assert_eq!(
            updated
                .get("projects")
                .and_then(|v| v.as_array())
                .map(Vec::len),
            Some(1)
        );
    }
}
