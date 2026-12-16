<p align="center">
  <img src="assets/icons/app/app-icon-light.png" alt="ProjPanel 软件图标" width="96">
</p>

# ProjPanel

[English](README.md) | 简体中文

基于 Rust + [GPUI Kit](https://gpui-kit.com) 构建的跨平台桌面工作台与系统托盘工具，用于自动读取并汇总本机各类 AI Agent / AI IDE 加载过的项目列表。

<p align="center">
  <img src="screenshot/screenshot.png" alt="ProjPanel 软件界面截图">
</p>

## 已支持的 AI Agent 与编辑器

| Agent / IDE | 读取来源 |
| --- | --- |
| Claude Code | `~/.claude.json`、`~/.claude/projects/*/*.jsonl` |
| OpenAI Codex | `~/.codex/sessions/**/*.jsonl`、`~/.codex/archived_sessions/**/*.jsonl` |
| Gemini CLI | `~/.gemini/projects.json`、`~/.gemini/trustedFolders.json` |
| OpenCode | `opencode.db`（只读 SQLite）、`storage/project/*.json` |
| OpenChamber | `~/.config/openchamber/settings.json`、`projects/*.json`、`sessions-directories.json`、`message-search.sqlite`（只读 SQLite） |
| T3 Code | `~/.t3/userdata/statev2.sqlite` 或旧版 `state.sqlite` 中保存的项目和会话元数据（只读 SQLite）。支持 `T3CODE_HOME`。**打开方式**需要可用的 `t3` 命令及已启动的 T3 Code 桌面端。 |
| Herdr | 配置目录中 `herdr/session.json`、`herdr/sessions/*/session.json` 保存的终端版工作区，以及状态目录中 `herdr-core/*/docs.json` 保存的桌面版工作区（只读） |
| Macterm | macOS 下 `~/Library/Application Support/Macterm/projects.json` 与 `workspaces_v3.json` 中保存的本地项目及窗格元数据（只读） |
| WorkBuddy / WorkBuddy AI | `~/.workbuddy/workbuddy.db`、`~/.workbuddy-ai/workbuddy.db` 中已保存的工作区及会话元数据（只读 SQLite） |
| Antigravity | 官方桌面端注册在 `~/.gemini/config/projects/*.json` 的项目及 `~/.gemini/antigravity/conversation_summaries.db` 中的非 CLI 会话元数据（只读 SQLite） |
| OpenIDEA | 从 `ai.l0ng.openidea/recent.json` 读取最近项目路径、名称和上次打开时间 |
| Zed | `Zed/db/0-stable/db.sqlite` 等通道 `workspaces` 表（只读 SQLite） |
| Cursor / Windsurf / VS Code / Trae / Kiro / Antigravity IDE | 各应用 `User/workspaceStorage/*/workspace.json` |
| Cline / Roo Code | VS Code 系 `User/globalStorage/*/state/taskHistory.json` |
| JetBrains IDE（IntelliJ IDEA / PyCharm / WebStorm / GoLand / CLion / PhpStorm / Rider / RustRover / RubyMine） | `JetBrains/<Product><Version>/options/recentProjects.xml`（Rider 含 `recentSolutions.xml`） |

所有扫描器结果按归一化路径自动去重合并，保留各 Agent 的会话数、数据来源与最近活跃时间。

### Herdr 桌面版 Spaces

Space 用来组织同一台机器上的标签页和终端窗格，不绑定固定目录。同一个 Space 里的窗格可以在不同目录工作，同一个目录也可以在多个 Space 中打开。未手动命名的 Space 会跟随第一个终端当前所在的仓库或目录命名，新标签页默认从当前聚焦窗格的工作目录启动。

ProjPanel 优先使用所有终端窗格一致的已保存工作目录，否则使用 Space 保存的 `folder`。参见 [Herdr 官方说明](https://github.com/herdrdev/herdr-app/blob/master/defaults/AGENTS.md#the-model-spaces-tabs-terminals)。

## 界面特性

- **标准桌面窗口**：带自定义 `TitleBar`、可折叠左侧 `Sidebar`、主内容区、右侧项目详情面板与底部 `StatusBar`，支持拖动、调整尺寸、最小化及亮/暗主题切换。
- **GPUI Kit 组件体系**：全面采用 `TitleBar`、`Sidebar`、`Input`、`TabBar`、`Button`、`Tag`、`Switch`、`Progress`、`GroupBox`、`Empty`、`StatusBar`、`Notification` 与 `ScrollableElement`。
- **托盘常驻与 GPUI 弹出面板**：关闭主窗口后自动驻留系统状态栏，左键点击状态栏图标弹出 GPUI 绘制的快捷项目列表（支持即时搜索、AI Agent 筛选与多工具一键打开），失去焦点后自动销毁弹窗并主动回收进程内存；右键可快速打开主窗口、重新扫描或退出。

## macOS 安装

macOS 发布包使用临时签名（ad-hoc），没有 Apple Developer ID 签名，也未经过 Apple 公证。首次打开时，Gatekeeper 可能拦截 ProjPanel，或提示「应用已损坏」。请仅在确认应用来自本项目的官方 Releases 页面且信任下载内容后操作。

1. 打开 `.dmg`，将 `ProjPanel.app` 拖入 `/Applications`，然后从访达尝试打开。
2. 若被拦截，进入 **系统设置 → 隐私与安全性**，如有 **仍要打开** 按钮，点击并确认。参见 [Apple 支持](https://support.apple.com/zh-cn/102445)。
3. 如果仍提示「应用已损坏」，或没有显示 **仍要打开**，在终端移除 `ProjPanel.app` 的隔离属性，再重新打开应用。

   ```bash
   sudo xattr -r -d com.apple.quarantine /Applications/ProjPanel.app
   ```

## 运行方式

```bash
# 启动桌面主窗口（同时注册系统托盘图标）
cargo run

# 仅在后台状态栏静默启动
cargo run -- --background

# 命令行直接查看扫描与汇总结果（便于排查或脚本集成）
cargo run -- --dump
cargo run -- --json

# 打包 macOS .app 应用（内置亮色 / 暗色 App 图标及 Assets.car）
./scripts/bundle_macos.sh

# 如更新了根目录 icon.png，重新裁剪并生成亮色 / 暗色 macOS 图标资源
swift scripts/generate_icons.swift
```

## 快捷键

- `Cmd/Ctrl + R`：重新扫描所有 AI Agent
- `Esc`（搜索框内）：一键清空搜索条件
- `Cmd + Q`：退出应用

## 扩展新的 Agent 扫描器

在 `src/scanner/` 下新增模块并实现 `AgentScanner` trait，然后在 `src/scanner/mod.rs` 的 `ScannerRegistry::new()` 中注册即可。
