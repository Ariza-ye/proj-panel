<p align="center">
  <img src="assets/icons/app/app-icon-light.png" alt="ProjPanel app icon" width="96">
</p>

# ProjPanel

English | [简体中文](README_zh.md)

ProjPanel is a cross-platform desktop workspace and system tray utility built with Rust and [GPUI Kit](https://gpui-kit.com). It automatically gathers projects you've opened with AI agents and editors on your machine.

<p align="center">
  <img src="screenshot/screenshot.png" alt="Screenshot of ProjPanel">
</p>

## Supported AI Agents and Editors

| Agent / IDE | Data sources |
| --- | --- |
| Claude Code | `~/.claude.json`, `~/.claude/projects/*/*.jsonl` |
| OpenAI Codex | `~/.codex/sessions/**/*.jsonl`, `~/.codex/archived_sessions/**/*.jsonl` |
| Gemini CLI | `~/.gemini/projects.json`, `~/.gemini/trustedFolders.json` |
| OpenCode | `opencode.db` (read-only SQLite), `storage/project/*.json` |
| OpenChamber | `~/.config/openchamber/settings.json`, `projects/*.json`, `sessions-directories.json`, `message-search.sqlite` (read-only SQLite) |
| T3 Code | Saved projects and thread metadata in `~/.t3/userdata/statev2.sqlite` or legacy `state.sqlite` (read-only SQLite). Uses `T3CODE_HOME` when set. **Open In** requires the `t3` command and a running T3 Code desktop app. |
| Herdr | Saved TUI workspaces in `herdr/session.json` and `herdr/sessions/*/session.json` under the config directory, and desktop workspaces in `herdr-core/*/docs.json` under the state directory (read-only) |
| Macterm | Saved local projects and workspace pane metadata in `~/Library/Application Support/Macterm/projects.json` and `workspaces_v3.json` on macOS (read-only) |
| WorkBuddy / WorkBuddy AI | Registered workspaces and session metadata in `~/.workbuddy/workbuddy.db` and `~/.workbuddy-ai/workbuddy.db` (read-only SQLite) |
| Antigravity | Registered desktop app projects in `~/.gemini/config/projects/*.json` and non-CLI conversation metadata in `~/.gemini/antigravity/conversation_summaries.db` (read-only SQLite) |
| OpenIDEA | Recent project paths, names and last opened times from `ai.l0ng.openidea/recent.json` |
| Zed | The `workspaces` table in `Zed/db/0-stable/db.sqlite` and equivalent databases for other release channels (read-only SQLite) |
| Cursor / Windsurf / VS Code / Trae / Kiro / Antigravity IDE | `User/workspaceStorage/*/workspace.json` for each editor |
| Cline / Roo Code | `User/globalStorage/*/state/taskHistory.json` in VS Code-based editors |
| JetBrains IDEs (IntelliJ IDEA / PyCharm / WebStorm / GoLand / CLion / PhpStorm / Rider / RustRover / RubyMine) | `JetBrains/<Product><Version>/options/recentProjects.xml` (also `recentSolutions.xml` for Rider) |

ProjPanel merges entries with the same normalized project path and keeps each agent's session count, data source, and last activity time.

### Herdr Desktop Spaces

A Space groups tabs and terminal panes on one machine. It has no fixed directory. Panes in the same Space can work in different directories, and multiple Spaces can use the same directory. An unnamed Space takes its name from the first terminal's current repository or directory. New tabs default to the focused pane's working directory.

ProjPanel uses the panes' saved working directory when they all agree and falls back to the Space's saved `folder` otherwise. [Herdr documentation](https://github.com/herdrdev/herdr-app/blob/master/defaults/AGENTS.md#the-model-spaces-tabs-terminals)

## Interface Features

- **Desktop window.** Move, resize, or minimize the window and switch between light and dark themes. The window has a custom title bar, a collapsible left sidebar, a main content area, a project details panel on the right, and a status bar at the bottom.
- **GPUI Kit components.** The interface uses `TitleBar`, `Sidebar`, `Input`, `TabBar`, `Button`, `Tag`, `Switch`, `Progress`, `GroupBox`, `Empty`, `StatusBar`, `Notification`, and `ScrollableElement`.
- **System tray and GPUI popover.** After you close the main window, the app stays in the system tray. Left-click the tray icon to search or filter projects by AI agent and open them in your tools with one click. The app destroys the popover and reclaims memory when it loses focus. Right-click the tray icon to reopen the main window, rescan, or quit.

## Installing on macOS

The macOS release uses an ad-hoc signature and lacks an Apple Developer ID signature and notarization. On first launch, Gatekeeper may block ProjPanel or report that it is damaged. Follow these steps only if you downloaded the app from this project's official Releases page and trust the download.

1. Open the `.dmg`, drag `ProjPanel.app` to `/Applications`, and try opening it from Finder.
2. If macOS blocks it, go to **System Settings → Privacy & Security** and click **Open Anyway** if available. Confirm when prompted. [Apple Support](https://support.apple.com/en-us/102445)
3. If macOS still reports that the app is damaged or **Open Anyway** is unavailable, remove the quarantine attribute from `ProjPanel.app` and reopen it.

   ```bash
   sudo xattr -r -d com.apple.quarantine /Applications/ProjPanel.app
   ```

## Usage

```bash
# Open the main window and register the system tray icon
cargo run

# Start in the system tray without opening the main window
cargo run -- --background

# Print scan results for troubleshooting or scripting
cargo run -- --dump
cargo run -- --json

# Package the macOS .app with light and dark icons and Assets.car
./scripts/bundle_macos.sh

# Regenerate light and dark macOS icon assets after updating icon.png
swift scripts/generate_icons.swift
```

## Keyboard Shortcuts

- `Cmd/Ctrl + R` to rescan all AI agents.
- `Esc` while the search field is focused to clear the search.
- `Cmd + Q` to quit the app.

## Adding an Agent Scanner

Add a module under `src/scanner/` that implements the `AgentScanner` trait, then register it in `ScannerRegistry::new()` in `src/scanner/mod.rs`.
