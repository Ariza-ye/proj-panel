use std::cmp::Ordering;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use chrono::Utc;
use serde::Deserialize;

/// 与 Git tag 格式一致的应用版本号（如 `v0.5.0`）。
pub const APP_VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));

/// GitHub 仓库 Release 列表页面地址。
pub const GITHUB_RELEASES_URL: &str = "https://github.com/Ariza-ye/proj-panel/releases";

/// GitHub 最新 Release API 地址。
const GITHUB_LATEST_RELEASE_API_URL: &str =
    "https://api.github.com/repos/Ariza-ye/proj-panel/releases/latest";

/// 更新检测 HTTP 请求超时时间。
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// GitHub Release 的关键信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub html_url: String,
    pub name: Option<String>,
    pub published_at: Option<String>,
}

/// 单次更新检测结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheckOutcome {
    UpToDate {
        latest_tag: String,
        checked_at: i64,
    },
    UpdateAvailable {
        release: ReleaseInfo,
        checked_at: i64,
    },
}

/// 界面展示使用的更新检测状态。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum UpdateCheckState {
    #[default]
    Idle,
    Checking,
    UpToDate {
        checked_at: i64,
    },
    Available(ReleaseInfo),
    Failed(String),
}

#[derive(Debug, Deserialize)]
struct GithubReleaseResponse {
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
}

/// 将版本号或 tag 规范化为带 `v` 前缀的格式（如 `v0.5.0`）。
pub fn normalize_version_tag(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('V') {
        format!("v{rest}")
    } else if trimmed.starts_with('v') {
        trimmed.to_string()
    } else {
        format!("v{trimmed}")
    }
}

/// 语义化版本号解析结果，用于比较当前版本与最新 Release。
#[derive(Debug, Clone, PartialEq, Eq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Vec<PreIdent>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PreIdent {
    Numeric(u64),
    AlphaNumeric(String),
}

impl Ord for PreIdent {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            (Self::Numeric(_), Self::AlphaNumeric(_)) => Ordering::Less,
            (Self::AlphaNumeric(_), Self::Numeric(_)) => Ordering::Greater,
            (Self::AlphaNumeric(a), Self::AlphaNumeric(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreIdent {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        self.major
            .cmp(&other.major)
            .then_with(|| self.minor.cmp(&other.minor))
            .then_with(|| self.patch.cmp(&other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl SemVer {
    fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim().trim_start_matches(['v', 'V']);
        let without_build = trimmed.split('+').next()?;
        let (core, pre_part) = match without_build.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (without_build, None),
        };

        let mut nums = core.split('.');
        let major = nums.next()?.parse::<u64>().ok()?;
        let minor = nums.next().unwrap_or("0").parse::<u64>().ok()?;
        let patch = nums.next().unwrap_or("0").parse::<u64>().ok()?;
        if nums.next().is_some() {
            return None;
        }

        let pre = match pre_part {
            Some(pre_str) if !pre_str.is_empty() => pre_str
                .split('.')
                .map(|part| match part.parse::<u64>() {
                    Ok(num) => PreIdent::Numeric(num),
                    Err(_) => PreIdent::AlphaNumeric(part.to_string()),
                })
                .collect(),
            _ => Vec::new(),
        };

        Some(Self {
            major,
            minor,
            patch,
            pre,
        })
    }
}

/// 判断 `latest` 是否比 `current` 更新。
pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (SemVer::parse(current), SemVer::parse(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => normalize_version_tag(current) != normalize_version_tag(latest),
    }
}

/// 解析 GitHub Release API 响应并与当前版本对比。
fn parse_release_outcome(
    body: &str,
    current_version: &str,
    checked_at: i64,
) -> Result<UpdateCheckOutcome> {
    let payload: GithubReleaseResponse =
        serde_json::from_str(body).context("failed to parse GitHub release JSON")?;
    let tag_name = normalize_version_tag(&payload.tag_name);
    let html_url = if payload.html_url.trim().is_empty() {
        GITHUB_RELEASES_URL.to_string()
    } else {
        payload.html_url.trim().to_string()
    };

    if is_newer_version(current_version, &tag_name) {
        Ok(UpdateCheckOutcome::UpdateAvailable {
            release: ReleaseInfo {
                tag_name,
                html_url,
                name: payload.name.filter(|s| !s.trim().is_empty()),
                published_at: payload.published_at.filter(|s| !s.trim().is_empty()),
            },
            checked_at,
        })
    } else {
        Ok(UpdateCheckOutcome::UpToDate {
            latest_tag: tag_name,
            checked_at,
        })
    }
}

/// 请求 GitHub Releases API 检测是否存在新版本。
pub fn check_github_latest_release() -> Result<UpdateCheckOutcome> {
    let client = reqwest::blocking::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .build()
        .context("failed to initialize HTTP client")?;

    let response = client
        .get(GITHUB_LATEST_RELEASE_API_URL)
        .header(reqwest::header::USER_AGENT, format!("ProjPanel/{APP_VERSION}"))
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .context("failed to connect to GitHub Releases API")?;

    let status = response.status();
    if !status.is_success() {
        bail!("GitHub API returned HTTP {}", status.as_u16());
    }

    let body = response
        .text()
        .context("failed to read GitHub Releases response body")?;
    let checked_at = Utc::now().timestamp();
    parse_release_outcome(&body, APP_VERSION, checked_at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_app_version_with_v_prefix() {
        assert!(APP_VERSION.starts_with('v'));
        assert_eq!(APP_VERSION, format!("v{}", env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn normalizes_version_tags() {
        assert_eq!(normalize_version_tag("0.5.0"), "v0.5.0");
        assert_eq!(normalize_version_tag("v0.5.0"), "v0.5.0");
        assert_eq!(normalize_version_tag("V0.6.0"), "v0.6.0");
        assert_eq!(normalize_version_tag("  0.7.1  "), "v0.7.1");
    }

    #[test]
    fn compares_semver_versions_accurately() {
        assert!(is_newer_version("v0.5.0", "v0.6.0"));
        assert!(is_newer_version("0.5.0", "v0.5.1"));
        assert!(is_newer_version("v0.5.0", "v1.0.0"));
        assert!(is_newer_version("v0.6.0-beta.1", "v0.6.0"));
        assert!(is_newer_version("v0.6.0-beta.1", "v0.6.0-beta.2"));
        assert!(!is_newer_version("v0.6.0", "v0.6.0"));
        assert!(!is_newer_version("v0.6.0", "v0.5.9"));
        assert!(!is_newer_version("v0.6.0", "v0.6.0-rc.1"));
    }

    #[test]
    fn parses_github_release_response_for_newer_and_current() {
        let json = r#"{
            "tag_name": "v0.6.0",
            "html_url": "https://github.com/Ariza-ye/proj-panel/releases/tag/v0.6.0",
            "name": "ProjPanel v0.6.0",
            "published_at": "2026-12-01T10:00:00Z"
        }"#;

        let newer = parse_release_outcome(json, "v0.5.0", 1_700_000_000).unwrap();
        assert_eq!(
            newer,
            UpdateCheckOutcome::UpdateAvailable {
                release: ReleaseInfo {
                    tag_name: "v0.6.0".to_string(),
                    html_url: "https://github.com/Ariza-ye/proj-panel/releases/tag/v0.6.0"
                        .to_string(),
                    name: Some("ProjPanel v0.6.0".to_string()),
                    published_at: Some("2026-12-01T10:00:00Z".to_string()),
                },
                checked_at: 1_700_000_000,
            }
        );

        let up_to_date = parse_release_outcome(json, "v0.6.0", 1_700_000_000).unwrap();
        assert_eq!(
            up_to_date,
            UpdateCheckOutcome::UpToDate {
                latest_tag: "v0.6.0".to_string(),
                checked_at: 1_700_000_000,
            }
        );
    }
}
