use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde_json::Value;

use crate::model::{AgentKind, AgentProjectEntry};
use crate::scanner::AgentScanner;
use crate::scanner::paths::{file_mtime_secs, home_dir, normalize_path};

pub struct HerdrScanner;

impl AgentScanner for HerdrScanner {
    /// 返回 Herdr 的来源标识。
    fn agent(&self) -> AgentKind {
        AgentKind::Herdr
    }

    /// 只读扫描本机的 Herdr 终端版会话和桌面版工作区。
    fn scan(&self) -> Result<Vec<AgentProjectEntry>> {
        #[cfg(windows)]
        let (config_home, state_home) = (
            configured_home("APPDATA").or_else(dirs::config_dir),
            configured_home("LOCALAPPDATA").or_else(dirs::data_local_dir),
        );
        #[cfg(not(windows))]
        let (config_home, state_home) = (
            home_dir().map(|home| home.join(".config")),
            home_dir().map(|home| home.join(".local/state")),
        );

        let config_dir = configured_home("XDG_CONFIG_HOME")
            .or(config_home)
            .map(|home| home.join("herdr"));
        let state_dir = configured_home("XDG_STATE_HOME")
            .or(state_home)
            .map(|home| home.join("herdr-core"));

        Ok(scan_saved_workspaces(
            config_dir.as_deref(),
            state_dir.as_deref(),
        ))
    }
}

/// 读取非空的配置或状态根目录覆盖值。
fn configured_home(var: &str) -> Option<PathBuf> {
    env::var_os(var)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// 读取默认和命名会话，仅检查 Herdr 自己的状态目录。
fn scan_saved_workspaces(
    config_dir: Option<&Path>,
    state_dir: Option<&Path>,
) -> Vec<AgentProjectEntry> {
    let mut projects = Vec::new();
    if let Some(dir) = config_dir {
        read_workspace_file(&dir.join("session.json"), false, &mut projects);
        for session in session_dirs(&dir.join("sessions")) {
            read_workspace_file(&session.join("session.json"), false, &mut projects);
        }
    }
    if let Some(dir) = state_dir {
        for session in session_dirs(dir) {
            read_workspace_file(&session.join("docs.json"), true, &mut projects);
        }
    }
    projects
}

/// 枚举一层实体会话目录，跳过丢失或不可访问的条目。
fn session_dirs(dir: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect();
    dirs.sort_unstable();
    dirs
}

/// 只读取有效的 Herdr JSON 快照。
fn read_json(file: &Path) -> Option<Value> {
    if !file.is_file() {
        return None;
    }
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

/// 从单份快照提取工作区目录与名称，忽略无效文件及相对路径。
fn read_workspace_file(file: &Path, desktop: bool, projects: &mut Vec<AgentProjectEntry>) {
    let Some(root) = read_json(file) else {
        return;
    };
    let (workspaces, source) = if desktop {
        (
            &root["herdr-app"]["value"]["spaces"],
            "herdr-core/docs.json",
        )
    } else {
        (&root["workspaces"], "herdr/session.json")
    };
    let Some(workspaces) = workspaces.as_array() else {
        return;
    };
    let terminal_state = if desktop {
        read_json(&file.with_file_name("terminals.json"))
    } else {
        None
    };
    let terminal_dirs: HashMap<_, _> = terminal_state
        .as_ref()
        .and_then(|state| state["terminals"].as_object())
        .into_iter()
        .flat_map(|terminals| terminals.values())
        .filter_map(|terminal| {
            let address = terminal["address"].as_str()?;
            let cwd = terminal["last_cwd"]
                .as_str()
                .filter(|cwd| !cwd.is_empty())
                .or_else(|| terminal["cwd"].as_str())?;
            let path = normalize_path(Path::new(cwd));
            path.is_absolute().then_some((address, path))
        })
        .collect();
    let last_active = file_mtime_secs(file);

    for workspace in workspaces {
        let (folder, name) = if desktop {
            (workspace["folder"].as_str(), workspace["name"].as_str())
        } else {
            (
                workspace["identity_cwd"]
                    .as_str()
                    .or_else(|| legacy_workspace_cwd(workspace)),
                workspace["custom_name"].as_str(),
            )
        };
        let terminal_cwd = if desktop {
            desktop_workspace_cwd(workspace, &terminal_dirs)
        } else {
            None
        };
        let Some(mut path) = terminal_cwd.cloned().or_else(|| folder.map(PathBuf::from)) else {
            continue;
        };
        if desktop
            && let Ok(relative) = path.strip_prefix("~")
            && let Some(home) = home_dir()
        {
            path = home.join(relative);
        }
        let path = normalize_path(&path);
        if path.is_absolute() {
            projects.push(AgentProjectEntry {
                agent: AgentKind::Herdr,
                path,
                display_name: name.map(str::to_owned),
                last_active,
                session_count: None,
                source: source.to_owned(),
            });
        }
    }
}

/// 仅当工作区内所有终端窗格的目录一致时，采用实际目录。
fn desktop_workspace_cwd<'a>(
    workspace: &Value,
    terminal_dirs: &'a HashMap<&str, PathBuf>,
) -> Option<&'a PathBuf> {
    let mut nodes: Vec<_> = workspace["tabs"]
        .as_array()?
        .iter()
        .map(|tab| &tab["root"])
        .collect();
    let mut agreed_dir = None;
    while let Some(node) = nodes.pop() {
        if let Some(children) = node["children"].as_array() {
            nodes.extend(children);
        }
        if let Some(address) = node["content"]["terminal"].as_str() {
            let cwd = terminal_dirs.get(address)?;
            if agreed_dir.is_some_and(|agreed| agreed != cwd) {
                return None;
            }
            agreed_dir = Some(cwd);
        }
    }
    agreed_dir
}

/// 从旧版快照的根窗格或布局中的首个窗格取得工作区目录。
fn legacy_workspace_cwd(workspace: &Value) -> Option<&str> {
    let panes = workspace["panes"].as_object()?;
    let cwd = |id: u64| panes.get(&id.to_string())?["cwd"].as_str();
    workspace["root_pane"]
        .as_u64()
        .and_then(cwd)
        .or_else(|| first_layout_pane(&workspace["layout"]).and_then(cwd))
        .or_else(|| {
            panes
                .keys()
                .filter_map(|key| key.parse().ok())
                .min()
                .and_then(cwd)
        })
}

/// 按布局顺序找到首个窗格的编号。
fn first_layout_pane(layout: &Value) -> Option<u64> {
    layout["Pane"].as_u64().or_else(|| {
        let split = layout.get("Split")?;
        first_layout_pane(&split["first"]).or_else(|| first_layout_pane(&split["second"]))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    /// 默认及命名会话可同时导入，损坏文件不会影响其他会话。
    fn reads_current_and_legacy_tui_sessions() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let current = root.join("current");
        let legacy = root.join("legacy");
        let other_pane = root.join("other-pane");
        fs::create_dir_all(root.join("sessions/work")).unwrap();
        fs::create_dir_all(root.join("sessions/broken")).unwrap();
        fs::write(
            root.join("session.json"),
            json!({"workspaces": [
                {"identity_cwd": current, "custom_name": "Current"},
                {"identity_cwd": "relative/path"}
            ]})
            .to_string(),
        )
        .unwrap();
        fs::write(
            root.join("sessions/work/session.json"),
            json!({"workspaces": [{
                "custom_name": "Legacy",
                "layout": {"Split": {"first": {"Pane": 9}, "second": {"Pane": 2}}},
                "panes": {"2": {"cwd": other_pane}, "9": {"cwd": legacy}}
            }]})
            .to_string(),
        )
        .unwrap();
        fs::write(root.join("sessions/broken/session.json"), "{").unwrap();

        let projects = scan_saved_workspaces(Some(root), None);
        assert_eq!(projects.len(), 2);
        assert_eq!(projects[0].path, current);
        assert_eq!(projects[0].display_name.as_deref(), Some("Current"));
        assert_eq!(projects[1].path, legacy);
        assert_eq!(projects[1].display_name.as_deref(), Some("Legacy"));
    }

    #[test]
    /// 桌面版只导入 herdr-app 文档中的工作区。
    fn reads_only_desktop_workspace_document() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let project_dir = root.join("desktop");
        fs::create_dir(root.join("default")).unwrap();
        fs::write(
            root.join("default/docs.json"),
            json!({
                "herdr-app": {"version": 3, "value": {"spaces": [
                    {"folder": project_dir, "name": "Desktop"}
                ]}},
                "unrelated": {"version": 1, "value": {"spaces": [
                    {"folder": root.join("unrelated")}
                ]}}
            })
            .to_string(),
        )
        .unwrap();

        let projects = scan_saved_workspaces(None, Some(root));
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].path, project_dir);
        assert_eq!(projects[0].display_name.as_deref(), Some("Desktop"));
        assert_eq!(projects[0].source, "herdr-core/docs.json");
    }

    #[test]
    /// 工作区起始目录互换时，按关联终端的实际目录保留正确名称。
    fn matches_desktop_names_to_terminal_directories() {
        let temp = tempfile::tempdir().unwrap();
        let session = temp.path().join("default");
        let project = temp.path().join("project");
        let other = temp.path().join("other");
        fs::create_dir(&session).unwrap();
        fs::write(
            session.join("docs.json"),
            json!({"herdr-app": {"value": {"spaces": [
                {"folder": other, "name": "统一项目面板", "tabs": [
                    {"root": {"children": [
                        {"content": {"terminal": "t17"}},
                        {"children": [{"content": {"terminal": "t1j"}}]}
                    ]}}
                ]},
                {"folder": project, "name": "home", "tabs": [
                    {"root": {"content": {"terminal": "t25"}}}
                ]}
            ]}}})
            .to_string(),
        )
        .unwrap();
        fs::write(
            session.join("terminals.json"),
            json!({"terminals": {
                "43": {"address": "t17", "cwd": other, "last_cwd": project},
                "55": {"address": "t1j", "cwd": project},
                "77": {"address": "t25", "cwd": other}
            }})
            .to_string(),
        )
        .unwrap();

        let projects = scan_saved_workspaces(None, Some(temp.path()));
        assert_eq!(projects[0].path, project);
        assert_eq!(projects[0].display_name.as_deref(), Some("统一项目面板"));
        assert_eq!(projects[1].path, other);
        assert_eq!(projects[1].display_name.as_deref(), Some("home"));
    }
}
