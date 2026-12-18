use std::rc::Rc;

use gpui_kit::component::{
    ActiveTheme, ColorName, Theme, ThemeConfig, ThemeConfigColors, ThemeMode, ThemeRegistry,
};
use gpui_kit::{App, Global, Hsla, SharedString, Window, px, rgb};

use crate::app_icon::apply_dock_icon;
use crate::config::{AppConfig, DEFAULT_THEME_ID, ThemeAppearance};
use crate::model::AgentKind;

/// 单个浅色或深色主题变体的核心调色板。
#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub background: &'static str,
    pub surface: &'static str,
    pub chrome: &'static str,
    pub muted: &'static str,
    pub border: &'static str,
    pub foreground: &'static str,
    pub muted_foreground: &'static str,
    pub primary: &'static str,
    pub primary_foreground: &'static str,
    pub primary_hover: &'static str,
    pub secondary: &'static str,
    pub hover: &'static str,
    pub active_bg: &'static str,
    pub active_border: &'static str,
    pub switch_bg: &'static str,
    pub scrollbar_thumb: &'static str,
}

/// 内置主题家族定义，包含浅色与深色两套配色。
#[derive(Debug, Clone, Copy)]
pub struct ThemePreset {
    pub id: &'static str,
    pub name: &'static str,
    pub light_swatch: u32,
    pub dark_swatch: u32,
    pub light: Option<ThemePalette>,
    pub dark: Option<ThemePalette>,
}

/// 记录当前应用的外观跟随策略，供各窗口响应系统外观变更时查询。
struct ActiveAppearancePolicy(ThemeAppearance);

impl Global for ActiveAppearancePolicy {}

/// 全部内置配色主题（默认主题 + 20 套浅色/深色双变体预设）。
pub const THEME_PRESETS: &[ThemePreset] = &[
    ThemePreset {
        id: DEFAULT_THEME_ID,
        name: "Default",
        light_swatch: 0x3b82f6,
        dark_swatch: 0x60a5fa,
        light: None,
        dark: None,
    },
    ThemePreset {
        id: "aura",
        name: "Aura",
        light_swatch: 0x7c5cff,
        dark_swatch: 0xa277ff,
        light: Some(ThemePalette {
            background: "#f8f7fc",
            surface: "#f0edf9",
            chrome: "#f3f0fa",
            muted: "#e8e3f5",
            border: "#ddd6f0",
            foreground: "#1e1b2e",
            muted_foreground: "#645c7d",
            primary: "#7c5cff",
            primary_foreground: "#ffffff",
            primary_hover: "#6b48f5",
            secondary: "#e8e3f5",
            hover: "#eae4f7",
            active_bg: "#7c5cff22",
            active_border: "#7c5cff",
            switch_bg: "#cbc2e6",
            scrollbar_thumb: "#9b91b8cc",
        }),
        dark: Some(ThemePalette {
            background: "#15141b",
            surface: "#1c1b24",
            chrome: "#111016",
            muted: "#242230",
            border: "#2d2b3b",
            foreground: "#edecee",
            muted_foreground: "#9a94b0",
            primary: "#a277ff",
            primary_foreground: "#15141b",
            primary_hover: "#b491ff",
            secondary: "#272536",
            hover: "#252333",
            active_bg: "#a277ff29",
            active_border: "#a277ff",
            switch_bg: "#3b384d",
            scrollbar_thumb: "#6d6685cc",
        }),
    },
    ThemePreset {
        id: "aurora",
        name: "Aurora",
        light_swatch: 0x0f5132,
        dark_swatch: 0x34d399,
        light: Some(ThemePalette {
            background: "#f4faf7",
            surface: "#e9f4ee",
            chrome: "#edf7f2",
            muted: "#dfeee6",
            border: "#cbe2d6",
            foreground: "#10231b",
            muted_foreground: "#4b6b5c",
            primary: "#0f5132",
            primary_foreground: "#ffffff",
            primary_hover: "#0b3d26",
            secondary: "#dcece4",
            hover: "#e1f0e8",
            active_bg: "#0f51321f",
            active_border: "#157347",
            switch_bg: "#b8d4c5",
            scrollbar_thumb: "#7ea391cc",
        }),
        dark: Some(ThemePalette {
            background: "#0d1614",
            surface: "#13211e",
            chrome: "#0a1210",
            muted: "#1a2b27",
            border: "#233a35",
            foreground: "#e4f2ed",
            muted_foreground: "#89aba0",
            primary: "#34d399",
            primary_foreground: "#081c15",
            primary_hover: "#4adeaa",
            secondary: "#1d302c",
            hover: "#1a2d28",
            active_bg: "#34d39924",
            active_border: "#34d399",
            switch_bg: "#2d4a43",
            scrollbar_thumb: "#52786ecc",
        }),
    },
    ThemePreset {
        id: "ayu",
        name: "Ayu",
        light_swatch: 0x267f8c,
        dark_swatch: 0x39bae6,
        light: Some(ThemePalette {
            background: "#fafafa",
            surface: "#f3f4f5",
            chrome: "#f5f5f5",
            muted: "#eceeef",
            border: "#dfe3e6",
            foreground: "#5c6166",
            muted_foreground: "#828c99",
            primary: "#267f8c",
            primary_foreground: "#ffffff",
            primary_hover: "#1f6c78",
            secondary: "#e8ecef",
            hover: "#edf0f2",
            active_bg: "#267f8c1f",
            active_border: "#399ee6",
            switch_bg: "#cfd6dc",
            scrollbar_thumb: "#a3aeb8cc",
        }),
        dark: Some(ThemePalette {
            background: "#0b0e14",
            surface: "#11151c",
            chrome: "#0d1017",
            muted: "#161b24",
            border: "#1e2531",
            foreground: "#bfbdb6",
            muted_foreground: "#707a8c",
            primary: "#39bae6",
            primary_foreground: "#0b0e14",
            primary_hover: "#59c6eb",
            secondary: "#1a202b",
            hover: "#161c26",
            active_bg: "#39bae624",
            active_border: "#39bae6",
            switch_bg: "#2b3342",
            scrollbar_thumb: "#4f5a6ecc",
        }),
    },
    ThemePreset {
        id: "carbonfox",
        name: "Carbonfox",
        light_swatch: 0x0f62fe,
        dark_swatch: 0x78a9ff,
        light: Some(ThemePalette {
            background: "#f4f4f4",
            surface: "#ffffff",
            chrome: "#ebebeb",
            muted: "#e5e5e5",
            border: "#d4d4d4",
            foreground: "#161616",
            muted_foreground: "#525252",
            primary: "#0f62fe",
            primary_foreground: "#ffffff",
            primary_hover: "#0353e9",
            secondary: "#e0e0e0",
            hover: "#e8e8e8",
            active_bg: "#0f62fe1e",
            active_border: "#0f62fe",
            switch_bg: "#c6c6c6",
            scrollbar_thumb: "#8d8d8dcc",
        }),
        dark: Some(ThemePalette {
            background: "#161616",
            surface: "#1e1e1e",
            chrome: "#121212",
            muted: "#262626",
            border: "#353535",
            foreground: "#f2f4f8",
            muted_foreground: "#a2a9b0",
            primary: "#78a9ff",
            primary_foreground: "#161616",
            primary_hover: "#94bbff",
            secondary: "#2a2a2a",
            hover: "#262626",
            active_bg: "#78a9ff26",
            active_border: "#78a9ff",
            switch_bg: "#454545",
            scrollbar_thumb: "#6f6f6fcc",
        }),
    },
    ThemePreset {
        id: "catppuccin",
        name: "Catppuccin",
        light_swatch: 0x8839ef,
        dark_swatch: 0xcba6f7,
        light: Some(ThemePalette {
            background: "#eff1f5",
            surface: "#e6e9ef",
            chrome: "#dce0e8",
            muted: "#dce0e8",
            border: "#ccd0da",
            foreground: "#4c4f69",
            muted_foreground: "#6c6f85",
            primary: "#8839ef",
            primary_foreground: "#ffffff",
            primary_hover: "#7426db",
            secondary: "#dce0e8",
            hover: "#e0e4ec",
            active_bg: "#8839ef20",
            active_border: "#8839ef",
            switch_bg: "#bcc0cc",
            scrollbar_thumb: "#9ca0b0cc",
        }),
        dark: Some(ThemePalette {
            background: "#1e1e2e",
            surface: "#24273a",
            chrome: "#181825",
            muted: "#313244",
            border: "#45475a",
            foreground: "#cdd6f4",
            muted_foreground: "#a6adc8",
            primary: "#cba6f7",
            primary_foreground: "#1e1e2e",
            primary_hover: "#d8b9fa",
            secondary: "#313244",
            hover: "#2c2e42",
            active_bg: "#cba6f726",
            active_border: "#cba6f7",
            switch_bg: "#585b70",
            scrollbar_thumb: "#6c7086cc",
        }),
    },
    ThemePreset {
        id: "cursor",
        name: "Cursor",
        light_swatch: 0x2563eb,
        dark_swatch: 0x4c9aff,
        light: Some(ThemePalette {
            background: "#f7f7f8",
            surface: "#ffffff",
            chrome: "#f0f1f4",
            muted: "#ebedf0",
            border: "#dcdfe5",
            foreground: "#14161a",
            muted_foreground: "#5c6370",
            primary: "#2563eb",
            primary_foreground: "#ffffff",
            primary_hover: "#1d4ed8",
            secondary: "#e5e7eb",
            hover: "#eceef2",
            active_bg: "#2563eb1e",
            active_border: "#2563eb",
            switch_bg: "#cbd0d8",
            scrollbar_thumb: "#949ba8cc",
        }),
        dark: Some(ThemePalette {
            background: "#141414",
            surface: "#1b1b1c",
            chrome: "#101011",
            muted: "#242426",
            border: "#2e2e32",
            foreground: "#e8e8ea",
            muted_foreground: "#93949c",
            primary: "#4c9aff",
            primary_foreground: "#0e1116",
            primary_hover: "#6badff",
            secondary: "#26262a",
            hover: "#222226",
            active_bg: "#4c9aff26",
            active_border: "#4c9aff",
            switch_bg: "#3c3c42",
            scrollbar_thumb: "#64646ecc",
        }),
    },
    ThemePreset {
        id: "dracula",
        name: "Dracula",
        light_swatch: 0x644ac9,
        dark_swatch: 0xbd93f9,
        light: Some(ThemePalette {
            background: "#f8f8f2",
            surface: "#efefe8",
            chrome: "#ecece4",
            muted: "#e6e5dc",
            border: "#d5d3c8",
            foreground: "#282a36",
            muted_foreground: "#6272a4",
            primary: "#644ac9",
            primary_foreground: "#ffffff",
            primary_hover: "#533ab5",
            secondary: "#e2e1d8",
            hover: "#e8e7de",
            active_bg: "#644ac920",
            active_border: "#644ac9",
            switch_bg: "#c7c5b8",
            scrollbar_thumb: "#9592a6cc",
        }),
        dark: Some(ThemePalette {
            background: "#282a36",
            surface: "#2f3241",
            chrome: "#21222c",
            muted: "#383b4d",
            border: "#44475a",
            foreground: "#f8f8f2",
            muted_foreground: "#9ea9d0",
            primary: "#bd93f9",
            primary_foreground: "#1e1f29",
            primary_hover: "#cca8fb",
            secondary: "#3b3e52",
            hover: "#35384a",
            active_bg: "#bd93f926",
            active_border: "#bd93f9",
            switch_bg: "#52566e",
            scrollbar_thumb: "#6272a4cc",
        }),
    },
    ThemePreset {
        id: "everforest",
        name: "Everforest",
        light_swatch: 0x6f7f1a,
        dark_swatch: 0xa7c080,
        light: Some(ThemePalette {
            background: "#fdf6e3",
            surface: "#f4f0d9",
            chrome: "#efebd4",
            muted: "#eae4ca",
            border: "#d8d1b4",
            foreground: "#5c6a72",
            muted_foreground: "#829181",
            primary: "#6f7f1a",
            primary_foreground: "#fdf6e3",
            primary_hover: "#5d6b15",
            secondary: "#e6e0c5",
            hover: "#ece7ce",
            active_bg: "#8da10122",
            active_border: "#8da101",
            switch_bg: "#c9c2a6",
            scrollbar_thumb: "#9aa38fcc",
        }),
        dark: Some(ThemePalette {
            background: "#2d353b",
            surface: "#343f44",
            chrome: "#272e33",
            muted: "#3d484d",
            border: "#475258",
            foreground: "#d3c6aa",
            muted_foreground: "#9da9a0",
            primary: "#a7c080",
            primary_foreground: "#232a2e",
            primary_hover: "#b7cd94",
            secondary: "#3d484d",
            hover: "#3a454b",
            active_bg: "#a7c08026",
            active_border: "#a7c080",
            switch_bg: "#536066",
            scrollbar_thumb: "#7a8478cc",
        }),
    },
    ThemePreset {
        id: "fields-of-the-shire",
        name: "Fields of the Shire",
        light_swatch: 0x4a5d23,
        dark_swatch: 0x95b359,
        light: Some(ThemePalette {
            background: "#f6f4ec",
            surface: "#edeae0",
            chrome: "#eae6da",
            muted: "#e4dfd1",
            border: "#d2ccb9",
            foreground: "#2c3322",
            muted_foreground: "#636b55",
            primary: "#4a5d23",
            primary_foreground: "#f8f7f0",
            primary_hover: "#3d4d1c",
            secondary: "#dfd9c8",
            hover: "#e6e1d3",
            active_bg: "#4a5d2322",
            active_border: "#5d742d",
            switch_bg: "#c2bba6",
            scrollbar_thumb: "#8f947fcc",
        }),
        dark: Some(ThemePalette {
            background: "#1a2017",
            surface: "#22291e",
            chrome: "#141912",
            muted: "#2b3326",
            border: "#394433",
            foreground: "#e5e8dc",
            muted_foreground: "#99a38c",
            primary: "#95b359",
            primary_foreground: "#161c13",
            primary_hover: "#a7c46c",
            secondary: "#2c3627",
            hover: "#293224",
            active_bg: "#95b35926",
            active_border: "#95b359",
            switch_bg: "#44523c",
            scrollbar_thumb: "#6d7a60cc",
        }),
    },
    ThemePreset {
        id: "flexoki",
        name: "Flexoki",
        light_swatch: 0xbc5215,
        dark_swatch: 0xda702c,
        light: Some(ThemePalette {
            background: "#fffcf0",
            surface: "#f2f0e5",
            chrome: "#f4f2e8",
            muted: "#eae7da",
            border: "#dad6c7",
            foreground: "#100f0f",
            muted_foreground: "#6f6e69",
            primary: "#bc5215",
            primary_foreground: "#fffcf0",
            primary_hover: "#a24510",
            secondary: "#e6e4d9",
            hover: "#eceae0",
            active_bg: "#bc521520",
            active_border: "#bc5215",
            switch_bg: "#cecdc3",
            scrollbar_thumb: "#9f9d94cc",
        }),
        dark: Some(ThemePalette {
            background: "#100f0f",
            surface: "#1c1b1a",
            chrome: "#151413",
            muted: "#282726",
            border: "#343331",
            foreground: "#cecdc3",
            muted_foreground: "#878580",
            primary: "#da702c",
            primary_foreground: "#100f0f",
            primary_hover: "#e48344",
            secondary: "#282726",
            hover: "#242321",
            active_bg: "#da702c26",
            active_border: "#da702c",
            switch_bg: "#403e3c",
            scrollbar_thumb: "#6f6e69cc",
        }),
    },
    ThemePreset {
        id: "github",
        name: "GitHub",
        light_swatch: 0x0969da,
        dark_swatch: 0x58a6ff,
        light: Some(ThemePalette {
            background: "#ffffff",
            surface: "#f6f8fa",
            chrome: "#f6f8fa",
            muted: "#eff2f5",
            border: "#d0d7de",
            foreground: "#1f2328",
            muted_foreground: "#656d76",
            primary: "#0969da",
            primary_foreground: "#ffffff",
            primary_hover: "#0550ae",
            secondary: "#eaeef2",
            hover: "#f3f4f6",
            active_bg: "#0969da1c",
            active_border: "#0969da",
            switch_bg: "#afb8c1",
            scrollbar_thumb: "#8c959fcc",
        }),
        dark: Some(ThemePalette {
            background: "#0d1117",
            surface: "#161b22",
            chrome: "#010409",
            muted: "#21262d",
            border: "#30363d",
            foreground: "#e6edf3",
            muted_foreground: "#8b949e",
            primary: "#58a6ff",
            primary_foreground: "#0d1117",
            primary_hover: "#79b8ff",
            secondary: "#21262d",
            hover: "#1f242c",
            active_bg: "#58a6ff24",
            active_border: "#58a6ff",
            switch_bg: "#3d444d",
            scrollbar_thumb: "#6e7681cc",
        }),
    },
    ThemePreset {
        id: "gruvbox",
        name: "Gruvbox",
        light_swatch: 0x427b58,
        dark_swatch: 0x8ec07c,
        light: Some(ThemePalette {
            background: "#fbf1c7",
            surface: "#f2e5bc",
            chrome: "#ebdbb2",
            muted: "#e5d5ad",
            border: "#d5c4a1",
            foreground: "#3c3836",
            muted_foreground: "#7c6f64",
            primary: "#427b58",
            primary_foreground: "#fbf1c7",
            primary_hover: "#356548",
            secondary: "#e2d2a8",
            hover: "#ebdbb2",
            active_bg: "#427b5822",
            active_border: "#427b58",
            switch_bg: "#bdae93",
            scrollbar_thumb: "#928374cc",
        }),
        dark: Some(ThemePalette {
            background: "#282828",
            surface: "#32302f",
            chrome: "#1d2021",
            muted: "#3c3836",
            border: "#504945",
            foreground: "#ebdbb2",
            muted_foreground: "#a89984",
            primary: "#8ec07c",
            primary_foreground: "#1d2021",
            primary_hover: "#a2ce92",
            secondary: "#3c3836",
            hover: "#383432",
            active_bg: "#8ec07c26",
            active_border: "#8ec07c",
            switch_bg: "#665c54",
            scrollbar_thumb: "#7c6f64cc",
        }),
    },
    ThemePreset {
        id: "jetbrains",
        name: "JetBrains",
        light_swatch: 0x3574f0,
        dark_swatch: 0x548af7,
        light: Some(ThemePalette {
            background: "#f7f8fa",
            surface: "#ffffff",
            chrome: "#ebecf0",
            muted: "#e6e8ee",
            border: "#d3d5db",
            foreground: "#000000",
            muted_foreground: "#6c707e",
            primary: "#3574f0",
            primary_foreground: "#ffffff",
            primary_hover: "#2964d8",
            secondary: "#dfe1e5",
            hover: "#e8ebf2",
            active_bg: "#3574f020",
            active_border: "#3574f0",
            switch_bg: "#c9ccd6",
            scrollbar_thumb: "#8c909ecc",
        }),
        dark: Some(ThemePalette {
            background: "#1e1f22",
            surface: "#2b2d30",
            chrome: "#18191c",
            muted: "#323438",
            border: "#393b40",
            foreground: "#bcbec4",
            muted_foreground: "#868a91",
            primary: "#548af7",
            primary_foreground: "#121316",
            primary_hover: "#6b9bf9",
            secondary: "#35373b",
            hover: "#2e3136",
            active_bg: "#548af726",
            active_border: "#548af7",
            switch_bg: "#4e5157",
            scrollbar_thumb: "#6f737acc",
        }),
    },
    ThemePreset {
        id: "kanagawa",
        name: "Kanagawa",
        light_swatch: 0x4d699b,
        dark_swatch: 0x7e9cd8,
        light: Some(ThemePalette {
            background: "#f2ecbc",
            surface: "#e7dba0",
            chrome: "#e5ddb0",
            muted: "#dcd5ac",
            border: "#c8bfa0",
            foreground: "#545464",
            muted_foreground: "#716e61",
            primary: "#4d699b",
            primary_foreground: "#f2ecbc",
            primary_hover: "#3e5784",
            secondary: "#dad2a6",
            hover: "#e2dab0",
            active_bg: "#4d699b24",
            active_border: "#4d699b",
            switch_bg: "#bfb695",
            scrollbar_thumb: "#8a8980cc",
        }),
        dark: Some(ThemePalette {
            background: "#1f1f28",
            surface: "#2a2a37",
            chrome: "#16161d",
            muted: "#363646",
            border: "#434357",
            foreground: "#dcd7ba",
            muted_foreground: "#9a9586",
            primary: "#7e9cd8",
            primary_foreground: "#16161d",
            primary_hover: "#94afe3",
            secondary: "#363646",
            hover: "#30303f",
            active_bg: "#7e9cd826",
            active_border: "#7e9cd8",
            switch_bg: "#54546d",
            scrollbar_thumb: "#727169cc",
        }),
    },
    ThemePreset {
        id: "material",
        name: "Material",
        light_swatch: 0x00897b,
        dark_swatch: 0x80cbc4,
        light: Some(ThemePalette {
            background: "#fafafa",
            surface: "#ffffff",
            chrome: "#f0f2f2",
            muted: "#e7ecec",
            border: "#d7dfdf",
            foreground: "#263238",
            muted_foreground: "#607d8b",
            primary: "#00897b",
            primary_foreground: "#ffffff",
            primary_hover: "#007367",
            secondary: "#e0e7e7",
            hover: "#e9efef",
            active_bg: "#00897b20",
            active_border: "#00897b",
            switch_bg: "#b0bec5",
            scrollbar_thumb: "#90a4aecc",
        }),
        dark: Some(ThemePalette {
            background: "#212121",
            surface: "#292929",
            chrome: "#1a1a1a",
            muted: "#323232",
            border: "#3e3e3e",
            foreground: "#eeffff",
            muted_foreground: "#9aa5ab",
            primary: "#80cbc4",
            primary_foreground: "#1a1a1a",
            primary_hover: "#99d6d0",
            secondary: "#333333",
            hover: "#2f2f2f",
            active_bg: "#80cbc426",
            active_border: "#80cbc4",
            switch_bg: "#4a4a4a",
            scrollbar_thumb: "#757575cc",
        }),
    },
    ThemePreset {
        id: "mono",
        name: "Mono",
        light_swatch: 0x111111,
        dark_swatch: 0xf5f5f5,
        light: Some(ThemePalette {
            background: "#ffffff",
            surface: "#f6f6f6",
            chrome: "#f3f3f3",
            muted: "#ededed",
            border: "#dcdcdc",
            foreground: "#111111",
            muted_foreground: "#666666",
            primary: "#111111",
            primary_foreground: "#ffffff",
            primary_hover: "#2b2b2b",
            secondary: "#e6e6e6",
            hover: "#efefef",
            active_bg: "#11111114",
            active_border: "#525252",
            switch_bg: "#c7c7c7",
            scrollbar_thumb: "#8f8f8fcc",
        }),
        dark: Some(ThemePalette {
            background: "#111111",
            surface: "#1a1a1a",
            chrome: "#0b0b0b",
            muted: "#242424",
            border: "#333333",
            foreground: "#f5f5f5",
            muted_foreground: "#999999",
            primary: "#f5f5f5",
            primary_foreground: "#111111",
            primary_hover: "#dedede",
            secondary: "#262626",
            hover: "#222222",
            active_bg: "#ffffff1c",
            active_border: "#a3a3a3",
            switch_bg: "#454545",
            scrollbar_thumb: "#707070cc",
        }),
    },
    ThemePreset {
        id: "mono-plus",
        name: "Mono Plus",
        light_swatch: 0x4f6d9a,
        dark_swatch: 0x89a8d8,
        light: Some(ThemePalette {
            background: "#f8f9fb",
            surface: "#f0f2f6",
            chrome: "#eef1f5",
            muted: "#e6eaf0",
            border: "#d6dce6",
            foreground: "#1a1f29",
            muted_foreground: "#626d7f",
            primary: "#4f6d9a",
            primary_foreground: "#ffffff",
            primary_hover: "#415b82",
            secondary: "#e2e6ee",
            hover: "#e9edf4",
            active_bg: "#4f6d9a20",
            active_border: "#4f6d9a",
            switch_bg: "#c5cdd9",
            scrollbar_thumb: "#919badcc",
        }),
        dark: Some(ThemePalette {
            background: "#14161a",
            surface: "#1c1f26",
            chrome: "#101216",
            muted: "#242832",
            border: "#323846",
            foreground: "#e4e8f0",
            muted_foreground: "#8f98a8",
            primary: "#89a8d8",
            primary_foreground: "#14161a",
            primary_hover: "#9db8e2",
            secondary: "#262b36",
            hover: "#222630",
            active_bg: "#89a8d826",
            active_border: "#89a8d8",
            switch_bg: "#3f4656",
            scrollbar_thumb: "#697285cc",
        }),
    },
    ThemePreset {
        id: "monokai",
        name: "Monokai",
        light_swatch: 0x8959a8,
        dark_swatch: 0xae81ff,
        light: Some(ThemePalette {
            background: "#fafaf8",
            surface: "#f2f1ec",
            chrome: "#efeee8",
            muted: "#e8e6de",
            border: "#dad7cc",
            foreground: "#272822",
            muted_foreground: "#75715e",
            primary: "#8959a8",
            primary_foreground: "#ffffff",
            primary_hover: "#744791",
            secondary: "#e4e2d8",
            hover: "#ebe9e0",
            active_bg: "#8959a820",
            active_border: "#8959a8",
            switch_bg: "#c8c5b8",
            scrollbar_thumb: "#9a9685cc",
        }),
        dark: Some(ThemePalette {
            background: "#272822",
            surface: "#2f3029",
            chrome: "#1e1f1c",
            muted: "#3a3b32",
            border: "#49483e",
            foreground: "#f8f8f2",
            muted_foreground: "#a6a28c",
            primary: "#ae81ff",
            primary_foreground: "#1e1f1c",
            primary_hover: "#be98ff",
            secondary: "#3b3c33",
            hover: "#35362e",
            active_bg: "#ae81ff26",
            active_border: "#ae81ff",
            switch_bg: "#57564a",
            scrollbar_thumb: "#75715ecc",
        }),
    },
    ThemePreset {
        id: "night-owl",
        name: "Night Owl",
        light_swatch: 0x4876d6,
        dark_swatch: 0x82aaff,
        light: Some(ThemePalette {
            background: "#fbfbfb",
            surface: "#f0f3f7",
            chrome: "#eef2f6",
            muted: "#e5ebf2",
            border: "#d4dde8",
            foreground: "#403f53",
            muted_foreground: "#6f778c",
            primary: "#4876d6",
            primary_foreground: "#ffffff",
            primary_hover: "#3764c2",
            secondary: "#e2e8f0",
            hover: "#e9eff6",
            active_bg: "#4876d620",
            active_border: "#4876d6",
            switch_bg: "#c4cfde",
            scrollbar_thumb: "#8f9bb0cc",
        }),
        dark: Some(ThemePalette {
            background: "#011627",
            surface: "#0b253a",
            chrome: "#01111d",
            muted: "#122d42",
            border: "#1d3b53",
            foreground: "#d6deeb",
            muted_foreground: "#7e97ac",
            primary: "#82aaff",
            primary_foreground: "#011627",
            primary_hover: "#9bbbff",
            secondary: "#122d42",
            hover: "#0f2a40",
            active_bg: "#82aaff26",
            active_border: "#82aaff",
            switch_bg: "#264966",
            scrollbar_thumb: "#5f7e97cc",
        }),
    },
    ThemePreset {
        id: "nord",
        name: "Nord",
        light_swatch: 0x5e81ac,
        dark_swatch: 0x88c0d0,
        light: Some(ThemePalette {
            background: "#eceff4",
            surface: "#e5e9f0",
            chrome: "#dfe4ed",
            muted: "#d8dee9",
            border: "#c8d0de",
            foreground: "#2e3440",
            muted_foreground: "#5c667a",
            primary: "#5e81ac",
            primary_foreground: "#eceff4",
            primary_hover: "#4c6f9a",
            secondary: "#d8dee9",
            hover: "#dfe5ef",
            active_bg: "#5e81ac22",
            active_border: "#5e81ac",
            switch_bg: "#bfc8d9",
            scrollbar_thumb: "#8b96abcc",
        }),
        dark: Some(ThemePalette {
            background: "#2e3440",
            surface: "#3b4252",
            chrome: "#272c36",
            muted: "#434c5e",
            border: "#4c566a",
            foreground: "#eceff4",
            muted_foreground: "#a5b1c5",
            primary: "#88c0d0",
            primary_foreground: "#2e3440",
            primary_hover: "#9bcddc",
            secondary: "#434c5e",
            hover: "#3f4758",
            active_bg: "#88c0d026",
            active_border: "#88c0d0",
            switch_bg: "#5a667d",
            scrollbar_thumb: "#7b88a1cc",
        }),
    },
];

/// 返回全部内置主题列表。
pub fn all_themes() -> &'static [ThemePreset] {
    THEME_PRESETS
}

/// 根据主题标识查找预设，未知标识回退到默认主题。
pub fn find_theme(id: &str) -> &'static ThemePreset {
    THEME_PRESETS
        .iter()
        .find(|preset| preset.id.eq_ignore_ascii_case(id))
        .unwrap_or(&THEME_PRESETS[0])
}

/// 主题卡片缩略预览所需的核心配色。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemePreviewColors {
    pub background: Hsla,
    pub surface: Hsla,
    pub border: Hsla,
    pub foreground: Hsla,
    pub primary: Hsla,
}

fn parse_hex_rgb(hex: &str) -> Option<Hsla> {
    let raw = hex.strip_prefix('#')?;
    if raw.len() != 6 {
        return None;
    }
    let value = u32::from_str_radix(raw, 16).ok()?;
    Some(rgb(value).into())
}

/// 返回主题预设在指定明暗模式下的缩略预览配色。
pub fn preview_colors(preset: &ThemePreset, is_dark: bool) -> ThemePreviewColors {
    let fallback_primary: Hsla = rgb(if is_dark {
        preset.dark_swatch
    } else {
        preset.light_swatch
    })
    .into();
    let palette = if is_dark { preset.dark } else { preset.light };
    if let Some(palette) = palette {
        ThemePreviewColors {
            background: parse_hex_rgb(palette.background).unwrap_or(fallback_primary),
            surface: parse_hex_rgb(palette.surface).unwrap_or(fallback_primary),
            border: parse_hex_rgb(palette.border).unwrap_or(fallback_primary),
            foreground: parse_hex_rgb(palette.foreground).unwrap_or(fallback_primary),
            primary: parse_hex_rgb(palette.primary).unwrap_or(fallback_primary),
        }
    } else if is_dark {
        ThemePreviewColors {
            background: rgb(0x18181b).into(),
            surface: rgb(0x27272a).into(),
            border: rgb(0x3f3f46).into(),
            foreground: rgb(0xf4f4f5).into(),
            primary: fallback_primary,
        }
    } else {
        ThemePreviewColors {
            background: rgb(0xffffff).into(),
            surface: rgb(0xf4f4f5).into(),
            border: rgb(0xe4e4e7).into(),
            foreground: rgb(0x18181b).into(),
            primary: fallback_primary,
        }
    }
}

/// 将调色板转换为 GPUI Kit 的 [`ThemeConfig`]。
fn build_theme_config(name: String, mode: ThemeMode, palette: ThemePalette) -> ThemeConfig {
    let s = |v: &'static str| Some(SharedString::from(v));

    let mut colors = ThemeConfigColors::default();
    colors.background = s(palette.background);
    colors.foreground = s(palette.foreground);
    colors.muted = s(palette.muted);
    colors.muted_foreground = s(palette.muted_foreground);
    colors.border = s(palette.border);
    colors.window_border = s(palette.border);
    colors.input = s(palette.border);
    colors.ring = s(palette.active_border);

    colors.accent = s(palette.hover);
    colors.accent_foreground = s(palette.foreground);
    colors.accordion = s(palette.background);
    colors.group_box = s(palette.surface);
    colors.group_box_foreground = s(palette.foreground);
    colors.group_box_title_foreground = s(palette.foreground);
    colors.description_list_label = s(palette.surface);
    colors.description_list_label_foreground = s(palette.foreground);

    colors.popover = s(palette.surface);
    colors.popover_foreground = s(palette.foreground);
    colors.sidebar = s(palette.chrome);
    colors.sidebar_foreground = s(palette.foreground);
    colors.sidebar_border = s(palette.border);
    colors.sidebar_accent = s(palette.active_bg);
    colors.sidebar_accent_foreground = s(palette.primary);
    colors.sidebar_primary = s(palette.primary);
    colors.sidebar_primary_foreground = s(palette.primary_foreground);

    colors.title_bar = s(palette.chrome);
    colors.title_bar_border = s(palette.border);
    colors.status_bar = s(palette.chrome);
    colors.status_bar_border = s(palette.border);

    colors.list = s(palette.background);
    colors.list_even = s(palette.surface);
    colors.list_head = s(palette.surface);
    colors.list_hover = s(palette.hover);
    colors.list_active = s(palette.active_bg);
    colors.list_active_border = s(palette.active_border);
    colors.list_highlight_foreground = s(palette.primary);

    colors.table = s(palette.background);
    colors.table_even = s(palette.surface);
    colors.table_head = s(palette.surface);
    colors.table_head_foreground = s(palette.muted_foreground);
    colors.table_hover = s(palette.hover);
    colors.table_active = s(palette.active_bg);
    colors.table_active_border = s(palette.active_border);
    colors.table_row_border = s(palette.border);

    colors.primary = s(palette.primary);
    colors.primary_foreground = s(palette.primary_foreground);
    colors.primary_hover = s(palette.primary_hover);
    colors.primary_active = s(palette.primary_hover);

    colors.secondary = s(palette.secondary);
    colors.secondary_foreground = s(palette.foreground);
    colors.secondary_hover = s(palette.hover);
    colors.secondary_active = s(palette.muted);

    colors.tab = s("#00000000");
    colors.tab_foreground = s(palette.muted_foreground);
    colors.tab_active = s(palette.background);
    colors.tab_active_foreground = s(palette.foreground);
    colors.tab_bar = s(palette.surface);
    colors.tab_bar_segmented = s(palette.surface);

    colors.switch = s(palette.switch_bg);
    colors.switch_thumb = s(palette.background);
    colors.caret = s(palette.foreground);
    colors.selection = s(palette.active_bg);
    colors.drag_border = s(palette.active_border);
    colors.drop_target = s(palette.active_bg);
    colors.link = s(palette.primary);
    colors.link_hover = s(palette.primary_hover);
    colors.link_active = s(palette.primary_hover);
    colors.progress_bar = s(palette.primary);
    colors.slider_bar = s(palette.primary);
    colors.slider_thumb = s(palette.background);
    colors.skeleton = s(palette.muted);
    colors.scrollbar = s("#00000000");
    colors.scrollbar_thumb = s(palette.scrollbar_thumb);
    colors.scrollbar_thumb_hover = s(palette.muted_foreground);

    let mut config = ThemeConfig::default();
    config.name = SharedString::from(name);
    config.mode = mode;
    config.colors = colors;
    config
}

fn resolve_font_settings(config: &AppConfig, cx: &App) -> (f32, SharedString) {
    let size = f32::from(config.effective_ui_font_size());
    let family = config
        .ui_font_family
        .as_ref()
        .filter(|family| cx.text_system().all_font_names().contains(family))
        .map(|family| SharedString::from(family.clone()))
        .unwrap_or_else(|| ".SystemUIFont".into());
    (size, family)
}

fn resolve_target_mode(
    appearance: ThemeAppearance,
    window: Option<&Window>,
    cx: &App,
) -> ThemeMode {
    match appearance {
        ThemeAppearance::System => {
            let sys = window
                .map(Window::appearance)
                .unwrap_or_else(|| cx.window_appearance());
            ThemeMode::from(sys)
        }
        ThemeAppearance::Light => ThemeMode::Light,
        ThemeAppearance::Dark => ThemeMode::Dark,
    }
}

/// 根据配置应用完整主题（浅色与深色变体、外观模式、字号字体）并同步 Dock 图标。
pub fn apply_theme_from_config(config: &AppConfig, window: Option<&mut Window>, cx: &mut App) {
    let preset = find_theme(config.effective_theme_id());
    let (size, family) = resolve_font_settings(config, cx);

    let mut light_cfg = match preset.light {
        Some(palette) => build_theme_config(
            format!("{} Light", preset.name),
            ThemeMode::Light,
            palette,
        ),
        None => {
            let mut cfg = (**ThemeRegistry::global(cx).default_light_theme()).clone();
            cfg.colors.sidebar_accent = Some(SharedString::from("#3b82f61f"));
            cfg.colors.sidebar_accent_foreground = Some(SharedString::from("#2563eb"));
            cfg
        }
    };
    light_cfg.font_size = Some(size);
    light_cfg.font_family = Some(family.clone());

    let mut dark_cfg = match preset.dark {
        Some(palette) => build_theme_config(
            format!("{} Dark", preset.name),
            ThemeMode::Dark,
            palette,
        ),
        None => {
            let mut cfg = (**ThemeRegistry::global(cx).default_dark_theme()).clone();
            cfg.colors.sidebar_accent = Some(SharedString::from("#60a5fa29"));
            cfg.colors.sidebar_accent_foreground = Some(SharedString::from("#60a5fa"));
            cfg
        }
    };
    dark_cfg.font_size = Some(size);
    dark_cfg.font_family = Some(family.clone());

    let target_mode = resolve_target_mode(config.theme_appearance, window.as_deref(), cx);
    cx.set_global(ActiveAppearancePolicy(config.theme_appearance));

    Theme::update(cx, |theme| {
        theme.light_theme = Rc::new(light_cfg);
        theme.dark_theme = Rc::new(dark_cfg);
        theme.font_size = px(size);
        theme.font_family = family;
    });
    Theme::change(target_mode, window, cx);
    apply_dock_icon(cx.theme().is_dark());
}

/// 仅在当前外观策略为跟随系统时同步系统浅色/深色外观。
pub fn sync_system_appearance_if_following(window: Option<&mut Window>, cx: &mut App) {
    let following = cx
        .try_global::<ActiveAppearancePolicy>()
        .map(|policy| policy.0 == ThemeAppearance::System)
        .unwrap_or(true);
    if !following {
        return;
    }
    Theme::sync_system_appearance(window, cx);
    apply_dock_icon(cx.theme().is_dark());
}

/// 应用界面字号和字体，并在切换浅色或深色主题时保留它们。
pub fn apply_ui_typography(config: &AppConfig, cx: &mut App) {
    let (size, family) = resolve_font_settings(config, cx);

    Theme::update(cx, |theme| {
        for appearance in [&mut theme.light_theme, &mut theme.dark_theme] {
            let appearance = Rc::make_mut(appearance);
            appearance.font_size = Some(size);
            appearance.font_family = Some(family.clone());
        }
        theme.font_size = px(size);
        theme.font_family = family;
    });
}

/// Maps each supported AI agent to a semantic GPUI Kit color scale.
pub fn agent_color_name(agent: AgentKind) -> ColorName {
    match agent {
        AgentKind::ClaudeCode => ColorName::Orange,
        AgentKind::Codex => ColorName::Emerald,
        AgentKind::GeminiCli => ColorName::Blue,
        AgentKind::OpenCode => ColorName::Violet,
        AgentKind::OpenChamber => ColorName::Fuchsia,
        AgentKind::T3Code => ColorName::Purple,
        AgentKind::Herdr => ColorName::Sky,
        AgentKind::Macterm => ColorName::Blue,
        AgentKind::WorkBuddy | AgentKind::WorkBuddyAi => ColorName::Teal,
        AgentKind::Zed => ColorName::Sky,
        AgentKind::OpenIdea => ColorName::Blue,
        AgentKind::Cursor => ColorName::Cyan,
        AgentKind::Windsurf => ColorName::Teal,
        AgentKind::VsCode => ColorName::Indigo,
        AgentKind::Trae => ColorName::Pink,
        AgentKind::Kiro => ColorName::Amber,
        AgentKind::Antigravity | AgentKind::AntigravityIde => ColorName::Purple,
        AgentKind::Cline => ColorName::Yellow,
        AgentKind::RooCode => ColorName::Rose,
        AgentKind::IntelliJIdea => ColorName::Rose,
        AgentKind::PyCharm => ColorName::Emerald,
        AgentKind::WebStorm => ColorName::Cyan,
        AgentKind::GoLand => ColorName::Purple,
        AgentKind::CLion => ColorName::Teal,
        AgentKind::PhpStorm => ColorName::Violet,
        AgentKind::Rider => ColorName::Fuchsia,
        AgentKind::RustRover => ColorName::Orange,
        AgentKind::RubyMine => ColorName::Pink,
    }
}

/// Returns a theme-aware accent color for an AI agent.
pub fn agent_accent(agent: AgentKind, cx: &App) -> Hsla {
    let color = agent_color_name(agent);
    if cx.theme().is_dark() {
        color.scale(400)
    } else {
        color.scale(600)
    }
}

/// Returns a theme-aware heatmap cell color for intensity levels 0..=4.
pub fn heat_level_color(level: u8, cx: &App) -> Hsla {
    let primary = cx.theme().primary;
    match level {
        0 => cx.theme().muted,
        1 => primary.opacity(0.24),
        2 => primary.opacity(0.48),
        3 => primary.opacity(0.74),
        _ => primary,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contains_default_and_all_twenty_presets_with_light_and_dark() {
        assert_eq!(THEME_PRESETS.len(), 21);

        let expected_names = [
            "Default",
            "Aura",
            "Aurora",
            "Ayu",
            "Carbonfox",
            "Catppuccin",
            "Cursor",
            "Dracula",
            "Everforest",
            "Fields of the Shire",
            "Flexoki",
            "GitHub",
            "Gruvbox",
            "JetBrains",
            "Kanagawa",
            "Material",
            "Mono",
            "Mono Plus",
            "Monokai",
            "Night Owl",
            "Nord",
        ];

        let actual_names: Vec<&str> = THEME_PRESETS.iter().map(|t| t.name).collect();
        assert_eq!(actual_names, expected_names);

        for preset in &THEME_PRESETS[1..] {
            assert!(
                preset.light.is_some() && preset.dark.is_some(),
                "preset {} must define both light and dark palettes",
                preset.name
            );
            let light_cfg = build_theme_config(
                format!("{} Light", preset.name),
                ThemeMode::Light,
                preset.light.unwrap(),
            );
            let dark_cfg = build_theme_config(
                format!("{} Dark", preset.name),
                ThemeMode::Dark,
                preset.dark.unwrap(),
            );
            assert_eq!(light_cfg.mode, ThemeMode::Light);
            assert_eq!(dark_cfg.mode, ThemeMode::Dark);
            let mut light_theme = Theme::default();
            light_theme.apply_config(&Rc::new(light_cfg));
            let mut dark_theme = Theme::default();
            dark_theme.apply_config(&Rc::new(dark_cfg));
            assert_ne!(
                light_theme.background, dark_theme.background,
                "preset {} light and dark backgrounds must differ",
                preset.name
            );
            assert_eq!(
                light_theme.sidebar_accent_foreground, light_theme.primary,
                "preset {} light sidebar active foreground must match theme primary",
                preset.name
            );
            assert_eq!(
                dark_theme.sidebar_accent_foreground, dark_theme.primary,
                "preset {} dark sidebar active foreground must match theme primary",
                preset.name
            );
            assert_eq!(
                light_theme.sidebar_accent, light_theme.list_active,
                "preset {} light sidebar active background must match theme active tint",
                preset.name
            );
            assert_eq!(
                dark_theme.sidebar_accent, dark_theme.list_active,
                "preset {} dark sidebar active background must match theme active tint",
                preset.name
            );
        }
    }

    #[test]
    fn find_theme_matches_case_insensitively_and_falls_back_to_default() {
        assert_eq!(find_theme("ayu").name, "Ayu");
        assert_eq!(find_theme("FIELDS-OF-THE-SHIRE").name, "Fields of the Shire");
        assert_eq!(find_theme("non-existent").id, DEFAULT_THEME_ID);
    }

    #[test]
    fn resolves_distinct_light_and_dark_preview_colors_for_all_presets() {
        for preset in all_themes() {
            let light = preview_colors(preset, false);
            let dark = preview_colors(preset, true);
            assert_ne!(
                light.background, dark.background,
                "preset {} preview backgrounds must differ between light and dark",
                preset.name
            );
            assert_ne!(
                light.background, light.foreground,
                "preset {} light background and foreground must differ",
                preset.name
            );
            assert_ne!(
                dark.background, dark.foreground,
                "preset {} dark background and foreground must differ",
                preset.name
            );
        }
    }
}
