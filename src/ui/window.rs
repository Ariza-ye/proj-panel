use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{Datelike, Duration, Local, NaiveDate, TimeZone, Utc};
use gpui_kit::assets::IconName as LucideIconName;
use gpui_kit::component::button::{Button, ButtonVariants, DropdownButton};
use gpui_kit::component::empty::{
    Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle,
};
use gpui_kit::component::group_box::{GroupBox, GroupBoxVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::progress::Progress;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::separator::Separator;
use gpui_kit::component::sidebar::{
    Sidebar, SidebarCollapsible, SidebarGroup, SidebarMenu, SidebarMenuItem, SidebarToggleButton,
};
use gpui_kit::component::status_bar::StatusBar;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme, ColorName, Icon, IconName, Side, Sizable, TitleBar, WindowExt, h_flex, v_flex,
};
use gpui_kit::{
    Anchor, App, ClipboardItem, Context, Entity, FontWeight, MouseButton, ScrollStrategy,
    SharedString, StyleRefinement, Subscription, Task, UniformListScrollHandle, WeakEntity, Window,
    div, prelude::*, px, rems, uniform_list,
};

#[cfg(target_os = "macos")]
use crate::app_icon::apply_dock_visibility;
use crate::config::{
    AppConfig, DEFAULT_THEME_ID, DEFAULT_UI_FONT_SIZE, MAX_UI_FONT_SIZE, MIN_UI_FONT_SIZE,
    ThemeAppearance, UpdateCheckFrequency,
};
use crate::i18n::{self, Language};
use crate::launcher::{
    DetectedLauncher, LauncherKind, detect_installed_launchers, open_project_with,
    partition_launchers_for_project, resolve_primary_launcher,
};
use crate::memory::{current_process_memory_bytes, format_memory_bytes, trim_process_memory};
use crate::model::{AgentKind, AggregatedProject, ScanReport};
use crate::scanner::ScannerRegistry;
use crate::scanner::paths::{dedup_key, open_in_file_manager};
use crate::ui::icons::{agent_icon, launcher_icon};
use crate::ui::settings::open_settings_dialog;
use crate::ui::theme::{
    agent_accent, apply_theme_from_config, apply_ui_typography, heat_level_color,
    sync_system_appearance_if_following,
};
use crate::update::{
    APP_VERSION, ReleaseInfo, UpdateCheckOutcome, UpdateCheckState, check_github_latest_release,
};

const MAX_ROW_AGENT_ICONS: usize = 4;
const SIDEBAR_WIDTH: f32 = 200.0;
const DETAIL_WIDTH: f32 = 320.0;
const PROJECT_ROW_GROUP: &str = "project-row";
const HEATMAP_WEEKS: usize = 24;
const HEATMAP_DAYS: usize = 7;
const MEMORY_POLL_INTERVAL_SECS: u64 = 3;
const UPDATE_POLL_INTERVAL_SECS: u64 = 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveView {
    Projects,
    Activity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SortBy {
    LastActive,
    Name,
    AgentCount,
}

impl SortBy {
    /// 工具栏与排序菜单共用同一个本地化名称。
    fn label(self) -> &'static str {
        match self {
            Self::LastActive => tr!("最近活跃", "Last active"),
            Self::Name => tr!("名称", "Name"),
            Self::AgentCount => tr!("Agent 数", "Agent count"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpenButtonStyle {
    Compact,
    Row,
    Detail,
}

/// Precomputed per-project strings and lowercase search keys derived once per scan report.
struct CachedProject {
    name: SharedString,
    name_lower: String,
    search_names_lower: String,
    display_path: SharedString,
    display_path_lower: String,
    full_path: SharedString,
    stable_key: SharedString,
    agent_search_lower: String,
    fallback_date: SharedString,
}

impl CachedProject {
    fn from_project(proj: &AggregatedProject) -> Self {
        let mut agent_search_lower = String::new();
        for usage in &proj.agents {
            agent_search_lower.push_str(&usage.agent.display_name().to_lowercase());
            agent_search_lower.push(' ');
            agent_search_lower.push_str(&usage.agent.short_label().to_lowercase());
            agent_search_lower.push(' ');
        }

        let mut search_names_lower = proj.name.to_lowercase();
        search_names_lower.push(' ');
        search_names_lower.push_str(&proj.default_name.to_lowercase());
        if let Some(custom) = &proj.custom_name {
            search_names_lower.push(' ');
            search_names_lower.push_str(&custom.to_lowercase());
        }
        for ext in &proj.external_names {
            search_names_lower.push(' ');
            search_names_lower.push_str(&ext.name.to_lowercase());
        }

        let fallback_date = proj
            .last_active
            .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
            .map(|dt| SharedString::from(dt.with_timezone(&Local).format("%Y-%m-%d").to_string()))
            .unwrap_or_else(|| SharedString::from(tr!("较早", "Earlier")));

        Self {
            name: SharedString::from(proj.name.clone()),
            name_lower: proj.name.to_lowercase(),
            search_names_lower,
            display_path: SharedString::from(proj.display_path.clone()),
            display_path_lower: proj.display_path.to_lowercase(),
            full_path: SharedString::from(proj.path.to_string_lossy().into_owned()),
            stable_key: SharedString::from(dedup_key(&proj.path)),
            agent_search_lower,
            fallback_date,
        }
    }
}

#[derive(Default)]
struct DashboardMetrics {
    existing_count: usize,
    missing_count: usize,
}

struct HeatmapCache {
    start_day: NaiveDate,
    counts_by_day: HashMap<NaiveDate, u32>,
    active_days: usize,
    max_daily: u32,
}

impl HeatmapCache {
    fn from_report(report: &ScanReport) -> Self {
        let today = Utc::now().date_naive();
        let total_days = (HEATMAP_WEEKS * HEATMAP_DAYS) as i64;
        let start_day = today - Duration::days(total_days - 1);

        let mut counts_by_day: HashMap<NaiveDate, u32> = HashMap::new();
        for proj in &report.projects {
            for usage in &proj.agents {
                if let Some(ts) = usage.last_active
                    && let Some(dt) = Utc.timestamp_opt(ts, 0).single()
                {
                    let date = dt.date_naive();
                    if date >= start_day && date <= today {
                        *counts_by_day.entry(date).or_insert(0) += 1;
                    }
                }
            }
        }

        let active_days = counts_by_day.len();
        let max_daily = counts_by_day.values().copied().max().unwrap_or(1).max(1);

        Self {
            start_day,
            counts_by_day,
            active_days,
            max_daily,
        }
    }
}

pub type StateChangedCallback =
    Arc<dyn Fn(Arc<ScanReport>, Arc<Vec<DetectedLauncher>>, bool, &mut App) + Send + Sync>;
pub type LanguageChangedCallback = Arc<dyn Fn(&mut App) + Send + Sync>;
pub type LauncherUsedCallback = Arc<dyn Fn(PathBuf, LauncherKind, &mut App) + Send + Sync>;

/// Callbacks notifying application-level state (such as the system tray) about window updates.
#[derive(Clone, Default)]
pub struct ProjectWindowCallbacks {
    pub on_state_changed: Option<StateChangedCallback>,
    pub on_launcher_used: Option<LauncherUsedCallback>,
    pub on_language_changed: Option<LanguageChangedCallback>,
}

/// Main desktop window built with GPUI Kit components.
pub struct ProjectWindow {
    report: Arc<ScanReport>,
    app_config: AppConfig,
    cached_projects: Vec<CachedProject>,
    metrics: DashboardMetrics,
    active_agents: Vec<(AgentKind, usize)>,
    heatmap_cache: HeatmapCache,
    filtered_indices: Vec<usize>,
    list_scroll_handle: UniformListScrollHandle,
    launchers: Arc<Vec<DetectedLauncher>>,
    project_launcher_prefs: HashMap<PathBuf, LauncherKind>,
    last_launcher: Option<LauncherKind>,
    loading: bool,
    refresh_pending: bool,
    memory_usage_text: Option<SharedString>,
    _memory_monitor_task: Task<()>,
    update_state: UpdateCheckState,
    notified_update_tag: Option<String>,
    _update_scheduler_task: Task<()>,
    search_input: Entity<InputState>,
    rename_input: Entity<InputState>,
    editing_project_path: Option<PathBuf>,
    query: String,
    active_view: ActiveView,
    selected_agent: Option<AgentKind>,
    selected_project_path: Option<PathBuf>,
    show_missing: bool,
    sort_by: SortBy,
    sidebar_collapsed: bool,
    _subscriptions: Vec<Subscription>,
    callbacks: ProjectWindowCallbacks,
}

impl ProjectWindow {
    pub fn new(
        initial_report: Arc<ScanReport>,
        initial_launchers: Arc<Vec<DetectedLauncher>>,
        initial_launcher_prefs: HashMap<PathBuf, LauncherKind>,
        initial_last_launcher: Option<LauncherKind>,
        callbacks: ProjectWindowCallbacks,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let app_config = AppConfig::load();
        apply_theme_from_config(&app_config, Some(window), cx);
        let search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr!(
                    "搜索项目、路径或工具…",
                    "Search projects, paths or tools…"
                ))
                .clean_on_escape()
        });
        let rename_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr!(
                "输入自定义名称，留空恢复默认",
                "Enter a custom name, leave empty to restore default"
            ))
        });

        let search_sub = cx.subscribe_in(&search_input, window, |this, state, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                let next_query = state.read(cx).value().to_string();
                if next_query != this.query {
                    this.query = next_query;
                    this.rebuild_filtered(true);
                    cx.notify();
                }
            }
        });

        let rename_sub = cx.subscribe_in(&rename_input, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.commit_rename(window, cx);
            }
        });

        let appearance_sub = window.observe_window_appearance(|window, cx| {
            sync_system_appearance_if_following(Some(window), cx);
        });

        let empty_report = Arc::new(ScanReport::default());
        let heatmap_cache = HeatmapCache::from_report(&empty_report);
        let memory_usage_text = sample_memory_usage_text();
        let memory_monitor_task = cx.spawn(async move |this, cx| {
            // Reclaim temporary startup allocation fragments shortly after initial layout settles.
            cx.background_executor()
                .timer(std::time::Duration::from_millis(800))
                .await;
            trim_process_memory();
            let initial_after_trim = sample_memory_usage_text();
            if this
                .update(cx, |panel, cx| {
                    if panel.memory_usage_text != initial_after_trim {
                        panel.memory_usage_text = initial_after_trim;
                        cx.notify();
                    }
                })
                .is_err()
            {
                return;
            }

            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(MEMORY_POLL_INTERVAL_SECS))
                    .await;
                let next = sample_memory_usage_text();
                let updated = this.update(cx, |panel, cx| {
                    if panel.memory_usage_text != next {
                        panel.memory_usage_text = next;
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    break;
                }
            }
        });

        let update_scheduler_task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(2))
                .await;
            let mut is_startup = true;
            loop {
                let now = Utc::now().timestamp();
                let res = this.update_in(cx, |panel, window, cx| {
                    if panel.app_config.should_auto_check_updates(now, is_startup) {
                        panel.trigger_update_check(false, window, cx);
                    }
                });
                if res.is_err() {
                    break;
                }
                is_startup = false;
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(UPDATE_POLL_INTERVAL_SECS))
                    .await;
            }
        });

        let mut view = Self {
            report: empty_report,
            app_config,
            cached_projects: Vec::new(),
            metrics: DashboardMetrics::default(),
            active_agents: Vec::new(),
            heatmap_cache,
            filtered_indices: Vec::new(),
            list_scroll_handle: UniformListScrollHandle::new(),
            launchers: initial_launchers,
            project_launcher_prefs: initial_launcher_prefs,
            last_launcher: initial_last_launcher,
            loading: false,
            refresh_pending: false,
            memory_usage_text,
            _memory_monitor_task: memory_monitor_task,
            update_state: UpdateCheckState::Idle,
            notified_update_tag: None,
            _update_scheduler_task: update_scheduler_task,
            search_input,
            rename_input,
            editing_project_path: None,
            query: String::new(),
            active_view: ActiveView::Projects,
            selected_agent: None,
            selected_project_path: None,
            show_missing: false,
            sort_by: SortBy::LastActive,
            sidebar_collapsed: false,
            _subscriptions: vec![search_sub, rename_sub, appearance_sub],
            callbacks,
        };
        view.apply_report(initial_report);
        view.trigger_refresh(cx);
        view
    }

    /// 打开设置弹窗。
    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        open_settings_dialog(
            cx.entity(),
            self.app_config.ui_font_family.as_deref(),
            window,
            cx,
        );
    }

    pub(crate) fn app_config(&self) -> &AppConfig {
        &self.app_config
    }

    pub(crate) fn update_state(&self) -> &UpdateCheckState {
        &self.update_state
    }

    pub(crate) fn agent_project_count(&self, agent: AgentKind) -> usize {
        self.report
            .agent_summaries
            .iter()
            .find(|summary| summary.agent == agent)
            .map(|summary| summary.project_count)
            .unwrap_or(0)
    }

    /// 切换配色主题并保存配置。
    pub(crate) fn set_theme_name(
        &mut self,
        theme_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = (theme_id != DEFAULT_THEME_ID).then(|| theme_id.to_string());
        if self.app_config.theme_name == next {
            return;
        }
        self.app_config.theme_name = next;
        apply_theme_from_config(&self.app_config, Some(window), cx);
        self.save_config_or_notify(window, cx);
        cx.notify();
    }

    /// 切换浅色、深色或跟随系统外观并保存配置。
    pub(crate) fn set_theme_appearance(
        &mut self,
        appearance: ThemeAppearance,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_config.theme_appearance == appearance {
            return;
        }
        self.app_config.theme_appearance = appearance;
        apply_theme_from_config(&self.app_config, Some(window), cx);
        self.save_config_or_notify(window, cx);
        cx.notify();
    }

    /// 更新界面基准字号并保存配置。
    pub(crate) fn set_ui_font_size(
        &mut self,
        size: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let clamped = size.clamp(MIN_UI_FONT_SIZE, MAX_UI_FONT_SIZE);
        let next = (clamped != DEFAULT_UI_FONT_SIZE).then_some(clamped);
        if self.app_config.ui_font_size == next {
            return;
        }
        self.app_config.ui_font_size = next;
        self.apply_and_save_typography(window, cx);
        cx.notify();
    }

    /// 更新界面字体族并保存配置。
    pub(crate) fn set_ui_font_family(
        &mut self,
        family: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_config.ui_font_family == family {
            return;
        }
        self.app_config.ui_font_family = family;
        self.apply_and_save_typography(window, cx);
        cx.notify();
    }

    /// 更新应用界面文字样式并保存用户偏好。
    fn apply_and_save_typography(&self, window: &mut Window, cx: &mut Context<Self>) {
        apply_ui_typography(&self.app_config, cx);
        self.save_config_or_notify(window, cx);
    }

    /// 切换 macOS Dock 栏图标的显示状态并保存配置。
    #[cfg(target_os = "macos")]
    pub(crate) fn set_hide_dock_icon(
        &mut self,
        hidden: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_config.hide_dock_icon == hidden {
            return;
        }
        self.app_config.hide_dock_icon = hidden;
        self.save_config_or_notify(window, cx);
        apply_dock_visibility(hidden, cx.theme().is_dark());
        cx.activate(true);
        window.activate_window();
        cx.notify();
    }

    /// 切换是否自动检测更新并保存配置。
    pub(crate) fn set_auto_check_updates(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_config.auto_check_updates == enabled {
            return;
        }
        self.app_config.auto_check_updates = enabled;
        self.save_config_or_notify(window, cx);
        cx.notify();
    }

    /// 设置自动更新检测频率并保存配置。
    pub(crate) fn set_update_check_frequency(
        &mut self,
        frequency: UpdateCheckFrequency,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_config.update_check_frequency == frequency {
            return;
        }
        self.app_config.update_check_frequency = frequency;
        self.save_config_or_notify(window, cx);
        cx.notify();
    }

    /// 触发 GitHub Release 更新检测，手动触发时向用户反馈完整结果。
    pub(crate) fn trigger_update_check(
        &mut self,
        manual: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.update_state, UpdateCheckState::Checking) {
            return;
        }
        let previous_state = self.update_state.clone();
        self.update_state = UpdateCheckState::Checking;
        cx.notify();

        let task = cx
            .background_executor()
            .spawn(async move { check_github_latest_release() });

        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |panel, window, cx| match result {
                Ok(UpdateCheckOutcome::UpdateAvailable {
                    release,
                    checked_at,
                }) => {
                    panel.app_config.last_update_check_at = Some(checked_at);
                    if let Err(err) = panel.app_config.save() {
                        eprintln!("warning: failed to persist update check timestamp: {err}");
                    }
                    let should_notify = manual
                        || panel.notified_update_tag.as_deref() != Some(release.tag_name.as_str());
                    panel.update_state = UpdateCheckState::Available(release.clone());
                    if should_notify {
                        panel.notified_update_tag = Some(release.tag_name.clone());
                        panel.push_update_available_notification(&release, window, cx);
                    }
                    cx.notify();
                }
                Ok(UpdateCheckOutcome::UpToDate { checked_at, .. }) => {
                    panel.app_config.last_update_check_at = Some(checked_at);
                    if let Err(err) = panel.app_config.save() {
                        eprintln!("warning: failed to persist update check timestamp: {err}");
                    }
                    panel.update_state = UpdateCheckState::UpToDate { checked_at };
                    if manual {
                        window.push_notification(
                            Notification::success(tr_fmt!(
                                "当前已是最新版本 {APP_VERSION}",
                                "You are up to date ({APP_VERSION})"
                            )),
                            cx,
                        );
                    }
                    cx.notify();
                }
                Err(err) => {
                    if manual {
                        let msg = format!("{err:#}");
                        panel.update_state = UpdateCheckState::Failed(msg.clone());
                        window.push_notification(
                            Notification::error(tr_fmt!(
                                "检查更新失败：{msg}",
                                "Failed to check for updates: {msg}"
                            )),
                            cx,
                        );
                    } else {
                        eprintln!("warning: automatic update check failed: {err:#}");
                        panel.update_state = previous_state;
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// 推送新版本通知并提供跳转到 GitHub Release 的按钮。
    fn push_update_available_notification(
        &self,
        release: &ReleaseInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tag = release.tag_name.clone();
        let release_url = release.html_url.clone();
        window.push_notification(
            Notification::info(tr_fmt!(
                "发现新版本 {tag}（当前 {APP_VERSION}），可前往 GitHub Release 下载。",
                "Version {tag} is available (current {APP_VERSION}). Open GitHub Release to download."
            ))
            .title(tr!("发现新版本", "Update available"))
            .action(move |_, _, _| {
                let url = release_url.clone();
                Button::new("toast-open-release")
                    .primary()
                    .small()
                    .icon(LucideIconName::ExternalLink)
                    .label(tr!("前往 Release", "Open Release"))
                    .on_click(move |_, _, cx| {
                        cx.open_url(&url);
                    })
            }),
            cx,
        );
    }

    /// 切换并保存界面语言，刷新依赖语言的内容。
    pub(crate) fn set_language(
        &mut self,
        lang: Language,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if i18n::current() == lang && self.app_config.language == lang {
            return;
        }
        i18n::set_current(lang);
        self.app_config.language = lang;
        self.save_config_or_notify(window, cx);

        self.search_input.update(cx, |input, cx| {
            input.set_placeholder(
                tr!("搜索项目、路径或工具…", "Search projects, paths or tools…"),
                window,
                cx,
            );
        });
        self.rename_input.update(cx, |input, cx| {
            input.set_placeholder(
                tr!(
                    "输入自定义名称，留空恢复默认",
                    "Enter a custom name, leave empty to restore default"
                ),
                window,
                cx,
            );
        });
        self.apply_report(self.report.clone());
        if let Some(cb) = self.callbacks.on_language_changed.clone() {
            cb(cx);
        }
        cx.notify();
    }

    /// Selects and scrolls to the given project in the main projects view, clearing blocking filters.
    pub fn focus_project(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.active_view = ActiveView::Projects;
        self.editing_project_path = None;

        if let Some(proj) = self.report.projects.iter().find(|p| p.path == path) {
            if !proj.exists {
                self.show_missing = true;
            }
            if self.selected_agent.is_some_and(|a| !proj.has_agent(a)) {
                self.selected_agent = None;
            }
        }
        if !self.query.is_empty() {
            self.query.clear();
            self.search_input.update(cx, |input, cx| {
                input.set_value("", window, cx);
            });
        }

        self.selected_project_path = Some(path.clone());
        self.rebuild_filtered(false);

        if let Some(filtered_pos) = self.filtered_indices.iter().position(|&idx| {
            self.report
                .projects
                .get(idx)
                .is_some_and(|p| p.path == path)
        }) {
            self.list_scroll_handle
                .scroll_to_item_strict(filtered_pos, ScrollStrategy::Center);
        }
        cx.notify();
    }

    /// Syncs a launcher selection made outside the main window (for example from the tray menu).
    pub fn record_launcher_preference(
        &mut self,
        path: PathBuf,
        launcher: LauncherKind,
        cx: &mut Context<Self>,
    ) {
        self.project_launcher_prefs.insert(path, launcher);
        self.last_launcher = Some(launcher);
        cx.notify();
    }

    /// Rebuilds precomputed caches whenever a new scan report arrives.
    fn apply_report(&mut self, report: Arc<ScanReport>) {
        let mut existing_count = 0usize;
        let mut missing_count = 0usize;
        for proj in &report.projects {
            if proj.exists {
                existing_count += 1;
            } else {
                missing_count += 1;
            }
        }

        let mut active_agents: Vec<(AgentKind, usize)> = report
            .agent_summaries
            .iter()
            .filter(|s| s.project_count > 0)
            .map(|s| (s.agent, s.project_count))
            .collect();
        active_agents.sort_by(|a, b| b.1.cmp(&a.1));

        self.cached_projects = report
            .projects
            .iter()
            .map(CachedProject::from_project)
            .collect();
        self.metrics = DashboardMetrics {
            existing_count,
            missing_count,
        };
        self.active_agents = active_agents;
        self.heatmap_cache = HeatmapCache::from_report(&report);
        self.report = report;

        if let Some(selected) = &self.selected_project_path
            && !self.report.projects.iter().any(|p| &p.path == selected)
        {
            self.selected_project_path = None;
        }
        if let Some(editing) = &self.editing_project_path
            && !self.report.projects.iter().any(|p| &p.path == editing)
        {
            self.editing_project_path = None;
        }

        self.rebuild_filtered(false);
    }

    /// Recomputes the filtered and sorted index list when query, filters, sort order, or report change.
    fn rebuild_filtered(&mut self, reset_scroll: bool) {
        let q = self.query.trim().to_lowercase();
        let projects = &self.report.projects;
        let cached = &self.cached_projects;

        let mut indices: Vec<usize> = (0..projects.len())
            .filter(|&i| {
                let proj = &projects[i];
                if !self.show_missing && !proj.exists {
                    return false;
                }
                if let Some(agent) = self.selected_agent
                    && !proj.has_agent(agent)
                {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                let meta = &cached[i];
                meta.search_names_lower.contains(&q)
                    || meta.display_path_lower.contains(&q)
                    || meta.agent_search_lower.contains(&q)
            })
            .collect();

        match self.sort_by {
            SortBy::LastActive => indices.sort_by(|&a, &b| {
                projects[b]
                    .last_active
                    .cmp(&projects[a].last_active)
                    .then_with(|| cached[a].name_lower.cmp(&cached[b].name_lower))
            }),
            SortBy::Name => {
                indices.sort_by(|&a, &b| cached[a].name_lower.cmp(&cached[b].name_lower))
            }
            SortBy::AgentCount => indices.sort_by(|&a, &b| {
                projects[b]
                    .agents
                    .len()
                    .cmp(&projects[a].agents.len())
                    .then_with(|| projects[b].last_active.cmp(&projects[a].last_active))
            }),
        }

        self.filtered_indices = indices;
        if reset_scroll && !self.filtered_indices.is_empty() {
            self.list_scroll_handle
                .scroll_to_item_strict(0, ScrollStrategy::Top);
        }
    }

    /// Triggers an asynchronous background scan across all registered AI agent scanners and launchers.
    pub fn trigger_refresh(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        if let Some(cb) = self.callbacks.on_state_changed.clone() {
            let report = self.report.clone();
            let launchers = self.launchers.clone();
            cx.defer(move |cx| {
                cb(report, launchers, true, cx);
            });
        }
        cx.notify();

        let scan_config = self.app_config.clone();
        let task = cx.background_executor().spawn(async move {
            let report = Arc::new(ScannerRegistry::new().scan_all_with_config(&scan_config));
            let launchers = Arc::new(detect_installed_launchers());
            trim_process_memory();
            (report, launchers)
        });

        cx.spawn(async move |this, cx| {
            let (report, launchers) = task.await;
            let _ = this.update(cx, |panel, cx| {
                panel.launchers = launchers.clone();
                panel.loading = false;
                panel.memory_usage_text = sample_memory_usage_text();
                panel.apply_report(report.clone());
                if let Some(cb) = &panel.callbacks.on_state_changed {
                    cb(report, launchers, false, cx);
                }
                if panel.refresh_pending {
                    panel.refresh_pending = false;
                    panel.trigger_refresh(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Starts a rescan, or queues one to run right after the in-flight scan finishes.
    fn request_refresh(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            self.refresh_pending = true;
        } else {
            self.trigger_refresh(cx);
        }
    }

    /// Persists the configuration and reports a failure as a notification.
    fn save_config_or_notify(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(err) = self.app_config.save() {
            window.push_notification(
                Notification::error(tr_fmt!(
                    "保存设置失败：{err}",
                    "Failed to save settings: {err}"
                )),
                cx,
            );
        }
    }

    /// Enables or disables scanning and display of an agent, then rescans.
    pub(crate) fn set_agent_enabled(
        &mut self,
        agent: AgentKind,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.app_config.set_agent_enabled(agent, enabled) {
            return;
        }
        if !enabled && self.selected_agent == Some(agent) {
            self.selected_agent = None;
        }
        self.save_config_or_notify(window, cx);
        self.request_refresh(cx);
        cx.notify();
    }

    /// 批量启用或禁用全部软件来源并触发重新扫描。
    pub(crate) fn set_all_agents_enabled(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.app_config.set_all_agents_enabled(enabled) {
            return;
        }
        if !enabled {
            self.selected_agent = None;
        }
        self.save_config_or_notify(window, cx);
        self.request_refresh(cx);
        cx.notify();
    }

    /// Hides a project from the list and records it in the hidden list.
    fn hide_project(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let name = self
            .report
            .projects
            .iter()
            .find(|p| p.path == path)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        if !self.app_config.hide_project(&path) {
            return;
        }
        self.save_config_or_notify(window, cx);

        let mut updated = (*self.report).clone();
        updated.remove_project(&path);
        let report_arc = Arc::new(updated);
        self.apply_report(report_arc.clone());
        if let Some(cb) = &self.callbacks.on_state_changed {
            cb(report_arc, self.launchers.clone(), self.loading, cx);
        }
        window.push_notification(
            Notification::success(tr_fmt!(
                "已隐藏项目：{name}（可在设置中取消隐藏）",
                "Project hidden: {name} (can be unhidden in Settings)"
            )),
            cx,
        );
        cx.notify();
    }

    /// Removes a project from the hidden list and rescans to bring it back.
    pub(crate) fn unhide_project(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.app_config.unhide_project_key(key) {
            return;
        }
        self.save_config_or_notify(window, cx);
        self.request_refresh(cx);
        cx.notify();
    }

    /// 清空全部隐藏项目并重新扫描以恢复显示。
    pub(crate) fn unhide_all_projects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.app_config.unhide_all_projects() {
            return;
        }
        self.save_config_or_notify(window, cx);
        self.request_refresh(cx);
        cx.notify();
    }

    /// Opens inline custom name editing for the specified project in the detail panel.
    fn begin_rename(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let initial_value = self
            .report
            .projects
            .iter()
            .find(|p| p.path == path)
            .and_then(|p| p.custom_name.clone())
            .unwrap_or_default();

        self.selected_project_path = Some(path.clone());
        self.editing_project_path = Some(path);
        self.rename_input.update(cx, |input, cx| {
            input.set_value(initial_value, window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    /// Exits inline custom name editing without saving changes.
    fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        if self.editing_project_path.take().is_some() {
            cx.notify();
        }
    }

    /// Saves the current value in the rename input for the project being edited.
    fn commit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.editing_project_path.clone() else {
            return;
        };
        let value = self.rename_input.read(cx).value().to_string();
        self.save_custom_name(&path, Some(value.as_str()), window, cx);
    }

    /// Persists a ProjPanel custom name override and updates the active report in memory.
    fn save_custom_name(
        &mut self,
        path: &Path,
        raw_name: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let changed = self.app_config.set_custom_name(path, raw_name);
        self.editing_project_path = None;

        if !changed {
            cx.notify();
            return;
        }

        if let Err(err) = self.app_config.save() {
            window.push_notification(
                Notification::error(tr_fmt!(
                    "保存自定义名称失败：{err}",
                    "Failed to save custom name: {err}"
                )),
                cx,
            );
            cx.notify();
            return;
        }

        let next_custom = self.app_config.custom_name_for(path);
        let mut updated_report = (*self.report).clone();
        for proj in &mut updated_report.projects {
            if proj.path == path {
                proj.resolve_display_names(next_custom.clone());
            }
        }
        let report_arc = Arc::new(updated_report);
        self.apply_report(report_arc.clone());
        if let Some(cb) = &self.callbacks.on_state_changed {
            cb(report_arc, self.launchers.clone(), self.loading, cx);
        }

        let msg = match next_custom {
            Some(name) => tr_fmt!("已设置自定义名称：{name}", "Custom name set: {name}"),
            None => tr!("已恢复默认项目名称", "Default project name restored").to_string(),
        };
        window.push_notification(Notification::success(msg), cx);
        cx.notify();
    }

    /// Renders a compact dropdown button next to the project name listing custom names from
    /// other editors/agents (with agent icons) for read-only inspection and click-to-copy.
    fn render_external_names_dropdown(
        &self,
        id_prefix: &str,
        proj: &AggregatedProject,
        cached: &CachedProject,
    ) -> Option<impl IntoElement> {
        if !proj.should_show_name_dropdown() {
            return None;
        }

        let stable_key = &cached.stable_key;
        let external_names = proj.external_names.clone();
        let has_custom = proj.custom_name.is_some();

        let trigger = Button::new(SharedString::from(format!(
            "{id_prefix}-names-btn-{stable_key}"
        )))
        .ghost()
        .xsmall()
        .icon(IconName::ChevronDown)
        .tooltip(tr!(
            "查看其他软件自定义名称（点击复制）",
            "View custom names from other apps (click to copy)"
        ))
        .dropdown_menu_with_anchor(Anchor::TopLeft, move |mut menu, _window, cx| {
            menu = menu.label(tr!(
                "其他软件自定义名称（点击复制）",
                "Custom names from other apps (click to copy)"
            ));
            for (idx, item) in external_names.iter().enumerate() {
                let agent = item.agent;
                let name_to_copy = item.name.clone();
                let is_active_display = !has_custom && idx == 0;
                let entry = PopupMenuItem::new(item.name.clone())
                    .icon(agent_icon(agent, cx))
                    .checked(is_active_display)
                    .on_click(move |_, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(name_to_copy.clone()));
                        window.push_notification(
                            Notification::success(tr_fmt!(
                                "已复制名称（{}）：{}",
                                "Name copied ({}): {}",
                                agent.short_label(),
                                name_to_copy
                            )),
                            cx,
                        );
                    });
                menu = menu.item(entry);
            }

            menu.check_side(Side::Right)
                .min_w(px(184.0))
                .max_h(px(300.0))
                .scrollable(true)
        });

        Some(
            div()
                .id(SharedString::from(format!(
                    "{id_prefix}-names-wrap-{stable_key}"
                )))
                .flex_none()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(trigger),
        )
    }

    /// 在后台打开项目，并在窗口中显示打开结果。
    fn launch_project(
        &mut self,
        launcher: &DetectedLauncher,
        project_path: &Path,
        project_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.project_launcher_prefs
            .insert(project_path.to_path_buf(), launcher.kind);
        self.last_launcher = Some(launcher.kind);
        if let Some(cb) = &self.callbacks.on_launcher_used {
            cb(project_path.to_path_buf(), launcher.kind, cx);
        }
        let launcher = launcher.clone();
        let project_path = project_path.to_path_buf();
        let project_name = project_name.to_owned();
        let launcher_name = launcher.kind.display_name();
        let task = cx
            .background_executor()
            .spawn(async move { open_project_with(&launcher, &project_path) });
        window
            .spawn(cx, async move |cx| {
                let notification = match task.await {
                    Ok(()) => Notification::success(tr_fmt!(
                        "已使用 {} 打开：{}",
                        "Opened with {}: {}",
                        launcher_name,
                        project_name
                    )),
                    Err(err) => Notification::error(tr_fmt!(
                        "使用 {} 打开失败：{err}",
                        "Failed to open with {}: {err}",
                        launcher_name
                    )),
                };
                let _ = cx.update(|window, cx| window.push_notification(notification, cx));
            })
            .detach();
        cx.notify();
    }

    /// 根据可用空间渲染打开按钮，三种样式共用启动器选择和偏好逻辑。
    fn render_open_in_split_button(
        &self,
        id_prefix: &str,
        proj: &AggregatedProject,
        cached: &CachedProject,
        style: OpenButtonStyle,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if !proj.exists {
            return None;
        }
        let primary = resolve_primary_launcher(
            proj,
            &self.launchers,
            &self.project_launcher_prefs,
            self.last_launcher,
        )?
        .clone();

        let stable_key = &cached.stable_key;
        let primary_path = proj.path.clone();
        let primary_name = cached.name.clone();
        let primary_launcher = primary.clone();
        let label = primary.kind.short_label();
        let detail_mode = style == OpenButtonStyle::Detail;
        let left_button = Button::new(SharedString::from(format!(
            "{id_prefix}-btn-{}-{stable_key}",
            primary.kind.id()
        )))
        .icon(launcher_icon(primary.kind, cx))
        .accessibility_label(tr_fmt!("用 {label} 打开", "Open with {label}"))
        .map(|button| match style {
            OpenButtonStyle::Compact => button,
            OpenButtonStyle::Row => button.label(label),
            OpenButtonStyle::Detail => {
                button.label(tr_fmt!("用 {label} 打开", "Open with {label}"))
            }
        })
        .tooltip(tr_fmt!(
            "使用 {} 打开项目",
            "Open project with {}",
            primary.kind.display_name()
        ))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.launch_project(&primary_launcher, &primary_path, &primary_name, window, cx);
        }));

        let menu_project_path = proj.path.clone();
        let menu_project_name = cached.name.clone();
        let primary_kind = primary.kind;
        let view = cx.entity().downgrade();

        let split = DropdownButton::new(SharedString::from(format!(
            "{id_prefix}-split-{stable_key}"
        )))
        .button(left_button)
        .menu_accessibility_label(tr!("选择打开方式", "Choose how to open"))
        .small()
        .map(|split| {
            if detail_mode {
                split.outline()
            } else {
                split.ghost()
            }
        })
        .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _window, cx| {
            let Some(view_entity) = view.upgrade() else {
                return menu;
            };
            let (launchers, matched_kinds, app_kinds, terminal_kinds) = {
                let panel = view_entity.read(cx);
                let Some(proj_ref) = panel
                    .report
                    .projects
                    .iter()
                    .find(|p| p.path == menu_project_path)
                else {
                    return menu;
                };
                let (matched, apps, terminals) =
                    partition_launchers_for_project(proj_ref, &panel.launchers);
                (
                    panel.launchers.clone(),
                    matched.into_iter().map(|l| l.kind).collect::<Vec<_>>(),
                    apps.into_iter().map(|l| l.kind).collect::<Vec<_>>(),
                    terminals.into_iter().map(|l| l.kind).collect::<Vec<_>>(),
                )
            };

            let add_item = |menu: PopupMenu, kind: LauncherKind, cx: &App| {
                let Some(target) = launchers.iter().find(|l| l.kind == kind).cloned() else {
                    return menu;
                };
                let path = menu_project_path.clone();
                let name = menu_project_name.clone();
                let view = view.clone();
                let is_current = kind == primary_kind;
                let item = PopupMenuItem::new(kind.display_name())
                    .icon(launcher_icon(kind, cx))
                    .checked(is_current)
                    .on_click(move |_, window, cx| {
                        if let Some(view) = view.upgrade() {
                            view.update(cx, |this, cx| {
                                this.launch_project(&target, &path, &name, window, cx);
                            });
                        }
                    });
                menu.item(item)
            };

            let mut has_prev_section = false;
            if !matched_kinds.is_empty() {
                menu = menu.label(tr!("项目关联工具", "Project-linked tools"));
                for kind in matched_kinds {
                    menu = add_item(menu, kind, cx);
                }
                has_prev_section = true;
            }

            if !app_kinds.is_empty() {
                if has_prev_section {
                    menu = menu.separator();
                }
                menu = menu.label(tr!("编辑器与 AI 应用", "Editors & AI apps"));
                for kind in app_kinds {
                    menu = add_item(menu, kind, cx);
                }
                has_prev_section = true;
            }

            if !terminal_kinds.is_empty() {
                if has_prev_section {
                    menu = menu.separator();
                }
                menu = menu.label(tr!("终端", "Terminal"));
                for kind in terminal_kinds {
                    menu = add_item(menu, kind, cx);
                }
            }

            menu.check_side(Side::Right)
                .min_w(px(176.0))
                .max_h(px(340.0))
                .scrollable(true)
        });

        Some(
            div()
                .id(SharedString::from(format!("{id_prefix}-wrap-{stable_key}")))
                .flex_none()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(split),
        )
    }

    /// 标题栏仅保留应用名和全局操作。
    fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let is_dark = cx.theme().is_dark();

        TitleBar::new().child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .pr_2()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            SidebarToggleButton::new()
                                .side(Side::Left)
                                .collapsed(self.sidebar_collapsed)
                                .accessibility_label(tr!("切换侧边栏", "Toggle sidebar"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.sidebar_collapsed = !this.sidebar_collapsed;
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(cx.theme().foreground)
                                .child("ProjPanel"),
                        ),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .when_some(
                            match &self.update_state {
                                UpdateCheckState::Available(release) => Some(release.clone()),
                                _ => None,
                            },
                            |el, release| {
                                let url = release.html_url.clone();
                                el.child(
                                    Button::new("titlebar-update-available")
                                        .primary()
                                        .xsmall()
                                        .icon(LucideIconName::ExternalLink)
                                        .label(tr_fmt!("新版本 {}", "Update {}", release.tag_name))
                                        .tooltip(tr!(
                                            "前往 GitHub Release 下载新版本",
                                            "Open GitHub Release to download the update"
                                        ))
                                        .on_click(move |_, _, cx| {
                                            cx.open_url(&url);
                                        }),
                                )
                            },
                        )
                        .child(
                            Button::new("titlebar-refresh")
                                .ghost()
                                .small()
                                .icon(IconName::RefreshCw)
                                .loading(self.loading)
                                .tooltip(tr!(
                                    "重新扫描所有 AI Agent (⌘/Ctrl + R)",
                                    "Rescan all AI Agents (⌘/Ctrl + R)"
                                ))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.trigger_refresh(cx);
                                })),
                        )
                        .child(
                            Button::new("titlebar-settings")
                                .ghost()
                                .small()
                                .icon(IconName::Settings)
                                .tooltip(tr!("设置", "Settings"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_settings(window, cx);
                                })),
                        )
                        .child(
                            Button::new("titlebar-theme")
                                .ghost()
                                .small()
                                .icon(if is_dark {
                                    IconName::Sun
                                } else {
                                    IconName::Moon
                                })
                                .tooltip(if is_dark {
                                    tr!("切换到浅色主题", "Switch to light theme")
                                } else {
                                    tr!("切换到深色主题", "Switch to dark theme")
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let next = if cx.theme().is_dark() {
                                        ThemeAppearance::Light
                                    } else {
                                        ThemeAppearance::Dark
                                    };
                                    this.set_theme_appearance(next, window, cx);
                                })),
                        ),
                ),
        )
    }

    /// 渲染侧栏，工作台入口沿用设置标签的字号和字重。
    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let existing_count = self.metrics.existing_count;
        let workspace_label_style = StyleRefinement::default()
            .text_sm()
            .font_weight(FontWeight::NORMAL);
        let view_menu = SidebarMenu::new()
            .child(
                SidebarMenuItem::new(tr!("活跃度概览", "Activity overview"))
                    .label_style(workspace_label_style.clone())
                    .icon(IconName::ChartPie)
                    .active(self.active_view == ActiveView::Activity)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.active_view = ActiveView::Activity;
                        cx.notify();
                    })),
            )
            .child(
                SidebarMenuItem::new(tr!("项目列表", "Projects"))
                    .label_style(workspace_label_style)
                    .icon(IconName::FolderOpen)
                    .active(
                        self.active_view == ActiveView::Projects && self.selected_agent.is_none(),
                    )
                    .suffix(move |_, cx| {
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{existing_count}"))
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.active_view = ActiveView::Projects;
                        if this.selected_agent.take().is_some() {
                            this.rebuild_filtered(true);
                        }
                        cx.notify();
                    })),
            );

        let mut agent_menu = SidebarMenu::new();

        for &(agent, count) in &self.active_agents {
            let selected =
                self.active_view == ActiveView::Projects && self.selected_agent == Some(agent);
            agent_menu = agent_menu.child(
                SidebarMenuItem::new(agent.display_name())
                    .icon(agent_icon(agent, cx))
                    .active(selected)
                    .suffix(move |_, cx| {
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{count}"))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.selected_agent == Some(agent)
                            && this.active_view == ActiveView::Projects
                        {
                            this.selected_agent = None;
                        } else {
                            this.selected_agent = Some(agent);
                            this.active_view = ActiveView::Projects;
                        }
                        this.rebuild_filtered(true);
                        cx.notify();
                    })),
            );
        }

        let collapsed = self.sidebar_collapsed;

        Sidebar::new("main-sidebar")
            .side(Side::Left)
            .collapsible(SidebarCollapsible::Icon)
            .collapsed(collapsed)
            .w(px(SIDEBAR_WIDTH))
            .child(SidebarGroup::new(tr!("工作台", "Workspace")).child(view_menu))
            .child(SidebarGroup::new(tr!("工具筛选", "Tools")).child(agent_menu))
    }

    /// 搜索框占用剩余空间，只在筛选生效时展示可清除的条件。
    fn render_project_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let sort = self.sort_by;
        let show_missing = self.show_missing;
        let missing_count = self.metrics.missing_count;
        let view = cx.entity().downgrade();
        let filter_view = view.clone();

        let sort_menu = Button::new("project-sort")
            .ghost()
            .small()
            .label(sort.label())
            .dropdown_caret(true)
            .tooltip(tr!("排序方式", "Sort by"))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                for next in [SortBy::LastActive, SortBy::Name, SortBy::AgentCount] {
                    let view = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(next.label())
                            .checked(sort == next)
                            .on_click(move |_, _, cx| {
                                if let Some(panel) = view.upgrade() {
                                    panel.update(cx, |this, cx| {
                                        if this.sort_by != next {
                                            this.sort_by = next;
                                            this.rebuild_filtered(true);
                                            cx.notify();
                                        }
                                    });
                                }
                            }),
                    );
                }
                menu.check_side(Side::Right)
            });

        let filters = Button::new("project-filters")
            .ghost()
            .small()
            .icon(LucideIconName::ListFilter)
            .when(show_missing, |button| {
                button.label(tr!("含失效路径", "Including missing"))
            })
            .tooltip(tr!("筛选项目", "Filter projects"))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let view = filter_view.clone();
                menu.item(
                    PopupMenuItem::new(tr_fmt!(
                        "显示失效路径 ({missing_count})",
                        "Show missing paths ({missing_count})"
                    ))
                    .checked(show_missing)
                    .on_click(move |_, _, cx| {
                        if let Some(panel) = view.upgrade() {
                            panel.update(cx, |this, cx| {
                                this.show_missing = !this.show_missing;
                                this.rebuild_filtered(true);
                                cx.notify();
                            });
                        }
                    }),
                )
                .check_side(Side::Right)
            });

        h_flex()
            .w_full()
            .flex_none()
            .px_4()
            .py_3()
            .items_center()
            .flex_wrap()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div().flex_1().min_w(px(180.0)).child(
                    Input::new(&self.search_input).cleanable(true).prefix(
                        Icon::new(IconName::Search)
                            .small()
                            .text_color(cx.theme().muted_foreground),
                    ),
                ),
            )
            .when_some(self.selected_agent, |row, agent| {
                row.child(
                    h_flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .child(agent_icon(agent, cx).small())
                        .child(agent.display_name())
                        .child(
                            Button::new("btn-clear-agent-filter")
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .tooltip(tr!("清除工具筛选", "Clear tool filter"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.selected_agent = None;
                                    this.rebuild_filtered(true);
                                    cx.notify();
                                })),
                        ),
                )
            })
            .child(filters)
            .child(sort_menu)
    }

    /// 列表保持等高虚拟滚动，窄窗口打开详情时为项目名称让出空间。
    fn render_projects_view(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let selected_project_idx = self.selected_project_path.as_ref().and_then(|path| {
            self.filtered_indices
                .iter()
                .copied()
                .find(|&idx| &self.report.projects[idx].path == path)
        });
        let toolbar = self.render_project_toolbar(cx);

        let list_area = if self.filtered_indices.is_empty() {
            let has_filter = !self.query.trim().is_empty() || self.selected_agent.is_some();
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .px_4()
                .pb_4()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Empty::new()
                        .header(
                            EmptyHeader::new()
                                .media(
                                    EmptyMedia::new()
                                        .with_variant(EmptyMediaVariant::Icon)
                                        .child(Icon::new(IconName::Inbox)),
                                )
                                .title(EmptyTitle::new().child(if self.loading {
                                    tr!("正在扫描本机 AI Agent 项目...", "Scanning local AI Agent projects...")
                                } else {
                                    tr!("没有匹配的项目", "No matching projects")
                                }))
                                .description(EmptyDescription::new().child(if self.loading {
                                    tr!("请稍候，正在读取各工具的工作区与会话记录。", "Please wait while workspace and session records are being read.")
                                } else if has_filter {
                                    tr!("尝试调整搜索关键词或切换左侧 AI Agent 筛选条件。", "Try adjusting the search keywords or the AI Agent filter on the left.")
                                } else {
                                    tr!("未在本机检测到已知 AI Agent 或编辑器的项目记录。", "No project records from known AI Agents or editors were found on this machine.")
                                })),
                        )
                        .when(has_filter && !self.loading, |empty| {
                            empty.content(
                                EmptyContent::new().child(
                                    Button::new("btn-reset-all-filters")
                                        .outline()
                                        .small()
                                        .label(tr!("重置筛选条件", "Reset filters"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.selected_agent = None;
                                            this.query.clear();
                                            this.rebuild_filtered(true);
                                            this.search_input.update(cx, |input, cx| {
                                                input.set_value("", window, cx);
                                            });
                                            cx.notify();
                                        })),
                                ),
                            )
                        }),
                )
                .into_any_element()
        } else {
            let item_count = self.filtered_indices.len();
            let now_ts = Utc::now().timestamp();

            // 按窗口和字号切换紧凑模式，侧栏折叠时预留图标栏宽度。
            let sidebar_width = if self.sidebar_collapsed {
                48.0
            } else {
                SIDEBAR_WIDTH
            };
            let detail_width = if selected_project_idx.is_some() {
                DETAIL_WIDTH
            } else {
                0.0
            };
            let list_width = f32::from(window.viewport_size().width) - sidebar_width - detail_width;
            let compact = list_width < 26.0 * f32::from(window.rem_size());
            let list = uniform_list(
                "projects-uniform-list",
                item_count,
                cx.processor(move |this, visible_range: Range<usize>, window, cx| {
                    let mut items = Vec::with_capacity(visible_range.len());
                    for filtered_pos in visible_range {
                        if let Some(&proj_idx) = this.filtered_indices.get(filtered_pos) {
                            items.push(
                                this.render_project_row(proj_idx, now_ts, compact, window, cx),
                            );
                        }
                    }
                    items
                }),
            )
            .size_full()
            .track_scroll(&self.list_scroll_handle);

            div()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(list)
                .vertical_scrollbar(&self.list_scroll_handle)
                .into_any_element()
        };

        v_flex().flex_1().min_h_0().w_full().child(toolbar).child(
            h_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .child(list_area),
                )
                .when_some(selected_project_idx, |row, proj_idx| {
                    row.child(self.render_project_detail(proj_idx, window, cx))
                }),
        )
    }

    /// 列表和详情共用目录打开逻辑，统一反馈成功或失败。
    fn open_directory(path: &Path, window: &mut Window, cx: &mut App) {
        let message = match open_in_file_manager(path) {
            Ok(()) => Notification::success(tr!("已打开目录", "Directory opened")),
            Err(err) => Notification::error(tr_fmt!(
                "打开目录失败：{err}",
                "Failed to open directory: {err}"
            )),
        };
        window.push_notification(message, cx);
    }

    /// 复制未省略的绝对路径。
    fn copy_project_path(path: &str, window: &mut Window, cx: &mut App) {
        cx.write_to_clipboard(ClipboardItem::new_string(path.to_owned()));
        window.push_notification(
            Notification::success(tr!("已复制完整路径", "Full path copied")),
            cx,
        );
    }

    /// 两处菜单共用重命名入口，打开右侧编辑框并将焦点移入输入框。
    fn rename_menu_item(view: WeakEntity<Self>, path: PathBuf) -> PopupMenuItem {
        PopupMenuItem::new(tr!("自定义项目名称", "Custom project name"))
            .icon(Icon::new(LucideIconName::Pencil))
            .on_click(move |_, window, cx| {
                if let Some(panel) = view.upgrade() {
                    panel.update(cx, |this, cx| this.begin_rename(path.clone(), window, cx));
                }
            })
    }

    /// 行内菜单在悬停时出现，展开后保持可见，避免鼠标移向菜单时中断操作。
    fn render_row_menu(
        &self,
        proj: &AggregatedProject,
        cached: &CachedProject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let key = &cached.stable_key;
        let open = window.use_keyed_state(
            SharedString::from(format!("row-menu-open-{key}")),
            cx,
            |_, _| false,
        );
        let path = proj.path.clone();
        let full_path = cached.full_path.clone();
        let exists = proj.exists;
        let view = cx.entity().downgrade();
        div()
            .id(SharedString::from(format!("row-actions-{key}")))
            .flex_none()
            .when(!*open.read(cx), |slot| {
                slot.invisible()
                    .group_hover(PROJECT_ROW_GROUP, |s| s.visible())
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                Button::new("more")
                    .ghost()
                    .xsmall()
                    .icon(LucideIconName::Ellipsis)
                    .tooltip(tr!("更多操作", "More actions"))
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                        if exists {
                            let path = path.clone();
                            menu = menu.item(
                                PopupMenuItem::new(tr!("打开目录", "Open directory"))
                                    .icon(IconName::FolderOpen)
                                    .on_click(move |_, window, cx| {
                                        Self::open_directory(&path, window, cx)
                                    }),
                            );
                        }
                        let full_path = full_path.clone();
                        menu.item(
                            PopupMenuItem::new(tr!("复制路径", "Copy path"))
                                .icon(IconName::Copy)
                                .on_click(move |_, window, cx| {
                                    Self::copy_project_path(&full_path, window, cx)
                                }),
                        )
                        .separator()
                        .item(Self::rename_menu_item(view.clone(), path.clone()))
                    })
                    .on_open_change(move |value, _, cx| {
                        open.update(cx, |open, cx| {
                            *open = *value;
                            cx.notify();
                        })
                    }),
            )
    }

    /// 最多显示四个工具图标，悬停可查看名称和其余关联工具。
    fn render_agent_icons(
        &self,
        proj: &AggregatedProject,
        compact: bool,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let limit = if compact { 2 } else { MAX_ROW_AGENT_ICONS };
        let mut icons = h_flex().flex_none().items_center().gap_1p5();
        for usage in proj.agents.iter().take(limit) {
            let agent = usage.agent;
            icons = icons.child(
                div()
                    .id(agent.id())
                    .child(agent_icon(agent, cx).small())
                    .tooltip(move |window, cx| {
                        Tooltip::new(agent.display_name()).build(window, cx)
                    }),
            );
        }
        if proj.agents.len() > limit {
            let names = proj.agents[limit..]
                .iter()
                .map(|u| u.agent.display_name())
                .collect::<Vec<_>>()
                .join(", ");
            icons = icons.child(
                div()
                    .id("more-agents")
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("+{}", proj.agents.len() - limit))
                    .tooltip(move |window, cx| Tooltip::new(names.clone()).build(window, cx)),
            );
        }
        icons
    }

    /// 项目行按名称和路径分两行，次要操作预留固定位置，悬停不会挤动文字。
    fn render_project_row(
        &self,
        proj_idx: usize,
        now_ts: i64,
        compact: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let proj = &self.report.projects[proj_idx];
        let cached = &self.cached_projects[proj_idx];
        let is_selected = self.selected_project_path.as_ref() == Some(&proj.path);
        let path = proj.path.clone();
        let full_path = cached.full_path.clone();
        let name = cached.name.clone();
        let time_text = format_relative_time(proj.last_active, now_ts, &cached.fallback_date);
        let style = if compact {
            OpenButtonStyle::Compact
        } else {
            OpenButtonStyle::Row
        };
        let open = self.render_open_in_split_button("row-open-in", proj, cached, style, cx);
        let menu = self.render_row_menu(proj, cached, window, cx);
        let icons = self.render_agent_icons(proj, compact, cx);
        let timestamp = || {
            div()
                .flex_none()
                .whitespace_nowrap()
                .text_xs()
                .text_right()
                .when(!compact, |el| el.w(rems(5.25)))
                .text_color(cx.theme().muted_foreground)
                .child(time_text.clone())
        };
        let title = h_flex()
            .w_full()
            .items_center()
            .gap_1()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_1()
                    .when(!proj.exists, |row| {
                        row.child(
                            Icon::new(LucideIconName::FolderX)
                                .small()
                                .text_color(cx.theme().danger),
                        )
                    })
                    .child(
                        div()
                            .min_w_0()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if proj.exists {
                                cx.theme().foreground
                            } else {
                                cx.theme().muted_foreground
                            })
                            .id("row-project-name")
                            .truncate()
                            .child(cached.name.clone())
                            .tooltip(move |window, cx| {
                                Tooltip::new(name.clone()).build(window, cx)
                            }),
                    )
                    .when_some(
                        self.render_external_names_dropdown("row", proj, cached),
                        |row, dropdown| row.child(dropdown),
                    ),
            )
            .child(menu)
            .when_some(open, |row, open| row.child(open))
            .when(!proj.exists && !compact, |row| {
                row.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().danger)
                        .child(tr!("路径失效", "Missing path")),
                )
            })
            .when(!compact, |row| row.child(timestamp()));

        let metadata = h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .child(
                div()
                    .id("project-path")
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .truncate()
                    .text_ellipsis_middle()
                    .child(cached.display_path.clone())
                    .tooltip(move |window, cx| Tooltip::new(full_path.clone()).build(window, cx)),
            )
            .child(icons)
            .when(compact, |row| row.child(timestamp()));

        v_flex()
            .id(SharedString::from(format!(
                "project-row-{}",
                cached.stable_key
            )))
            .group(PROJECT_ROW_GROUP)
            .w_full()
            .h(rems(4.0))
            .min_w_0()
            .overflow_hidden()
            .justify_center()
            .gap_1()
            .px_4()
            .border_b_1()
            .border_color(cx.theme().border.opacity(0.55))
            .cursor_pointer()
            .when(is_selected, |row| row.bg(cx.theme().list_active))
            .when(!is_selected, |row| {
                row.hover(|s| s.bg(cx.theme().list_hover))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected_project_path = (!is_selected).then(|| path.clone());
                this.editing_project_path = None;
                cx.notify();
            }))
            .child(title)
            .child(metadata)
    }

    /// 详情标题固定在顶部，路径和工具信息共用一个可滚动区域。
    fn render_project_detail(
        &self,
        proj_idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let proj = &self.report.projects[proj_idx];
        let cached = &self.cached_projects[proj_idx];
        let path_for_open = proj.path.clone();
        let path_for_rename = proj.path.clone();
        let path_for_reset = proj.path.clone();
        let path_for_hide = proj.path.clone();
        let path_for_copy = cached.full_path.clone();
        let is_editing = self.editing_project_path.as_ref() == Some(&proj.path);
        let has_custom_name = proj.custom_name.is_some();
        let show_default_name_hint = proj.name != proj.default_name;
        let default_name_hint = tr_fmt!("目录原名：{}", "Original name: {}", proj.default_name);

        let usages = self.render_agent_details(proj, cached, window, cx);
        let view = cx.entity().downgrade();

        let header_row = if is_editing {
            h_flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&self.rename_input).small()),
                )
                .child(
                    Button::new("btn-save-rename")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Check)
                        .tooltip(tr!("保存自定义名称 (Enter)", "Save custom name (Enter)"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.commit_rename(window, cx);
                        })),
                )
                .when(has_custom_name, |row| {
                    row.child(
                        Button::new("btn-reset-rename")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Undo2)
                            .tooltip(tr!(
                                "清除自定义名称，恢复默认",
                                "Clear custom name and restore default"
                            ))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.save_custom_name(&path_for_reset, None, window, cx);
                            })),
                    )
                })
                .child(
                    Button::new("btn-cancel-rename")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .tooltip(tr!("取消编辑", "Cancel editing"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_rename(cx);
                        })),
                )
        } else {
            h_flex()
                .items_center()
                .justify_between()
                .gap_1p5()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .min_w_0()
                                .text_base()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(cx.theme().foreground)
                                .truncate()
                                .child(cached.name.clone()),
                        )
                        .when_some(
                            self.render_external_names_dropdown("detail", proj, cached),
                            |row, dropdown| row.child(dropdown),
                        ),
                )
                .child(
                    h_flex()
                        .flex_none()
                        .items_center()
                        .gap_1()
                        .child(
                            Button::new("detail-actions")
                                .ghost()
                                .xsmall()
                                .icon(LucideIconName::Ellipsis)
                                .tooltip(tr!("项目操作", "Project actions"))
                                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                                    let hide_view = view.clone();
                                    let hide = path_for_hide.clone();
                                    menu.item(Self::rename_menu_item(
                                        view.clone(),
                                        path_for_rename.clone(),
                                    ))
                                    .separator()
                                    .item(
                                        PopupMenuItem::new(tr!("从列表隐藏", "Hide from list"))
                                            .icon(Icon::new(LucideIconName::EyeOff))
                                            .on_click(move |_, window, cx| {
                                                if let Some(panel) = hide_view.upgrade() {
                                                    panel.update(cx, |this, cx| {
                                                        this.hide_project(hide.clone(), window, cx)
                                                    });
                                                }
                                            }),
                                    )
                                }),
                        )
                        .child(
                            Button::new("btn-close-detail")
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .tooltip(tr!("关闭详情", "Close details"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.selected_project_path = None;
                                    this.editing_project_path = None;
                                    cx.notify();
                                })),
                        ),
                )
        };

        let open = self.render_open_in_split_button(
            "detail-open-in",
            proj,
            cached,
            OpenButtonStyle::Detail,
            cx,
        );
        let info = v_flex()
            .w_full()
            .min_w_0()
            .px_4()
            .gap_3()
            .child(
                v_flex()
                    .gap_1()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .when(show_default_name_hint, |col| {
                        col.child(div().truncate().child(default_name_hint))
                    })
                    .when(!proj.exists, |col| {
                        col.child(
                            div()
                                .text_color(cx.theme().danger)
                                .child(tr!("路径失效", "Missing path")),
                        )
                    })
                    .child(tr_fmt!(
                        "最近活跃  {}",
                        "Last active  {}",
                        format_exact_time(proj.last_active)
                    )),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(cx.theme().muted_foreground)
                            .child(tr!("完整路径", "Full path")),
                    )
                    .child(div().w_full().text_xs().child(cached.full_path.clone())),
            )
            .when_some(open, |col, open| col.child(h_flex().child(open)))
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .when(proj.exists, |row| {
                        row.child(
                            Button::new("detail-open-dir")
                                .ghost()
                                .small()
                                .icon(IconName::FolderOpen)
                                .label(tr!("打开目录", "Open directory"))
                                .on_click(move |_, window, cx| {
                                    Self::open_directory(&path_for_open, window, cx)
                                }),
                        )
                    })
                    .child(
                        Button::new("detail-copy-path")
                            .ghost()
                            .small()
                            .icon(IconName::Copy)
                            .label(tr!("复制路径", "Copy path"))
                            .on_click(move |_, window, cx| {
                                Self::copy_project_path(&path_for_copy, window, cx)
                            }),
                    ),
            )
            .child(Separator::horizontal())
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(cx.theme().muted_foreground)
                    .child(tr_fmt!(
                        "关联工具 · {}",
                        "Linked tools · {}",
                        proj.agents.len()
                    )),
            );

        v_flex()
            .w(px(DETAIL_WIDTH))
            .flex_none()
            .h_full()
            .min_h_0()
            .overflow_hidden()
            .border_l_1()
            .border_color(cx.theme().border)
            .child(div().flex_none().px_4().pt_4().pb_2().child(header_row))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scrollbar()
                    .id(SharedString::from(format!(
                        "detail-scroll-{}",
                        cached.stable_key
                    )))
                    .child(info)
                    .child(usages),
            )
    }

    /// 展开状态按项目隔离，切换项目后不会沿用上一个项目的工具详情。
    fn render_agent_details(
        &self,
        proj: &AggregatedProject,
        cached: &CachedProject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let expanded = window.use_keyed_state(
            SharedString::from(format!("expanded-agent-{}", cached.stable_key)),
            cx,
            |_, _| None::<AgentKind>,
        );
        let mut list = v_flex().w_full().min_w_0().px_3().pt_1().pb_4();
        for usage in &proj.agents {
            let agent = usage.agent;
            let is_open = *expanded.read(cx) == Some(agent);
            let state = expanded.clone();
            let sessions = match usage.session_count {
                Some(n) => tr_fmt!("{n} 次会话", "{n} sessions"),
                None => tr!("已关联", "Linked").to_string(),
            };
            let toggle = h_flex()
                .id(agent.id())
                .w_full()
                .items_center()
                .gap_2()
                .px_1()
                .py_2()
                .rounded(cx.theme().radius)
                .cursor_pointer()
                .hover(|s| s.bg(cx.theme().list_hover))
                .child(agent_icon(agent, cx).small())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .child(agent.display_name()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(sessions),
                )
                .child(
                    Icon::new(if is_open {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .xsmall()
                    .text_color(cx.theme().muted_foreground),
                )
                .on_click(move |_, _, cx| {
                    state.update(cx, |current, cx| {
                        *current = (!is_open).then_some(agent);
                        cx.notify();
                    })
                });
            list = list.child(toggle);
            if is_open {
                let alias = usage
                    .display_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case(&proj.default_name));
                list = list.child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .pl_7()
                        .pr_2()
                        .pb_3()
                        .gap_1()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .when_some(alias, |col, name| {
                            col.child(tr_fmt!("自定义名称：{name}", "Custom name: {name}"))
                        })
                        .child(tr_fmt!(
                            "最近活跃：{}",
                            "Last active: {}",
                            format_exact_time(usage.last_active)
                        ))
                        .child(tr_fmt!("来源：{}", "Source: {}", usage.source)),
                );
            }
        }
        list
    }

    fn render_activity_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let max_count = self
            .active_agents
            .first()
            .map(|(_, c)| *c)
            .unwrap_or(1)
            .max(1);
        let total_projects = self.report.projects.len().max(1);

        let mut agent_rows = v_flex().gap_2();
        if self.active_agents.is_empty() {
            agent_rows = agent_rows.child(
                div()
                    .py_4()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr!(
                        "暂未检测到活跃的 AI Agent 项目记录。",
                        "No active AI Agent project records detected yet."
                    )),
            );
        } else {
            for &(agent, count) in &self.active_agents {
                let bar_pct = (count as f32 / max_count as f32) * 100.0;
                let share_pct = ((count * 100) / total_projects).min(100);
                let color = agent_accent(agent, cx);

                agent_rows = agent_rows.child(
                    h_flex()
                        .id(SharedString::from(format!("activity-agent-{agent:?}")))
                        .items_center()
                        .gap_3()
                        .px_2()
                        .py_1p5()
                        .rounded(cx.theme().radius)
                        .cursor_pointer()
                        .hover(|s| s.bg(cx.theme().list_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected_agent = Some(agent);
                            this.active_view = ActiveView::Projects;
                            this.rebuild_filtered(true);
                            cx.notify();
                        }))
                        .child(
                            h_flex()
                                .w(px(136.0))
                                .flex_none()
                                .items_center()
                                .gap_2()
                                .child(agent_icon(agent, cx).small())
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(cx.theme().foreground)
                                        .truncate()
                                        .child(agent.display_name()),
                                ),
                        )
                        .child(
                            div().flex_1().child(
                                Progress::new(SharedString::from(format!("prog-{agent:?}")))
                                    .value(bar_pct)
                                    .color(color),
                            ),
                        )
                        .child(
                            h_flex()
                                .w(px(92.0))
                                .flex_none()
                                .justify_end()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(cx.theme().foreground)
                                        .child(tr_fmt!("{count} 项目", "{count} projects")),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format!("{share_pct}%")),
                                ),
                        ),
                );
            }
        }

        let mut scanner_rows = v_flex().gap_1p5();
        for summary in &self.report.agent_summaries {
            let status_tag = if let Some(err) = &summary.error {
                Tag::color(ColorName::Red)
                    .rounded_full()
                    .child(tr_fmt!("扫描失败: {err}", "Scan failed: {err}"))
            } else if summary.project_count > 0 {
                Tag::color(ColorName::Green).rounded_full().child(tr_fmt!(
                    "{} 个项目",
                    "{} projects",
                    summary.project_count
                ))
            } else {
                Tag::secondary()
                    .rounded_full()
                    .child(tr!("未检测到数据", "No data detected"))
            };

            scanner_rows = scanner_rows.child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .py_1()
                    .rounded(cx.theme().radius)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(agent_icon(summary.agent, cx).small())
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(cx.theme().foreground)
                                    .child(summary.agent.display_name()),
                            ),
                    )
                    .child(status_tag),
            );
        }

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_4()
                    .p_4()
                    .child(self.render_heatmap_group(cx))
                    .child(
                        GroupBox::new()
                            .outline()
                            .title(tr!("Agent 项目分布", "Projects by Agent"))
                            .child(agent_rows),
                    )
                    .child(
                        GroupBox::new()
                            .outline()
                            .title(tr!("扫描器诊断状态", "Scanner diagnostics"))
                            .child(scanner_rows),
                    ),
            )
    }

    fn render_heatmap_group(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let cache = &self.heatmap_cache;
        let start_day = cache.start_day;
        let active_days = cache.active_days;
        let max_daily = cache.max_daily;

        let mut month_headers = h_flex()
            .w_full()
            .justify_between()
            .text_xs()
            .text_color(cx.theme().muted_foreground);
        for step in [0usize, 4, 8, 12, 16, 20, 23] {
            let d = start_day + Duration::days((step * HEATMAP_DAYS) as i64);
            month_headers = month_headers.child(crate::i18n::month_label(d.month()));
        }

        let mut grid = h_flex().w_full().justify_between().gap_1();
        for w in 0..HEATMAP_WEEKS {
            let mut col = v_flex().gap_1();
            for d in 0..HEATMAP_DAYS {
                let date = start_day + Duration::days((w * HEATMAP_DAYS + d) as i64);
                let c = cache.counts_by_day.get(&date).copied().unwrap_or(0);
                let level = if c == 0 {
                    0
                } else if c * 4 <= max_daily {
                    1
                } else if c * 2 <= max_daily {
                    2
                } else if c * 4 <= max_daily * 3 {
                    3
                } else {
                    4
                };
                col = col.child(
                    div()
                        .size(px(14.0))
                        .rounded(px(3.0))
                        .bg(heat_level_color(level, cx)),
                );
            }
            grid = grid.child(col);
        }

        let mut legend = h_flex()
            .items_center()
            .gap_1()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(tr!("少", "Less"));
        for lvl in 0..=4u8 {
            legend = legend.child(
                div()
                    .size(px(10.0))
                    .rounded(px(2.0))
                    .bg(heat_level_color(lvl, cx)),
            );
        }
        legend = legend.child(tr!("多", "More"));

        GroupBox::new()
            .outline()
            .title(tr_fmt!("近 24 周项目活跃度（共 {active_days} 个活跃日）", "Project activity over the last 24 weeks ({active_days} active days)"))
            .child(
                v_flex().gap_2().child(month_headers).child(grid).child(
                    h_flex()
                        .pt_1()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(tr_fmt!(
                                    "汇总自 {} 个项目的 Agent 活跃时间戳 · 耗时 {} ms", "Aggregated from Agent activity timestamps of {} projects · took {} ms",
                                    self.report.projects.len(),
                                    self.report.elapsed_ms
                                )),
                        )
                        .child(legend),
                ),
            )
    }

    /// 左侧常驻显示内存和扫描状态，右侧显示项目数量与刷新快捷键。
    fn render_status_bar(&self, visible_count: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let total = self.report.projects.len();
        let elapsed = self.report.elapsed_ms;
        let scan = if self.loading {
            tr!("正在扫描…", "Scanning…").to_owned()
        } else {
            tr_fmt!("扫描耗时 {elapsed} ms", "Scan took {elapsed} ms")
        };
        let status = match &self.memory_usage_text {
            Some(mem) => tr_fmt!("内存 {mem} · {scan}", "Memory {mem} · {scan}"),
            None => scan,
        };
        let count = if self.active_view == ActiveView::Activity {
            tr_fmt!("共 {total} 个项目", "{total} projects")
        } else {
            tr_fmt!(
                "显示 {visible_count} / {total} 个项目",
                "Showing {visible_count} / {total} projects"
            )
        };
        let refresh = if cfg!(target_os = "macos") {
            tr!("⌘R 刷新", "⌘R Refresh")
        } else {
            tr!("Ctrl+R 刷新", "Ctrl+R Refresh")
        };
        StatusBar::new()
            .left(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(status),
            )
            .right(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("{count} · {refresh}")),
            )
    }
}

impl Render for ProjectWindow {
    /// 组合主窗口布局，并将实际窗口尺寸传给项目视图。
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let visible_count = self.filtered_indices.len();

        let main_content =
            v_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .min_h_0()
                .map(|el| match self.active_view {
                    ActiveView::Projects => el.child(self.render_projects_view(window, cx)),
                    ActiveView::Activity => el.child(self.render_activity_view(cx)),
                });

        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.render_title_bar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(self.render_sidebar(cx))
                    .child(main_content),
            )
            .child(self.render_status_bar(visible_count, cx))
    }
}

pub(crate) fn sample_memory_usage_text() -> Option<SharedString> {
    current_process_memory_bytes().map(|bytes| SharedString::from(format_memory_bytes(bytes)))
}

pub(crate) fn format_relative_time(
    ts: Option<i64>,
    now: i64,
    fallback_date: &SharedString,
) -> SharedString {
    let Some(ts) = ts else {
        return SharedString::from(tr!("未知", "Unknown"));
    };
    let diff = now.saturating_sub(ts);
    if diff < 60 {
        SharedString::from(tr!("刚刚", "Just now"))
    } else if diff < 3600 {
        SharedString::from(tr_fmt!("{} 分钟前", "{} min ago", diff / 60))
    } else if diff < 86_400 {
        SharedString::from(tr_fmt!("{} 小时前", "{} h ago", diff / 3600))
    } else if diff < 86_400 * 30 {
        SharedString::from(tr_fmt!("{} 天前", "{} d ago", diff / 86_400))
    } else {
        fallback_date.clone()
    }
}

fn format_exact_time(ts: Option<i64>) -> String {
    let Some(ts) = ts else {
        return tr!("未知", "Unknown").to_string();
    };
    chrono::DateTime::from_timestamp(ts, 0)
        .map(|dt| {
            dt.with_timezone(&Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|| tr!("未知", "Unknown").to_string())
}
