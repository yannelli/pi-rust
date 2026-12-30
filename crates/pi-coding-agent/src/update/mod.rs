//! Self-update for release installs (`pi update`): find the newest GitHub release of the
//! release channel, download the archive for this target, check it against `SHA256SUMS`, and replace
//! the running binary. Cargo and Homebrew installs are pointed at their own update command.
//! `PI_SELF_UPDATE_COMMAND` or the `selfUpdateCommand` setting runs the user's own command instead.

pub mod channel;
pub mod configured;
pub mod install;
pub mod release;

#[cfg(test)]
mod tests;

use std::cmp::Ordering;
use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;

use tokio_util::sync::CancellationToken;

pub use channel::{ChannelSelection, RELEASE_CHANNEL_ENV};
pub use configured::{
    SELF_UPDATE_COMMAND_ENV, SELF_UPDATE_PACKAGE_NAME, SelfUpdateCommand, configured_self_update_argv,
    get_configured_self_update_argv, installed_version, make_configured_self_update_command, run_self_update_command,
};
pub use install::{
    CARGO_UPDATE_COMMAND, HOMEBREW_UPDATE_COMMAND, InstallMethod, QUARANTINE_DIR_NAME, cleanup_update_quarantine,
    detect_install_method, extract_binary, parse_sha256sums, replace_executable, sha256_hex, verify_checksum,
};
pub use release::{
    ArchiveKind, GITHUB_REPO, GitHubRelease, ReleaseAsset, ReleaseSource, UpdateError, archive_name, binary_name,
    github_api_url, release_target, select_assets,
};

use crate::platform::version_check::{compare_package_versions, is_newer_package_version};
use crate::resources::brand::APP_NAME;
use crate::settings::schema::{ReleaseChannel, Settings};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelfUpdatePlan {
    pub current_version: String,
    pub channel: ReleaseChannel,
    pub release: GitHubRelease,
    /// Newer than the running version, or forced.
    pub should_run: bool,
}

impl SelfUpdatePlan {
    pub fn latest_version(&self) -> String {
        self.release.version()
    }

    /// Release notes to show before updating.
    pub fn notes(&self) -> Option<&str> {
        self.release.body.as_deref()
    }

    /// The outcome when `should_run` is false.
    fn skipped(&self) -> SelfUpdateOutcome {
        let (version, latest) = (self.current_version.clone(), self.latest_version());
        match compare_package_versions(&version, &latest) {
            Some(Ordering::Greater) => SelfUpdateOutcome::Ahead { version, latest, channel: self.channel },
            _ => SelfUpdateOutcome::UpToDate { version },
        }
    }
}

/// `$CARGO_HOME`, when set.
pub fn cargo_home() -> Option<PathBuf> {
    std::env::var_os("CARGO_HOME").filter(|home| !home.is_empty()).map(PathBuf::from)
}

pub async fn plan_self_update(
    source: &ReleaseSource,
    channel: ReleaseChannel,
    current_version: &str,
    force: bool,
    cancel: &CancellationToken,
) -> Result<SelfUpdatePlan, UpdateError> {
    let release = source.newest_release(channel, cancel).await.map_err(|error| match error {
        UpdateError::Cancelled => UpdateError::Cancelled,
        other => UpdateError::Network(format!("Could not determine latest pi version: {other}")),
    })?;
    let should_run = force || is_newer_package_version(&release.version(), current_version);
    Ok(SelfUpdatePlan { current_version: current_version.into(), channel, release, should_run })
}

#[derive(Clone, Debug)]
pub struct SelfUpdateOptions {
    pub source: ReleaseSource,
    pub channel: ChannelSelection,
    pub current_version: String,
    /// Reinstall even when the running version is the latest.
    pub force: bool,
    pub executable: PathBuf,
    /// Release target triple; `None` on platforms without release archives.
    pub target: Option<String>,
    pub cargo_home: Option<PathBuf>,
    pub home: PathBuf,
    pub cancel: CancellationToken,
    /// `PI_SELF_UPDATE_COMMAND` or the global `selfUpdateCommand` setting, run in place of the
    /// release update for every install method.
    pub configured_command: Option<Vec<String>>,
    /// The `PATH` that finds the `pi` the user runs next; `None` uses the process `PATH`.
    pub version_path: Option<OsString>,
}

impl SelfUpdateOptions {
    /// Options for the running binary; `global` holds the global settings.
    pub fn for_current_process(force: bool, global: &Settings) -> std::io::Result<Self> {
        Ok(Self {
            source: ReleaseSource::default(),
            channel: ChannelSelection::for_current_process(global),
            current_version: crate::platform::VERSION.into(),
            force,
            executable: std::env::current_exe()?,
            target: release_target().map(String::from),
            cargo_home: cargo_home(),
            home: crate::config::home_dir(),
            cancel: CancellationToken::new(),
            configured_command: get_configured_self_update_argv(global.self_update_command.as_deref()),
            version_path: None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SelfUpdateOutcome {
    UpToDate {
        version: String,
    },
    /// The running version is newer than the newest release of the channel, for example after a
    /// switch from `dev` to `stable`.
    Ahead {
        version: String,
        latest: String,
        channel: ReleaseChannel,
    },
    Updated {
        from: String,
        to: String,
        executable: PathBuf,
        notes: Option<String>,
    },
    /// A configured command exited with 0, but `pi --version` does not report the new version.
    Unverified {
        command: String,
        reported: Option<String>,
        expected: String,
    },
}

impl SelfUpdateOutcome {
    /// The line `pi update` prints.
    pub fn message(&self) -> String {
        match self {
            Self::UpToDate { version } => format!("pi is already up to date (v{version})"),
            Self::Ahead { version, latest, channel } => format!(
                "pi v{version} is newer than the latest {} release (v{latest}). To install that release, run: {APP_NAME} update --self --force",
                channel.as_str()
            ),
            Self::Updated { from, to, .. } => format!("Updated pi from {from} to {to}"),
            Self::Unverified { command, reported, expected } => format!(
                "Ran {command}, but `{APP_NAME} --version` reports {}, not {expected}.",
                reported.as_deref().unwrap_or("no version")
            ),
        }
    }
}

async fn newest_plan(options: &SelfUpdateOptions) -> Result<SelfUpdatePlan, UpdateError> {
    let SelfUpdateOptions { source, channel, current_version, force, cancel, .. } = options;
    plan_self_update(source, channel.followed, current_version, *force, cancel).await
}

/// Update the binary at `options.executable` to the newest release of its channel.
pub async fn run_self_update(options: &SelfUpdateOptions) -> Result<SelfUpdateOutcome, UpdateError> {
    let method = detect_install_method(&options.executable, options.cargo_home.as_deref(), &options.home);
    match method {
        InstallMethod::Cargo => {
            return Err(UpdateError::Unsupported(format!(
                "pi was installed with cargo. Update it with: {CARGO_UPDATE_COMMAND}"
            )));
        }
        InstallMethod::Homebrew => {
            return Err(UpdateError::Unsupported(format!(
                "pi was installed with Homebrew. Update it with: {HOMEBREW_UPDATE_COMMAND}"
            )));
        }
        InstallMethod::Release => {}
    }
    let Some(target) = options.target.as_deref() else {
        return Err(UpdateError::Unsupported("No pi release archive is published for this platform.".into()));
    };
    let plan = newest_plan(options).await?;
    if !plan.should_run {
        return Ok(plan.skipped());
    }
    let (archive, kind, sums) = select_assets(&plan.release, target)?;
    let archive_bytes = options.source.download(&archive.url, "application/octet-stream", &options.cancel).await?;
    let sums_bytes = options.source.download(&sums.url, "application/octet-stream", &options.cancel).await?;
    verify_checksum(&String::from_utf8_lossy(&sums_bytes), &archive.name, &archive_bytes)?;
    let binary = extract_binary(&archive_bytes, kind, binary_name(target))?;
    if binary.is_empty() {
        return Err(UpdateError::Release(format!("{} is empty in {}", binary_name(target), archive.name)));
    }
    if options.cancel.is_cancelled() {
        return Err(UpdateError::Cancelled);
    }
    replace_executable(&options.executable, &binary)?;
    Ok(SelfUpdateOutcome::Updated {
        from: options.current_version.clone(),
        to: plan.latest_version(),
        executable: options.executable.clone(),
        notes: plan.notes().map(String::from),
    })
}

/// Run the user-configured self-update command when a newer release exists (or with `force`),
/// then report the version installed on disk. Exit code 0 does not prove an update.
pub async fn run_configured_self_update(
    options: &SelfUpdateOptions,
    argv: &[String],
    out: &mut (dyn Write + Send),
) -> Result<SelfUpdateOutcome, UpdateError> {
    let plan = newest_plan(options).await?;
    if !plan.should_run {
        return Ok(plan.skipped());
    }
    let version = plan.latest_version();
    let command = make_configured_self_update_command(argv, SELF_UPDATE_PACKAGE_NAME, &version);
    run_self_update_command(&command, out, &options.cancel).await?;
    let installed = installed_version(&options.executable, options.version_path.as_ref(), &version).await;
    if installed.as_deref() == Some(version.as_str()) {
        return Ok(SelfUpdateOutcome::Updated {
            from: options.current_version.clone(),
            to: version,
            executable: options.executable.clone(),
            notes: plan.notes().map(String::from),
        });
    }
    Ok(SelfUpdateOutcome::Unverified { command: command.display, reported: installed, expected: version })
}
