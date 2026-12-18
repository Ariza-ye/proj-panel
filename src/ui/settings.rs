use chrono::Local;
use gpui_kit::assets::IconName as LucideIconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::empty::{
    Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle,
};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectState};
use gpui_kit::component::sidebar::{Sidebar, SidebarCollapsible, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, IconName, IndexPath, Side, Sizable, WindowExt, h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, Context, Entity, FontWeight, SharedString, StyleRefinement, Subscription,
    WeakEntity, Window, div, prelude::*, px,
};

use crate::config::{
    DEFAULT_UI_FONT_SIZE, MAX_UI_FONT_SIZE, MIN_UI_FONT_SIZE, ThemeAppearance, UpdateCheckFrequency,
};
use crate::i18n::{self, Language};
use crate::model::AgentKind;
use crate::ui::icons::agent_icon;
use crate::ui::theme::{ThemePreset, all_themes, preview_colors};
use crate::ui::window::ProjectWindow;
use crate::update::{APP_VERSION, GITHUB_RELEASES_URL, UpdateCheckState};

const SETTINGS_DIALOG_WIDTH: f32 = 760.0;
const SETTINGS_DIALOG_HEIGHT: f32 = 540.0;
const SETTINGS_SIDEBAR_WIDTH: f32 = 192.0;

/// 设置窗口左侧导航分区。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsSection {
    General,
    Appearance,
    Agents,
    HiddenProjects,
    Updates,
}

impl SettingsSection {
    const ALL: [Self; 5] = [
        Self::General,
        Self::Appearance,
        Self::Agents,
        Self::HiddenProjects,
        Self::Updates,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::General => tr!("常规", "General"),
            Self::Appearance => tr!("外观与主题", "Appearance"),
            Self::Agents => tr!("软件启用", "Apps"),
            Self::HiddenProjects => tr!("隐藏项目", "Hidden projects"),
            Self::Updates => tr!("更新", "Updates"),
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Self::General => tr!(
                "界面语言、排版字体与系统集成偏好",
                "Interface language, typography, and system behavior"
            ),
            Self::Appearance => tr!(
                "切换浅色、深色或跟随系统，并选择内置配色主题",
                "Choose system, light, or dark appearance and color theme"
            ),
            Self::Agents => tr!(
                "控制参与扫描与侧栏展示的 AI Agent 及编辑器",
                "Choose which AI agents and editors are scanned and shown"
            ),
            Self::HiddenProjects => tr!(
                "管理已从主列表隐藏的项目，可随时恢复显示",
                "Manage projects hidden from the main list and restore them anytime"
            ),
            Self::Updates => tr!(
                "查看版本状态并配置 GitHub Releases 自动更新检查",
                "Inspect app version and configure GitHub Releases update checks"
            ),
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::General => IconName::Settings2,
            Self::Appearance => IconName::Palette,
            Self::Agents => IconName::Bot,
            Self::HiddenProjects => IconName::EyeOff,
            Self::Updates => IconName::RefreshCw,
        }
    }
}

/// 侧栏导航徽标所需的轻量摘要状态。
struct NavMeta {
    enabled_agents: usize,
    total_agents: usize,
    hidden_count: usize,
    has_update_available: bool,
}

/// 打开重构后的分栏设置弹窗。
pub(crate) fn open_settings_dialog(
    parent_entity: Entity<ProjectWindow>,
    initial_font_family: Option<&str>,
    window: &mut Window,
    cx: &mut Context<ProjectWindow>,
) {
    let families = cx.text_system().all_font_names();
    let selected_font = initial_font_family
        .and_then(|family| families.iter().position(|name| name == family))
        .map(IndexPath::new);

    let font_select = cx.new(|cx| {
        SelectState::new(SearchableVec::new(families), selected_font, window, cx).searchable(true)
    });
    let theme_search_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(theme_search_placeholder())
            .clean_on_escape()
    });
    let agent_search_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(agent_search_placeholder())
            .clean_on_escape()
    });
    let hidden_search_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(hidden_search_placeholder())
            .clean_on_escape()
    });

    let parent = parent_entity.downgrade();
    let panel = cx.new(|cx| {
        let font_sub = cx.subscribe_in(
            &font_select,
            window,
            |this: &mut SettingsPanel, _, event, window, cx| {
                let SelectEvent::Confirm(family) = event;
                let family = family.clone();
                this.with_parent(cx, |parent, pcx| {
                    parent.set_ui_font_family(family, window, pcx);
                });
            },
        );
        let theme_search_sub = cx.subscribe_in(
            &theme_search_input,
            window,
            |this: &mut SettingsPanel, state, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.theme_query = state.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );
        let agent_search_sub = cx.subscribe_in(
            &agent_search_input,
            window,
            |this: &mut SettingsPanel, state, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.agent_query = state.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );
        let hidden_search_sub = cx.subscribe_in(
            &hidden_search_input,
            window,
            |this: &mut SettingsPanel, state, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.hidden_query = state.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );
        let parent_sub = cx.observe(&parent_entity, |_, _, cx| cx.notify());

        SettingsPanel {
            parent,
            section: SettingsSection::General,
            last_language: i18n::current(),
            font_select,
            theme_search_input,
            theme_query: String::new(),
            agent_search_input,
            agent_query: String::new(),
            hidden_search_input,
            hidden_query: String::new(),
            _subscriptions: vec![
                font_sub,
                theme_search_sub,
                agent_search_sub,
                hidden_search_sub,
                parent_sub,
            ],
        }
    });

    window.open_dialog(cx, move |dialog, _, _| {
        let panel = panel.clone();
        dialog
            .w(px(SETTINGS_DIALOG_WIDTH))
            .h(px(SETTINGS_DIALOG_HEIGHT))
            .p_0()
            .overflow_hidden()
            .centered()
            .close_button(false)
            .content(move |content, _, _| {
                content
                    .size_full()
                    .min_h_0()
                    .gap_0()
                    .overflow_hidden()
                    .child(panel.clone())
            })
    });
}

fn theme_search_placeholder() -> &'static str {
    tr!("搜索配色主题...", "Search color themes...")
}

fn agent_search_placeholder() -> &'static str {
    tr!("搜索软件名称...", "Search apps...")
}

fn hidden_search_placeholder() -> &'static str {
    tr!("搜索隐藏项目路径...", "Search hidden projects...")
}

/// 从路径文本中提取末级目录名称作为隐藏项目主标题。
fn hidden_project_display_name(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return path;
    }
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(trimmed)
}

/// 分栏设置面板，按左侧导航按需渲染当前分区内容。
struct SettingsPanel {
    parent: WeakEntity<ProjectWindow>,
    section: SettingsSection,
    last_language: Language,
    font_select: Entity<SelectState<SearchableVec<String>>>,
    theme_search_input: Entity<InputState>,
    theme_query: String,
    agent_search_input: Entity<InputState>,
    agent_query: String,
    hidden_search_input: Entity<InputState>,
    hidden_query: String,
    _subscriptions: Vec<Subscription>,
}

impl SettingsPanel {
    /// 界面语言切换后同步内部搜索框占位文案。
    fn sync_localized_placeholders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = i18n::current();
        if current == self.last_language {
            return;
        }
        self.last_language = current;
        self.theme_search_input.update(cx, |input, cx| {
            input.set_placeholder(theme_search_placeholder(), window, cx);
        });
        self.agent_search_input.update(cx, |input, cx| {
            input.set_placeholder(agent_search_placeholder(), window, cx);
        });
        self.hidden_search_input.update(cx, |input, cx| {
            input.set_placeholder(hidden_search_placeholder(), window, cx);
        });
    }

    /// 渲染左侧分类导航栏，复用主界面一致的 Sidebar 与 SidebarMenuItem 样式。
    fn render_sidebar(&self, meta: &NavMeta, cx: &mut Context<Self>) -> impl IntoElement {
        let item_label_style = StyleRefinement::default()
            .text_sm()
            .font_weight(FontWeight::NORMAL);

        let mut nav_menu = SidebarMenu::new();
        for section in SettingsSection::ALL {
            let is_active = self.section == section;
            let enabled_agents = meta.enabled_agents;
            let total_agents = meta.total_agents;
            let hidden_count = meta.hidden_count;
            let has_update_available = meta.has_update_available;

            let mut item = SidebarMenuItem::new(section.title())
                .label_style(item_label_style.clone())
                .icon(section.icon())
                .active(is_active)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.section != section {
                        this.section = section;
                        cx.notify();
                    }
                }));

            item = match section {
                SettingsSection::Agents => item.suffix(move |_, cx| {
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("{enabled_agents}/{total_agents}"))
                }),
                SettingsSection::HiddenProjects if hidden_count > 0 => item.suffix(move |_, cx| {
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(hidden_count.to_string())
                }),
                SettingsSection::Updates if has_update_available => item.suffix(|_, cx| {
                    div()
                        .size(px(7.0))
                        .rounded(px(999.0))
                        .bg(cx.theme().primary)
                }),
                _ => item,
            };

            nav_menu = nav_menu.child(item);
        }

        Sidebar::new("settings-sidebar")
            .side(Side::Left)
            .collapsible(SidebarCollapsible::None)
            .collapsed(false)
            .w(px(SETTINGS_SIDEBAR_WIDTH))
            .h_full()
            .header(
                h_flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .child(
                        Icon::new(IconName::Settings)
                            .small()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(cx.theme().foreground)
                            .child(tr!("设置", "Settings")),
                    ),
            )
            .footer(
                div()
                    .w_full()
                    .px_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(cx.theme().sidebar_border.opacity(0.6))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("ProjPanel {APP_VERSION}")),
            )
            .child(nav_menu)
    }

    /// 渲染右侧固定页头（当前分区标题、说明与关闭按钮）。
    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .flex_none()
            .w_full()
            .items_start()
            .justify_between()
            .gap_3()
            .px_5()
            .py_3p5()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(cx.theme().foreground)
                            .child(self.section.title()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(self.section.subtitle()),
                    ),
            )
            .child(
                Button::new("settings-close")
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .accessibility_label(tr!("关闭设置", "Close settings"))
                    .on_click(|_, window, cx| {
                        window.close_dialog(cx);
                    }),
            )
    }

    /// 渲染带标题和统一边框圆角的分组卡片。
    fn render_section_card(
        &self,
        title: impl Into<SharedString>,
        trailing: Option<AnyElement>,
        rows: Vec<AnyElement>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut body = v_flex()
            .w_full()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().group_box)
            .overflow_hidden();

        for (idx, row) in rows.into_iter().enumerate() {
            body = body.child(
                div()
                    .w_full()
                    .when(idx > 0, |el| {
                        el.border_t_1().border_color(cx.theme().border.opacity(0.7))
                    })
                    .child(row),
            );
        }

        v_flex()
            .w_full()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(cx.theme().muted_foreground)
                            .child(title.into()),
                    )
                    .when_some(trailing, |el, node| el.child(node)),
            )
            .child(body)
            .into_any_element()
    }

    /// 渲染左标题说明、右操作控件的标准设置行。
    fn render_setting_row(
        &self,
        title: impl Into<SharedString>,
        description: Option<SharedString>,
        control: impl IntoElement,
        cx: &Context<Self>,
    ) -> AnyElement {
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_4()
            .px_3p5()
            .py_3()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(cx.theme().foreground)
                            .child(title.into()),
                    )
                    .when_some(description, |el, desc| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(desc),
                        )
                    }),
            )
            .child(div().flex_none().child(control))
            .into_any_element()
    }

    /// 渲染「常规」分区。
    fn render_general(
        &self,
        font_size: u8,
        #[cfg(target_os = "macos")] hide_dock_icon: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut language_buttons = h_flex().gap_1p5();
        for language in Language::ALL {
            let is_selected = language == i18n::current();
            let button = Button::new(SharedString::from(format!("lang-{}", language.index())))
                .small()
                .label(language.native_name())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.with_parent(cx, |panel, pcx| panel.set_language(language, window, pcx));
                }));
            language_buttons = language_buttons.child(if is_selected {
                button.primary()
            } else {
                button.outline()
            });
        }

        let is_default_size = font_size == DEFAULT_UI_FONT_SIZE;
        let size_desc = if is_default_size {
            SharedString::from(tr_fmt!(
                "当前 {font_size} px（默认）",
                "Current {font_size} px (default)"
            ))
        } else {
            SharedString::from(tr_fmt!(
                "当前 {font_size} px（范围 {MIN_UI_FONT_SIZE}–{MAX_UI_FONT_SIZE} px）",
                "Current {font_size} px (range {MIN_UI_FONT_SIZE}–{MAX_UI_FONT_SIZE} px)"
            ))
        };

        let size_controls = h_flex()
            .items_center()
            .gap_1p5()
            .child(
                Button::new("font-smaller")
                    .outline()
                    .small()
                    .icon(IconName::Minus)
                    .accessibility_label(tr!("缩小文字", "Decrease text size"))
                    .disabled(font_size <= MIN_UI_FONT_SIZE)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let next = font_size.saturating_sub(1);
                        this.with_parent(cx, |panel, pcx| {
                            panel.set_ui_font_size(next, window, pcx);
                        });
                    })),
            )
            .child(
                div()
                    .min_w(px(52.0))
                    .text_center()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(cx.theme().foreground)
                    .child(format!("{font_size} px")),
            )
            .child(
                Button::new("font-larger")
                    .outline()
                    .small()
                    .icon(IconName::Plus)
                    .accessibility_label(tr!("放大文字", "Increase text size"))
                    .disabled(font_size >= MAX_UI_FONT_SIZE)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let next = font_size.saturating_add(1);
                        this.with_parent(cx, |panel, pcx| {
                            panel.set_ui_font_size(next, window, pcx);
                        });
                    })),
            )
            .child(
                Button::new("font-size-reset")
                    .ghost()
                    .small()
                    .label(tr!("恢复默认", "Reset"))
                    .accessibility_label(tr!("恢复默认字号", "Reset text size"))
                    .disabled(is_default_size)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.with_parent(cx, |panel, pcx| {
                            panel.set_ui_font_size(DEFAULT_UI_FONT_SIZE, window, pcx);
                        });
                    })),
            );

        let font_label = tr!("文字字体", "Font family");
        let font_row = v_flex()
            .w_full()
            .px_3p5()
            .py_3()
            .gap_2p5()
            .child(
                v_flex()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(cx.theme().foreground)
                            .child(font_label),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr!(
                                "留空或清除后恢复跟随系统默认字体",
                                "Clear selection to follow the system default font"
                            )),
                    ),
            )
            .child(
                Select::new(&self.font_select)
                    .accessibility_label(font_label)
                    .placeholder(tr!("跟随系统", "System default"))
                    .search_placeholder(tr!("搜索字体", "Search fonts"))
                    .cleanable(true)
                    .w_full(),
            )
            .child(
                div()
                    .w_full()
                    .px_3()
                    .py_2()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().background)
                    .border_1()
                    .border_color(cx.theme().border.opacity(0.7))
                    .text_size(px(f32::from(font_size)))
                    .text_color(cx.theme().foreground)
                    .child(tr!(
                        "预览：ProjPanel 聚合管理本机 AI Agent 项目 · 0123456789",
                        "Preview: ProjPanel aggregates local AI agent projects · 0123456789"
                    )),
            )
            .into_any_element();

        let typography_card = self.render_section_card(
            tr!("语言与排版", "Language & Typography"),
            None,
            vec![
                self.render_setting_row(
                    tr!("界面语言", "Interface language"),
                    Some(SharedString::from(tr!(
                        "切换主窗口、设置面板与托盘菜单的显示语言",
                        "Applies to the main window, settings, and tray menu"
                    ))),
                    language_buttons,
                    cx,
                ),
                self.render_setting_row(
                    tr!("文字大小", "Text size"),
                    Some(size_desc),
                    size_controls,
                    cx,
                ),
                font_row,
            ],
            cx,
        );

        let container = v_flex().w_full().gap_4().child(typography_card);

        #[cfg(target_os = "macos")]
        let container = container.child(self.render_section_card(
            tr!("系统集成", "System"),
            None,
            vec![self.render_setting_row(
                tr!("隐藏 Dock 栏图标", "Hide Dock icon"),
                Some(SharedString::from(tr!(
                    "隐藏后仍可通过顶部菜单栏托盘图标打开",
                    "Still accessible from the menu bar tray icon"
                ))),
                Switch::new("switch-hide-dock-icon")
                    .small()
                    .checked(hide_dock_icon)
                    .on_change(cx.listener(|this, checked: &bool, window, cx| {
                        let checked = *checked;
                        this.with_parent(cx, |panel, pcx| {
                            panel.set_hide_dock_icon(checked, window, pcx)
                        });
                    })),
                cx,
            )],
            cx,
        ));

        container.into_any_element()
    }

    /// 渲染单个配色主题缩略预览卡片。
    fn render_theme_card(
        &self,
        preset: &'static ThemePreset,
        is_selected: bool,
        is_dark: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = preview_colors(preset, is_dark);
        let theme_id = preset.id;

        div()
            .id(SharedString::from(format!("theme-opt-{}", preset.id)))
            .flex_1()
            .min_w_0()
            .p_2p5()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(if is_selected {
                cx.theme().list_active_border
            } else {
                cx.theme().border.opacity(0.75)
            })
            .bg(if is_selected {
                cx.theme().list_active
            } else {
                cx.theme().group_box
            })
            .hover(|s| s.bg(cx.theme().list_hover))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.with_parent(cx, |panel, pcx| {
                    panel.set_theme_name(theme_id, window, pcx);
                });
            }))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2p5()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_2p5()
                            .child(
                                // 迷你窗口预览色块，直观呈现背景、表面、前景与强调色
                                h_flex()
                                    .flex_none()
                                    .w(px(38.0))
                                    .h(px(26.0))
                                    .rounded(px(5.0))
                                    .border_1()
                                    .border_color(colors.border)
                                    .bg(colors.background)
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .w(px(12.0))
                                            .h_full()
                                            .bg(colors.surface)
                                            .border_r_1()
                                            .border_color(colors.border),
                                    )
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .h_full()
                                            .justify_center()
                                            .gap(px(3.0))
                                            .px(px(4.0))
                                            .child(
                                                div()
                                                    .w(px(12.0))
                                                    .h(px(3.0))
                                                    .rounded(px(2.0))
                                                    .bg(colors.primary),
                                            )
                                            .child(
                                                div()
                                                    .w(px(16.0))
                                                    .h(px(2.0))
                                                    .rounded(px(2.0))
                                                    .bg(colors.foreground.opacity(0.55)),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .font_weight(if is_selected {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(cx.theme().foreground)
                                    .child(preset.name),
                            ),
                    )
                    .when(is_selected, |el| {
                        el.child(
                            Icon::new(IconName::Check)
                                .xsmall()
                                .text_color(cx.theme().primary),
                        )
                    }),
            )
            .into_any_element()
    }

    /// 渲染「外观与主题」分区。
    fn render_appearance(
        &self,
        active_theme_id: &str,
        appearance: ThemeAppearance,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_dark = cx.theme().is_dark();

        let mut mode_cards = h_flex().w_full().gap_2p5();
        for (idx, mode) in ThemeAppearance::ALL.iter().copied().enumerate() {
            let is_selected = mode == appearance;
            let (label, icon) = match mode {
                ThemeAppearance::System => (
                    tr!("跟随系统", "System"),
                    Icon::new(LucideIconName::Monitor),
                ),
                ThemeAppearance::Light => (tr!("浅色", "Light"), Icon::new(IconName::Sun)),
                ThemeAppearance::Dark => (tr!("深色", "Dark"), Icon::new(IconName::Moon)),
            };

            mode_cards = mode_cards.child(
                div()
                    .id(SharedString::from(format!("appearance-mode-{idx}")))
                    .flex_1()
                    .min_w_0()
                    .px_3()
                    .py_2p5()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(if is_selected {
                        cx.theme().list_active_border
                    } else {
                        cx.theme().border.opacity(0.75)
                    })
                    .bg(if is_selected {
                        cx.theme().list_active
                    } else {
                        cx.theme().group_box
                    })
                    .hover(|s| s.bg(cx.theme().list_hover))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.with_parent(cx, |panel, pcx| {
                            panel.set_theme_appearance(mode, window, pcx);
                        });
                    }))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(icon.small().text_color(if is_selected {
                                        cx.theme().primary
                                    } else {
                                        cx.theme().muted_foreground
                                    }))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(if is_selected {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(cx.theme().foreground)
                                            .child(label),
                                    ),
                            )
                            .when(is_selected, |el| {
                                el.child(
                                    Icon::new(IconName::Check)
                                        .xsmall()
                                        .text_color(cx.theme().primary),
                                )
                            }),
                    ),
            );
        }

        let query_lower = self.theme_query.trim().to_lowercase();
        let filtered_themes: Vec<&'static ThemePreset> = all_themes()
            .iter()
            .filter(|preset| {
                query_lower.is_empty()
                    || preset.name.to_lowercase().contains(&query_lower)
                    || preset.id.to_lowercase().contains(&query_lower)
            })
            .collect();

        let themes_body: AnyElement = if filtered_themes.is_empty() {
            div()
                .w_full()
                .py_6()
                .text_center()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(tr!("没有匹配的配色主题", "No matching color themes"))
                .into_any_element()
        } else {
            let mut grid = v_flex().w_full().gap_2();
            for pair in filtered_themes.chunks(2) {
                let mut row = h_flex().w_full().gap_2();
                for preset in pair {
                    let is_selected = preset.id.eq_ignore_ascii_case(active_theme_id);
                    row = row.child(self.render_theme_card(preset, is_selected, is_dark, cx));
                }
                if pair.len() == 1 {
                    row = row.child(div().flex_1());
                }
                grid = grid.child(row);
            }
            grid.into_any_element()
        };

        v_flex()
            .w_full()
            .gap_4()
            .child(
                v_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(cx.theme().muted_foreground)
                            .child(tr!("外观模式", "Appearance mode")),
                    )
                    .child(mode_cards),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap_2p5()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(cx.theme().muted_foreground)
                                    .child(tr_fmt!(
                                        "配色主题（{} 套）",
                                        "Color themes ({})",
                                        filtered_themes.len()
                                    )),
                            )
                            .child(
                                div().w(px(200.0)).child(
                                    Input::new(&self.theme_search_input)
                                        .small()
                                        .cleanable(true)
                                        .prefix(
                                            Icon::new(IconName::Search)
                                                .xsmall()
                                                .text_color(cx.theme().muted_foreground),
                                        ),
                                ),
                            ),
                    )
                    .child(themes_body),
            )
            .into_any_element()
    }

    /// 渲染「软件启用」分区。
    fn render_agents(
        &self,
        agent_items: Vec<(AgentKind, bool, usize)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let total = agent_items.len();
        let enabled_count = agent_items
            .iter()
            .filter(|(_, enabled, _)| *enabled)
            .count();
        let all_enabled = enabled_count == total;
        let none_enabled = enabled_count == 0;

        let query_lower = self.agent_query.trim().to_lowercase();
        let filtered: Vec<(AgentKind, bool, usize)> = agent_items
            .into_iter()
            .filter(|(agent, _, _)| {
                query_lower.is_empty()
                    || agent.display_name().to_lowercase().contains(&query_lower)
                    || agent.short_label().to_lowercase().contains(&query_lower)
                    || agent.id().to_lowercase().contains(&query_lower)
            })
            .collect();

        let toolbar = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.agent_search_input)
                        .small()
                        .cleanable(true)
                        .prefix(
                            Icon::new(IconName::Search)
                                .xsmall()
                                .text_color(cx.theme().muted_foreground),
                        ),
                ),
            )
            .child(
                h_flex()
                    .flex_none()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Button::new("agents-enable-all")
                            .outline()
                            .small()
                            .disabled(all_enabled)
                            .label(tr!("全部启用", "Enable all"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.with_parent(cx, |panel, pcx| {
                                    panel.set_all_agents_enabled(true, window, pcx);
                                });
                            })),
                    )
                    .child(
                        Button::new("agents-disable-all")
                            .ghost()
                            .small()
                            .disabled(none_enabled)
                            .label(tr!("全部禁用", "Disable all"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.with_parent(cx, |panel, pcx| {
                                    panel.set_all_agents_enabled(false, window, pcx);
                                });
                            })),
                    ),
            );

        let summary = div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(tr_fmt!(
                "已启用 {enabled_count} / {total} 个软件；关闭后不扫描，也不在左侧展示",
                "{enabled_count} of {total} apps enabled; disabled apps are not scanned or shown in the sidebar"
            ));

        let grid_body: AnyElement = if filtered.is_empty() {
            div()
                .w_full()
                .py_6()
                .text_center()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(tr!("没有匹配的软件", "No matching apps"))
                .into_any_element()
        } else {
            let mut grid = v_flex().w_full().gap_2();
            for pair in filtered.chunks(2) {
                let mut row = h_flex().w_full().gap_2();
                for &(agent, enabled, project_count) in pair {
                    let count_text = if project_count > 0 {
                        tr_fmt!("{project_count} 个项目", "{project_count} projects")
                    } else if enabled {
                        tr!("暂无项目", "No projects").to_string()
                    } else {
                        tr!("已禁用", "Disabled").to_string()
                    };

                    row = row.child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .px_3()
                            .py_2()
                            .rounded(cx.theme().radius)
                            .border_1()
                            .border_color(if enabled {
                                cx.theme().border.opacity(0.8)
                            } else {
                                cx.theme().border.opacity(0.45)
                            })
                            .bg(if enabled {
                                cx.theme().group_box
                            } else {
                                cx.theme().muted.opacity(0.35)
                            })
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap_2p5()
                                    .child(agent_icon(agent, cx).small())
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap(px(1.0))
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_sm()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(if enabled {
                                                        cx.theme().foreground
                                                    } else {
                                                        cx.theme().muted_foreground
                                                    })
                                                    .child(agent.display_name()),
                                            )
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(count_text),
                                            ),
                                    ),
                            )
                            .child(
                                Switch::new(SharedString::from(format!(
                                    "switch-agent-{}",
                                    agent.id()
                                )))
                                .small()
                                .checked(enabled)
                                .on_change(cx.listener(
                                    move |this, checked: &bool, window, cx| {
                                        let checked = *checked;
                                        this.with_parent(cx, |panel, pcx| {
                                            panel.set_agent_enabled(agent, checked, window, pcx);
                                        });
                                    },
                                )),
                            ),
                    );
                }
                if pair.len() == 1 {
                    row = row.child(div().flex_1());
                }
                grid = grid.child(row);
            }
            grid.into_any_element()
        };

        v_flex()
            .w_full()
            .gap_3()
            .child(toolbar)
            .child(summary)
            .child(grid_body)
            .into_any_element()
    }

    /// 渲染「隐藏项目」分区。
    fn render_hidden_projects(
        &self,
        mut hidden: Vec<(String, String)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if hidden.is_empty() {
            return div()
                .w_full()
                .py_8()
                .child(
                    Empty::new().header(
                        EmptyHeader::new()
                            .media(
                                EmptyMedia::new()
                                    .with_variant(EmptyMediaVariant::Icon)
                                    .child(Icon::new(IconName::EyeOff)),
                            )
                            .title(
                                EmptyTitle::new()
                                    .child(tr!("没有隐藏的项目", "No hidden projects")),
                            )
                            .description(EmptyDescription::new().child(tr!(
                                "可在项目详情面板中关闭显示开关来隐藏不需要关注的项目。",
                                "Turn off the visibility switch in a project's detail panel to hide it."
                            ))),
                    ),
                )
                .into_any_element();
        }

        hidden.sort_by(|a, b| a.1.cmp(&b.1));
        let total_hidden = hidden.len();
        let query_lower = self.hidden_query.trim().to_lowercase();
        let filtered: Vec<(String, String)> = hidden
            .into_iter()
            .filter(|(_, path)| {
                query_lower.is_empty() || path.to_lowercase().contains(&query_lower)
            })
            .collect();

        let toolbar = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.hidden_search_input)
                        .small()
                        .cleanable(true)
                        .prefix(
                            Icon::new(IconName::Search)
                                .xsmall()
                                .text_color(cx.theme().muted_foreground),
                        ),
                ),
            )
            .child(
                Button::new("hidden-unhide-all")
                    .outline()
                    .small()
                    .icon(IconName::Eye)
                    .label(tr!("全部恢复", "Unhide all"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.with_parent(cx, |panel, pcx| {
                            panel.unhide_all_projects(window, pcx);
                        });
                    })),
            );

        let list_body: AnyElement = if filtered.is_empty() {
            div()
                .w_full()
                .py_6()
                .text_center()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(tr!("没有匹配的隐藏项目", "No matching hidden projects"))
                .into_any_element()
        } else {
            let unhide_label = tr!("取消隐藏", "Unhide");
            let rows: Vec<AnyElement> = filtered
                .into_iter()
                .enumerate()
                .map(|(idx, (key, path))| {
                    let display_name = hidden_project_display_name(&path).to_string();
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_3p5()
                        .py_2p5()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .truncate()
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(cx.theme().foreground)
                                        .child(display_name),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(path),
                                ),
                        )
                        .child(
                            Button::new(SharedString::from(format!("unhide-{idx}")))
                                .outline()
                                .small()
                                .flex_none()
                                .icon(IconName::Eye)
                                .label(unhide_label)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.with_parent(cx, |panel, pcx| {
                                        panel.unhide_project(&key, window, pcx);
                                    });
                                })),
                        )
                        .into_any_element()
                })
                .collect();

            self.render_section_card(
                tr_fmt!(
                    "已隐藏项目（{total_hidden}）",
                    "Hidden projects ({total_hidden})"
                ),
                None,
                rows,
                cx,
            )
        };

        v_flex()
            .w_full()
            .gap_3()
            .child(toolbar)
            .child(list_body)
            .into_any_element()
    }

    /// 渲染「更新」分区。
    fn render_updates(
        &self,
        auto_check_updates: bool,
        frequency: UpdateCheckFrequency,
        last_checked_at: Option<i64>,
        update_state: &UpdateCheckState,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_checking = matches!(update_state, UpdateCheckState::Checking);
        let available_release = match update_state {
            UpdateCheckState::Available(release) => Some(release.clone()),
            _ => None,
        };

        let (status_text, status_color) = match update_state {
            UpdateCheckState::Idle => (
                tr!(
                    "通过 GitHub Releases 检测新版本",
                    "Checks GitHub Releases for newer versions"
                )
                .to_string(),
                cx.theme().muted_foreground,
            ),
            UpdateCheckState::Checking => (
                tr!(
                    "正在从 GitHub Releases 检查更新...",
                    "Checking GitHub Releases for updates..."
                )
                .to_string(),
                cx.theme().muted_foreground,
            ),
            UpdateCheckState::UpToDate { .. } => (
                tr_fmt!(
                    "当前已是最新版本（{APP_VERSION}）",
                    "You are on the latest version ({APP_VERSION})"
                ),
                cx.theme().green,
            ),
            UpdateCheckState::Available(release) => (
                tr_fmt!(
                    "发现新版本 {}，请前往 GitHub Release 下载安装",
                    "New version {} is available on GitHub Releases",
                    release.tag_name
                ),
                cx.theme().primary,
            ),
            UpdateCheckState::Failed(err) => (
                tr_fmt!("检查更新失败：{err}", "Update check failed: {err}"),
                cx.theme().red,
            ),
        };

        let last_checked_text = last_checked_at
            .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
            .map(|dt| {
                let formatted = dt.with_timezone(&Local).format("%Y-%m-%d %H:%M");
                tr_fmt!("上次检查：{formatted}", "Last checked: {formatted}")
            });

        let mut action_row = h_flex().items_center().gap_2().child(
            Button::new("settings-check-updates")
                .outline()
                .small()
                .icon(IconName::RefreshCw)
                .loading(is_checking)
                .disabled(is_checking)
                .label(tr!("立即检查更新", "Check for updates"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.with_parent(cx, |panel, pcx| {
                        panel.trigger_update_check(true, window, pcx);
                    });
                })),
        );

        if let Some(release) = available_release {
            let release_url = release.html_url.clone();
            action_row = action_row.child(
                Button::new("settings-open-latest-release")
                    .primary()
                    .small()
                    .icon(LucideIconName::ExternalLink)
                    .label(tr_fmt!(
                        "前往 Release 下载 {}",
                        "Download {} on Release",
                        release.tag_name
                    ))
                    .on_click(move |_, _, cx| {
                        cx.open_url(&release_url);
                    }),
            );
        } else {
            action_row = action_row.child(
                Button::new("settings-open-releases-page")
                    .ghost()
                    .small()
                    .icon(LucideIconName::ExternalLink)
                    .label(tr!("打开 Releases 页面", "Open Releases page"))
                    .on_click(|_, _, cx| {
                        cx.open_url(GITHUB_RELEASES_URL);
                    }),
            );
        }

        let version_row = v_flex()
            .w_full()
            .px_3p5()
            .py_3()
            .gap_2p5()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(cx.theme().foreground)
                                    .child(tr!("当前版本", "Current version")),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(cx.theme().secondary)
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(cx.theme().foreground)
                                    .child(APP_VERSION),
                            ),
                    )
                    .when_some(last_checked_text, |el, text| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(text),
                        )
                    }),
            )
            .child(div().text_xs().text_color(status_color).child(status_text))
            .child(action_row)
            .into_any_element();

        let mut frequency_buttons = h_flex().gap_1p5();
        for (idx, item) in UpdateCheckFrequency::ALL.iter().copied().enumerate() {
            let label = match item {
                UpdateCheckFrequency::OnStartup => tr!("每次启动", "On startup"),
                UpdateCheckFrequency::Daily => tr!("每天", "Daily"),
                UpdateCheckFrequency::Weekly => tr!("每周", "Weekly"),
                UpdateCheckFrequency::Monthly => tr!("每月", "Monthly"),
            };
            let button = Button::new(SharedString::from(format!("update-freq-{idx}")))
                .small()
                .disabled(!auto_check_updates)
                .label(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.with_parent(cx, |panel, pcx| {
                        panel.set_update_check_frequency(item, window, pcx);
                    });
                }));
            frequency_buttons = frequency_buttons.child(if item == frequency {
                button.primary()
            } else {
                button.outline()
            });
        }

        let frequency_row = v_flex()
            .w_full()
            .px_3p5()
            .py_3()
            .gap_2()
            .when(!auto_check_updates, |el| el.opacity(0.6))
            .child(
                v_flex()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(cx.theme().foreground)
                            .child(tr!("更新检测频率", "Update check frequency")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr!(
                                "启用自动检查后，按该周期在后台检测新版本",
                                "Controls how often background update checks run"
                            )),
                    ),
            )
            .child(frequency_buttons)
            .into_any_element();

        v_flex()
            .w_full()
            .gap_4()
            .child(self.render_section_card(
                tr!("版本信息", "Version"),
                None,
                vec![version_row],
                cx,
            ))
            .child(self.render_section_card(
                tr!("自动检测策略", "Automatic checks"),
                None,
                vec![
                    self.render_setting_row(
                        tr!("自动检查更新", "Automatic update checks"),
                        Some(SharedString::from(tr!(
                            "关闭后不再自动检测，仅可通过上方按钮手动检查",
                            "When disabled, updates are only checked manually"
                        ))),
                        Switch::new("switch-auto-check-updates")
                            .small()
                            .checked(auto_check_updates)
                            .on_change(cx.listener(|this, checked: &bool, window, cx| {
                                let checked = *checked;
                                this.with_parent(cx, |panel, pcx| {
                                    panel.set_auto_check_updates(checked, window, pcx);
                                });
                            })),
                        cx,
                    ),
                    frequency_row,
                ],
                cx,
            ))
            .into_any_element()
    }

    /// 更新主窗口状态并刷新设置面板。
    fn with_parent(
        &self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut ProjectWindow, &mut Context<ProjectWindow>),
    ) {
        if let Some(parent) = self.parent.upgrade() {
            parent.update(cx, f);
        }
        cx.notify();
    }
}

impl Render for SettingsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_localized_placeholders(window, cx);

        let Some(parent) = self.parent.upgrade() else {
            return div().into_any_element();
        };

        // 计算左侧导航徽标摘要，同时仅提取当前激活分区所需的数据。
        let (nav_meta, content) = {
            let panel = parent.read(cx);
            let config = panel.app_config();
            let total_agents = AgentKind::ALL.len();
            let enabled_agents = AgentKind::ALL
                .iter()
                .filter(|&&agent| config.is_agent_enabled(agent))
                .count();
            let meta = NavMeta {
                enabled_agents,
                total_agents,
                hidden_count: config.hidden_projects.len(),
                has_update_available: matches!(
                    panel.update_state(),
                    UpdateCheckState::Available(_)
                ),
            };

            let section_data = match self.section {
                SettingsSection::General => {
                    let font_size = config.effective_ui_font_size();
                    #[cfg(target_os = "macos")]
                    let hide_dock_icon = config.hide_dock_icon;
                    SectionData::General {
                        font_size,
                        #[cfg(target_os = "macos")]
                        hide_dock_icon,
                    }
                }
                SettingsSection::Appearance => SectionData::Appearance {
                    active_theme_id: config.effective_theme_id().to_string(),
                    appearance: config.theme_appearance,
                },
                SettingsSection::Agents => SectionData::Agents(
                    AgentKind::ALL
                        .iter()
                        .map(|&agent| {
                            (
                                agent,
                                config.is_agent_enabled(agent),
                                panel.agent_project_count(agent),
                            )
                        })
                        .collect(),
                ),
                SettingsSection::HiddenProjects => SectionData::HiddenProjects(
                    config
                        .hidden_projects
                        .iter()
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect(),
                ),
                SettingsSection::Updates => SectionData::Updates {
                    auto_check_updates: config.auto_check_updates,
                    frequency: config.update_check_frequency,
                    last_checked_at: config.last_update_check_at,
                    update_state: panel.update_state().clone(),
                },
            };
            (meta, section_data)
        };

        let section_content = match content {
            SectionData::General {
                font_size,
                #[cfg(target_os = "macos")]
                hide_dock_icon,
            } => self.render_general(
                font_size,
                #[cfg(target_os = "macos")]
                hide_dock_icon,
                cx,
            ),
            SectionData::Appearance {
                active_theme_id,
                appearance,
            } => self.render_appearance(&active_theme_id, appearance, cx),
            SectionData::Agents(items) => self.render_agents(items, cx),
            SectionData::HiddenProjects(hidden) => self.render_hidden_projects(hidden, cx),
            SectionData::Updates {
                auto_check_updates,
                frequency,
                last_checked_at,
                update_state,
            } => self.render_updates(
                auto_check_updates,
                frequency,
                last_checked_at,
                &update_state,
                cx,
            ),
        };

        h_flex()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.render_sidebar(&nav_meta, cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .min_h_0()
                    .overflow_hidden()
                    .child(self.render_header(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scrollbar()
                            .id(SharedString::from(format!(
                                "settings-content-{:?}",
                                self.section
                            )))
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .px_5()
                                    .py_4()
                                    .child(section_content),
                            ),
                    ),
            )
            .into_any_element()
    }
}

/// 按当前分区按需提取的渲染数据快照。
enum SectionData {
    General {
        font_size: u8,
        #[cfg(target_os = "macos")]
        hide_dock_icon: bool,
    },
    Appearance {
        active_theme_id: String,
        appearance: ThemeAppearance,
    },
    Agents(Vec<(AgentKind, bool, usize)>),
    HiddenProjects(Vec<(String, String)>),
    Updates {
        auto_check_updates: bool,
        frequency: UpdateCheckFrequency,
        last_checked_at: Option<i64>,
        update_state: UpdateCheckState,
    },
}

#[cfg(test)]
mod tests {
    use super::hidden_project_display_name;

    #[test]
    fn extracts_leaf_directory_name_for_hidden_projects() {
        assert_eq!(
            hidden_project_display_name("/Users/demo/workspace/projPanel"),
            "projPanel"
        );
        assert_eq!(
            hidden_project_display_name("/Users/demo/workspace/projPanel/"),
            "projPanel"
        );
        assert_eq!(
            hidden_project_display_name(r"C:\Users\demo\projPanel\"),
            "projPanel"
        );
        assert_eq!(hidden_project_display_name("/"), "/");
    }
}
