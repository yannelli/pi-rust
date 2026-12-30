//! Release channels (a pi-rust extension). `stable` follows GitHub's latest release. `nightly` and
//! `dev` follow the tag in a file of the `release-channels` branch. The release workflows move
//! that file after they publish a build.

use super::install::{InstallMethod, detect_install_method};
use crate::settings::schema::{ReleaseChannel, Settings};

pub const RELEASE_CHANNEL_ENV: &str = "PI_RELEASE_CHANNEL";

/// Makes the GitHub contents API answer with the file itself.
pub const CHANNEL_FILE_ACCEPT: &str = "application/vnd.github.raw+json";

/// The channel an installation asks for and the one it can follow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChannelSelection {
    /// `PI_RELEASE_CHANNEL`, else the global `releaseChannel` setting.
    pub requested: ReleaseChannel,
    pub followed: ReleaseChannel,
}

impl ChannelSelection {
    /// Only an installation that replaces its own binary can leave `stable`: Cargo and Homebrew
    /// install stable releases, and a source build of a dev tag prints the stable version.
    pub fn new(requested: ReleaseChannel, method: &InstallMethod, custom_command: bool) -> Self {
        let replaces_itself = *method == InstallMethod::Release && !custom_command;
        Self { requested, followed: if replaces_itself { requested } else { ReleaseChannel::Stable } }
    }

    /// The selection for the running binary; `global` holds the global settings, because a project
    /// must not switch the installation to another channel.
    pub fn for_current_process(global: &Settings) -> Self {
        let requested = requested_channel(
            pi_ai::env::process_env_value(RELEASE_CHANNEL_ENV).as_deref(),
            global.release_channel.unwrap_or_default(),
        );
        let custom = super::get_configured_self_update_argv(global.self_update_command.as_deref()).is_some();
        let method = std::env::current_exe().map_or(InstallMethod::Release, |executable| {
            detect_install_method(&executable, super::cargo_home().as_deref(), &crate::config::home_dir())
        });
        Self::new(requested, &method, custom)
    }

    /// Why the requested channel has no effect, if it has none.
    pub fn note(&self) -> Option<String> {
        (self.requested != self.followed).then(|| {
            format!(
                "The {} channel works only with a release installation. This installation follows {}.",
                self.requested.as_str(),
                self.followed.as_str()
            )
        })
    }
}

/// A valid `PI_RELEASE_CHANNEL` (`env`), else the setting.
pub fn requested_channel(env: Option<&str>, setting: ReleaseChannel) -> ReleaseChannel {
    env.and_then(ReleaseChannel::parse).unwrap_or(setting)
}

/// The GitHub API URL that names the newest release of `channel`.
pub fn channel_url(api_url: &str, repo: &str, channel: ReleaseChannel) -> String {
    let repo_url = format!("{}/repos/{repo}", api_url.trim_end_matches('/'));
    match channel {
        ReleaseChannel::Stable => format!("{repo_url}/releases/latest"),
        ReleaseChannel::Nightly | ReleaseChannel::Dev => {
            format!("{repo_url}/contents/{}?ref=release-channels", channel.as_str())
        }
    }
}

/// The release tag in a channel file, or `None` when the text is not one.
pub fn parse_channel_file(text: &str) -> Option<&str> {
    let tag = text.trim();
    semver::Version::parse(tag.strip_prefix('v')?).is_ok().then_some(tag)
}

/// The version the release at `tag` prints. Dev builds are tagged `v1.4.2-dev.7` and print
/// `1.4.2+dev.7`: version ranges such as `>=1.4.0` reject a `-dev.7` prerelease.
pub fn version_of_tag(tag: &str) -> String {
    let version = tag.trim();
    let version = version.strip_prefix('v').unwrap_or(version);
    match version.split_once("-dev.") {
        Some((core, build)) if build.parse::<u64>().is_ok() => format!("{core}+dev.{build}"),
        _ => version.to_string(),
    }
}
