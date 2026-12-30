//! Version check against the newest pi-rust release of the release channel, the source `pi update` installs
//! from (upstream `utils/version-check.ts` asks pi.dev, which reports the TypeScript releases).
//! `PI_OFFLINE` disables every request; `PI_SKIP_VERSION_CHECK` disables only the startup check.

use std::cmp::Ordering;
use std::time::Duration;

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::http::{FetchError, FetchRetryOptions, fetch_with_retry, pi_user_agent};
use crate::settings::schema::ReleaseChannel;
use crate::update::channel::{CHANNEL_FILE_ACCEPT, channel_url, parse_channel_file, version_of_tag};
use crate::update::{GITHUB_REPO, GitHubRelease, github_api_url};

const DEFAULT_TIMEOUT: Duration = Duration::from_millis(10_000);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LatestPiRelease {
    pub version: String,
    pub package_name: Option<String>,
    /// Markdown shown before updating.
    pub note: Option<String>,
}

fn parse_version(value: &str) -> Option<semver::Version> {
    let trimmed = value.trim();
    let bare = trimmed.strip_prefix('v').or_else(|| trimmed.strip_prefix('=')).unwrap_or(trimmed);
    semver::Version::parse(bare).ok()
}

/// `N` of a `+dev.N` build and 0 for a release without one. Semantic version order ignores it.
fn dev_build(version: &semver::Version) -> u64 {
    version.build.strip_prefix("dev.").and_then(|build| build.parse().ok()).unwrap_or(0)
}

/// Release order: semantic version order, then the dev build. `None` when either side is not a
/// valid version.
pub fn compare_package_versions(left: &str, right: &str) -> Option<Ordering> {
    let (left, right) = (parse_version(left)?, parse_version(right)?);
    Some(left.cmp_precedence(&right).then_with(|| dev_build(&left).cmp(&dev_build(&right))))
}

/// Newer by semantic version; any difference counts when a version does not parse.
pub fn is_newer_package_version(candidate: &str, current: &str) -> bool {
    match compare_package_versions(candidate, current) {
        Some(order) => order == Ordering::Greater,
        None => candidate.trim() != current.trim(),
    }
}

#[derive(Clone, Debug)]
pub struct VersionCheckOptions {
    pub channel: ReleaseChannel,
    /// Names the newest release of `channel`; `PI_GITHUB_API_URL` replaces api.github.com.
    pub url: String,
    pub timeout: Duration,
    /// Retry transient failures twice, as `pi update` does.
    pub retry: bool,
    pub offline: bool,
    pub client: reqwest::Client,
    /// `GITHUB_TOKEN`, for higher API rate limits.
    pub token: Option<String>,
}

impl VersionCheckOptions {
    pub fn for_channel(channel: ReleaseChannel) -> Self {
        Self {
            channel,
            url: channel_url(&github_api_url(), GITHUB_REPO, channel),
            timeout: DEFAULT_TIMEOUT,
            retry: false,
            offline: crate::config::offline(),
            client: pi_ai::http::shared_client(),
            token: pi_ai::env::process_env_value("GITHUB_TOKEN").filter(|token| !token.is_empty()),
        }
    }
}

/// The newest release of the channel, or `None` offline, on an HTTP error, or without a tag.
pub async fn get_latest_pi_release(
    current_version: &str,
    options: &VersionCheckOptions,
) -> Result<Option<LatestPiRelease>, FetchError> {
    if options.offline {
        return Ok(None);
    }
    let retry = FetchRetryOptions {
        max_retries: if options.retry { 2 } else { 0 },
        timeout: Some(options.timeout),
        ..FetchRetryOptions::default()
    };
    let agent = pi_user_agent(current_version);
    let accept = match options.channel {
        ReleaseChannel::Stable => "application/vnd.github+json",
        ReleaseChannel::Nightly | ReleaseChannel::Dev => CHANNEL_FILE_ACCEPT,
    };
    let build = || {
        let request = options.client.get(&options.url).header("User-Agent", agent.as_str()).header("accept", accept);
        match &options.token {
            Some(token) => request.header("Authorization", format!("Bearer {token}")),
            None => request,
        }
    };
    let response = fetch_with_retry(build, &retry, &CancellationToken::new()).await?;
    if !response.status().is_success() {
        return Ok(None);
    }
    let version = match options.channel {
        ReleaseChannel::Stable => {
            let data: Value = within(options.timeout, response.json()).await?;
            GitHubRelease::from_json(&data).filter(|release| !release.prerelease).map(|release| release.version())
        }
        ReleaseChannel::Nightly | ReleaseChannel::Dev => {
            parse_channel_file(&within(options.timeout, response.text()).await?).map(version_of_tag)
        }
    };
    let version = version.filter(|version| !version.is_empty());
    Ok(version.map(|version| LatestPiRelease { version, package_name: None, note: None }))
}

async fn within<T>(timeout: Duration, body: impl Future<Output = reqwest::Result<T>>) -> Result<T, FetchError> {
    match tokio::time::timeout(timeout, body).await {
        Ok(body) => body.map_err(FetchError::Request),
        Err(_) => Err(FetchError::TimedOut),
    }
}

pub async fn get_latest_pi_version(
    current_version: &str,
    options: &VersionCheckOptions,
) -> Result<Option<String>, FetchError> {
    Ok(get_latest_pi_release(current_version, options).await?.map(|release| release.version))
}

/// Whether `PI_SKIP_VERSION_CHECK` is set.
pub fn version_check_skipped() -> bool {
    pi_ai::env::process_env_value("PI_SKIP_VERSION_CHECK").is_some_and(|value| !value.is_empty())
}

/// The automatic startup check: one request, errors ignored, only a newer release returned.
pub async fn check_for_new_pi_version(
    current_version: &str,
    options: &VersionCheckOptions,
    skip: bool,
) -> Option<LatestPiRelease> {
    if skip {
        return None;
    }
    let options = VersionCheckOptions { retry: false, ..options.clone() };
    let release = get_latest_pi_release(current_version, &options).await.ok()??;
    is_newer_package_version(&release.version, current_version).then_some(release)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

    use serde_json::json;

    use super::*;
    use crate::platform::test_http::{TestReply, TestServer, client};

    const PATH: &str = "/repos/yannelli/pi-rust/releases/latest";

    fn options(server: &TestServer) -> VersionCheckOptions {
        VersionCheckOptions {
            channel: ReleaseChannel::Stable,
            url: format!("{}{PATH}", server.url),
            timeout: Duration::from_secs(5),
            retry: false,
            offline: false,
            client: client(),
            token: None,
        }
    }

    fn release(tag: &str) -> serde_json::Value {
        json!({"tag_name": tag, "prerelease": false, "body": "## Changes", "assets": []})
    }

    #[test]
    fn compares_package_versions() {
        assert_eq!(compare_package_versions("0.70.6", "0.70.5"), Some(Ordering::Greater));
        assert_eq!(compare_package_versions("0.70.5", "0.70.5"), Some(Ordering::Equal));
        assert_eq!(compare_package_versions("0.70.4", "0.70.5"), Some(Ordering::Less));
        assert_eq!(compare_package_versions("5.0.0-beta.20", "5.0.0-beta.9"), Some(Ordering::Greater));
        assert_eq!(compare_package_versions("v1.0.0", "1.0.0"), Some(Ordering::Equal));
        assert_eq!(compare_package_versions("latest", "1.0.0"), None);
        assert!(!is_newer_package_version("0.70.5", "0.70.5"));
        assert!(is_newer_package_version("0.70.6", "0.70.5"));
        assert!(is_newer_package_version("nightly", "0.70.5"));
    }

    #[test]
    fn dev_builds_sort_between_stable_releases() {
        let order = ["1.4.2", "1.4.2+dev.1", "1.4.2+dev.9", "1.4.2+dev.10", "1.4.3", "1.4.3+dev.1", "1.5.0"];
        for pair in order.windows(2) {
            assert!(is_newer_package_version(pair[1], pair[0]), "{pair:?}");
            assert!(!is_newer_package_version(pair[0], pair[1]), "{pair:?}");
        }
        assert!(!is_newer_package_version("1.4.2+dev.9", "1.4.2+dev.9"));
        assert!(!is_newer_package_version("1.4.2+build", "1.4.2"));
    }

    #[tokio::test]
    async fn other_channels_read_the_channel_file() {
        let server = TestServer::start(|request| match request.path() {
            "/repos/yannelli/pi-rust/contents/dev" => {
                assert_eq!(request.query("ref").as_deref(), Some("release-channels"));
                assert_eq!(request.header("accept"), Some("application/vnd.github.raw+json"));
                TestReply::status(200, "v1.4.2-dev.7\n")
            }
            "/repos/yannelli/pi-rust/contents/nightly" => TestReply::status(200, "not a tag"),
            _ => TestReply::status(404, "{}"),
        })
        .await;
        let check = |channel| VersionCheckOptions {
            channel,
            url: channel_url(&server.url, GITHUB_REPO, channel),
            ..options(&server)
        };
        let dev = check(ReleaseChannel::Dev);
        assert_eq!(check_for_new_pi_version("1.4.2+dev.6", &dev, false).await.unwrap().version, "1.4.2+dev.7");
        assert_eq!(check_for_new_pi_version("1.4.2+dev.7", &dev, false).await, None);
        assert_eq!(check_for_new_pi_version("1.4.3", &dev, false).await, None);
        assert_eq!(check_for_new_pi_version("1.4.2", &check(ReleaseChannel::Nightly), false).await, None);
        assert_eq!(check_for_new_pi_version("1.4.2+dev.7", &check(ReleaseChannel::Stable), false).await, None);
    }

    #[tokio::test]
    async fn returns_only_newer_github_releases() {
        let server = TestServer::start(|_| TestReply::json(&release("v1.2.3"))).await;
        let mut options = options(&server);
        assert_eq!(check_for_new_pi_version("1.2.3", &options, false).await, None);
        let latest = check_for_new_pi_version("1.2.2", &options, false).await.unwrap();
        assert_eq!(latest, LatestPiRelease { version: "1.2.3".into(), package_name: None, note: None });
        let request = &server.requests()[0];
        assert!(request.header("user-agent").unwrap().starts_with("pi/1.2.3 "));
        assert_eq!(request.header("accept"), Some("application/vnd.github+json"));
        assert_eq!(request.path(), PATH);
        assert_eq!(request.header("authorization"), None);
        options.token = Some("gh-token".into());
        check_for_new_pi_version("1.2.2", &options, false).await.unwrap();
        assert_eq!(server.requests()[2].header("authorization"), Some("Bearer gh-token"));
    }

    #[tokio::test]
    async fn explicit_requests_retry_but_startup_checks_do_not() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let server = TestServer::start(move |_| {
            if counter.fetch_add(1, AtomicOrdering::SeqCst) < 2 {
                TestReply::status(503, "down")
            } else {
                TestReply::json(&release("v1.2.4"))
            }
        })
        .await;
        let mut options = options(&server);
        assert_eq!(check_for_new_pi_version("1.2.3", &options, false).await, None);
        assert_eq!(calls.load(AtomicOrdering::SeqCst), 1);
        calls.store(0, AtomicOrdering::SeqCst);
        options.retry = true;
        assert_eq!(get_latest_pi_version("1.2.3", &options).await.unwrap().as_deref(), Some("1.2.4"));
        assert_eq!(calls.load(AtomicOrdering::SeqCst), 3);
    }

    #[tokio::test]
    async fn skip_and_offline_avoid_requests() {
        let server = TestServer::start(|_| TestReply::json(&release("9.9.9"))).await;
        let mut options = options(&server);
        assert_eq!(check_for_new_pi_version("1.0.0", &options, true).await, None);
        assert!(server.requests().is_empty());
        assert_eq!(get_latest_pi_version("1.0.0", &options).await.unwrap().as_deref(), Some("9.9.9"));
        options.offline = true;
        assert_eq!(get_latest_pi_version("1.0.0", &options).await.unwrap(), None);
        assert_eq!(server.requests().len(), 1);
    }

    #[tokio::test]
    async fn missing_tags_prereleases_and_http_errors_return_none() {
        let server = TestServer::start(|request| match request.query("case").as_deref() {
            Some("blank") => TestReply::json(&json!({"name": "no tag"})),
            Some("pre") => TestReply::json(&json!({"tag_name": "v2.0.0-rc.1", "prerelease": true})),
            _ => TestReply::status(404, "missing"),
        })
        .await;
        let mut options = options(&server);
        for case in ["blank", "pre"] {
            options.url = format!("{}{PATH}?case={case}", server.url);
            assert_eq!(get_latest_pi_release("1.0.0", &options).await.unwrap(), None);
        }
        options.url = format!("{}{PATH}", server.url);
        assert_eq!(get_latest_pi_release("1.0.0", &options).await.unwrap(), None);
    }
}
