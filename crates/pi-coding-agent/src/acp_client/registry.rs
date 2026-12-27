//! The ACP registry index (`agentclientprotocol/registry`) and the built-in Kiro and Amp entries.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const REGISTRY_URL: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RegistryAgent {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub repository: Option<String>,
    pub website: Option<String>,
    pub authors: Vec<String>,
    pub license: Option<String>,
    pub icon: Option<String>,
    pub distribution: Distribution,
    /// Set for the entries of [`builtin_agents`].
    #[serde(skip)]
    pub builtin: bool,
    /// A program that the user installs, started from PATH. Set for Kiro.
    #[serde(skip)]
    pub local: Option<LocalCommand>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Distribution {
    pub binary: BTreeMap<String, BinaryTarget>,
    pub npx: Option<PackageTarget>,
    pub uvx: Option<PackageTarget>,
}

impl Distribution {
    /// A binary for this host, `npx`, or `uvx`.
    pub fn has_package_for_host(&self) -> bool {
        platform_key().is_some_and(|key| self.binary.contains_key(key)) || self.npx.is_some() || self.uvx.is_some()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BinaryTarget {
    pub archive: String,
    pub sha256: Option<String>,
    /// Relative to the unpacked archive.
    pub cmd: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PackageTarget {
    pub package: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalCommand {
    pub program: String,
    pub args: Vec<String>,
    /// Shown when `program` is not on PATH.
    pub install_hint: String,
    /// The official installer of `program`, which pi offers to run in the terminal.
    pub installer: Vec<String>,
    /// Folders the installer puts `program` in, searched after PATH.
    pub install_dirs: Vec<String>,
    pub login: Vec<String>,
}

/// [`REGISTRY_URL`], or `PI_ACP_REGISTRY_URL` when set.
pub fn registry_url() -> String {
    std::env::var("PI_ACP_REGISTRY_URL")
        .ok()
        .filter(|url| !url.trim().is_empty())
        .unwrap_or_else(|| REGISTRY_URL.into())
}

/// `PI_ACP_REGISTRY_URL`, then the `acpRegistryUrl` setting, then [`REGISTRY_URL`].
pub fn registry_url_for(settings: &crate::settings::SettingsManager) -> String {
    let configured = std::env::var("PI_ACP_REGISTRY_URL").ok().filter(|url| !url.trim().is_empty());
    let setting = || settings.settings().extra.get("acpRegistryUrl").and_then(Value::as_str).map(str::to_string);
    configured.or_else(|| setting().filter(|url| !url.trim().is_empty())).unwrap_or_else(|| REGISTRY_URL.into())
}

pub async fn fetch(url: &str) -> Result<Vec<RegistryAgent>, String> {
    fetch_with(&pi_ai::http::shared_client(), url).await
}

/// Agents of the index at `url`. Agents that do not parse are skipped.
pub(crate) async fn fetch_with(client: &reqwest::Client, url: &str) -> Result<Vec<RegistryAgent>, String> {
    let response = client
        .get(url)
        .header(reqwest::header::USER_AGENT, crate::platform::pi_user_agent(crate::platform::VERSION))
        .send()
        .await
        .map_err(|error| format!("Could not fetch the ACP registry {url}: {error}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("Could not fetch the ACP registry {url}: HTTP {}", status.as_u16()));
    }
    let bytes = response.bytes().await.map_err(|error| format!("Could not fetch the ACP registry {url}: {error}"))?;
    let body: Value =
        serde_json::from_slice(&bytes).map_err(|error| format!("The ACP registry {url} is not valid JSON: {error}"))?;
    let Some(Value::Array(agents)) = body.get("agents") else {
        return Err(format!("The ACP registry {url} has no agents list"));
    };
    Ok(agents
        .iter()
        .filter_map(|agent| serde_json::from_value::<RegistryAgent>(agent.clone()).ok())
        .filter(|agent| !agent.id.is_empty())
        .collect())
}

pub fn builtin_agents() -> Vec<RegistryAgent> {
    let kiro = RegistryAgent {
        id: "kiro".into(),
        name: "Kiro CLI (V3)".into(),
        description: "Kiro CLI V3 over ACP (kiro-cli acp --agent-engine=v3)".into(),
        website: Some("https://kiro.dev/docs/cli/acp/".into()),
        builtin: true,
        local: Some(LocalCommand {
            program: "kiro-cli".into(),
            args: vec!["acp".into(), "--agent-engine=v3".into()],
            install_hint: "Install Kiro CLI with `curl -fsSL https://cli.kiro.dev/install | bash`, then try again."
                .into(),
            installer: vec!["sh".into(), "-c".into(), "curl -fsSL https://cli.kiro.dev/install | bash".into()],
            install_dirs: vec!["~/.local/bin".into()],
            login: vec!["kiro-cli".into(), "login".into()],
        }),
        ..RegistryAgent::default()
    };
    let amp = RegistryAgent {
        id: "amp-acp".into(),
        name: "Amp".into(),
        description: "Amp through the amp-acp adapter (npx amp-acp)".into(),
        repository: Some("https://github.com/tao12345666333/amp-acp".into()),
        website: Some("https://ampcode.com".into()),
        distribution: Distribution {
            npx: Some(PackageTarget { package: "amp-acp".into(), ..PackageTarget::default() }),
            ..Distribution::default()
        },
        builtin: true,
        ..RegistryAgent::default()
    };
    vec![kiro, amp]
}

/// `agents` plus the built-in entries whose ID the registry does not list, or lists with no
/// package for this host, such as `amp-acp` on musl.
pub fn with_builtins(mut agents: Vec<RegistryAgent>) -> Vec<RegistryAgent> {
    for builtin in builtin_agents() {
        match agents.iter().position(|agent| agent.id == builtin.id) {
            Some(index) if !agents[index].distribution.has_package_for_host() => agents[index] = builtin,
            Some(_) => {}
            None => agents.push(builtin),
        }
    }
    agents
}

/// The registry platform key of this host, such as `darwin-aarch64` or `linux-x86_64-musl`.
pub fn platform_key() -> Option<&'static str> {
    static KEY: LazyLock<Option<&'static str>> = LazyLock::new(|| {
        let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
        platform_key_for(os, arch, os == "linux" && host_libc_is_musl(arch))
    });
    *KEY
}

/// On a musl host the registry wants the `-musl` target and no fallback to the glibc build.
pub(super) fn platform_key_for(os: &str, arch: &str, musl: bool) -> Option<&'static str> {
    Some(match (os, arch, musl) {
        ("macos", "aarch64", _) => "darwin-aarch64",
        ("macos", "x86_64", _) => "darwin-x86_64",
        ("linux", "aarch64", false) => "linux-aarch64",
        ("linux", "aarch64", true) => "linux-aarch64-musl",
        ("linux", "x86_64", false) => "linux-x86_64",
        ("linux", "x86_64", true) => "linux-x86_64-musl",
        ("windows", "aarch64", _) => "windows-aarch64",
        ("windows", "x86_64", _) => "windows-x86_64",
        _ => return None,
    })
}

/// pi's Linux builds link musl statically and run on glibc hosts too, so the host decides, not the build.
fn host_libc_is_musl(arch: &str) -> bool {
    let ldd = std::fs::read("/usr/bin/ldd").ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    libc_is_musl(ldd.as_deref(), || Path::new(&format!("/lib/ld-musl-{arch}.so.1")).exists())
}

/// The `ldd` script names its libc. Without one, the musl loader decides.
pub(super) fn libc_is_musl(ldd: Option<&str>, musl_loader_exists: impl FnOnce() -> bool) -> bool {
    match ldd {
        Some(script) if script.contains("musl") => true,
        Some(script) if script.contains("GNU C Library") => false,
        _ => musl_loader_exists(),
    }
}
