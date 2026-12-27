//! `powershell` tool: the shell tool with PowerShell, Windows only (upstream `createPowerShellTool`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;

use super::shell::{SessionEnvironmentFn, ShellSpawnHook, ShellTool, ShellToolConfig};
use super::shell_process::{
    LocalShellOperations, ShellConfig, ShellExecError, ShellExecOptions, ShellOperations, cache_shell_config,
    powershell_shell_config,
};

/// Makes PowerShell write UTF-8, so output decodes the same as other shells.
const UTF8_OUTPUT_PREFIX: &str = "try { [Console]::OutputEncoding=[System.Text.Encoding]::UTF8 } catch {}\n";

/// Windows PowerShell 5.1 turns redirected native stderr into error records and sets `$?` to false, so
/// `git push 2>&1 | Select-Object -Last 3` exits 1 although git exited 0 (upstream #8842). PowerShell 7 does
/// not. Exit 0 when the last failure is only such a record and the native command exited 0; otherwise keep the
/// -Command rule: 0 when the last statement succeeded, 1 when it failed. The lone `;` keeps an unfinished last
/// statement, such as `Get-ChildItem |`, a parse error instead of continuing into the suffix and running.
const WINDOWS_POWERSHELL_EXIT_SUFFIX: &str = "\n;\nif ($?) { exit 0 }\nif (($LASTEXITCODE -eq 0) -and (\"$($Error[0].FullyQualifiedErrorId)\" -like \"NativeCommandError*\")) { exit 0 }\nexit 1";

pub const POWERSHELL_TOOL_CONFIG: ShellToolConfig = ShellToolConfig {
    name: "powershell",
    label: "powershell",
    shell_name: "PowerShell",
    prompt: "PS>",
    prompt_snippet: "Execute PowerShell commands",
    prompt_guidelines: &["You can inspect PI_* environment variables for current model and session details."],
    temp_file_prefix: "pi-powershell",
};

/// The `powershell` tool. Built by [`ShellTool::powershell`].
pub type PowerShellTool = ShellTool;

/// Options of the PowerShell tool (upstream `PowerShellToolOptions`).
#[derive(Clone)]
pub struct PowerShellToolOptions {
    /// Runs the commands. Default: [`LocalPowerShellOperations`].
    pub operations: Option<Arc<dyn ShellOperations>>,
    /// Expose the session's `PI_*` variables to commands. Default: true.
    pub expose_session_environment: bool,
    pub spawn_hook: Option<ShellSpawnHook>,
    /// Supplies the session variables. Sessions supply their own; standalone tools default to
    /// [`super::set_session_environment`].
    pub session_environment: Option<SessionEnvironmentFn>,
}

impl Default for PowerShellToolOptions {
    fn default() -> Self {
        Self { operations: None, expose_session_environment: true, spawn_hook: None, session_environment: None }
    }
}

type ShellResolver = Arc<dyn Fn() -> anyhow::Result<ShellConfig> + Send + Sync>;

/// Local PowerShell (`pwsh.exe`, then `powershell.exe`) with UTF-8 output. Fails on other systems.
#[derive(Clone)]
pub struct LocalPowerShellOperations {
    resolve: ShellResolver,
}

impl Default for LocalPowerShellOperations {
    fn default() -> Self {
        Self { resolve: Arc::from(cache_shell_config(powershell_shell_config)) }
    }
}

impl LocalPowerShellOperations {
    /// Runs commands with the shell `resolve` gives instead of the one found on this system.
    #[cfg(all(test, windows))]
    pub(crate) fn with_shell_config(resolve: impl Fn() -> anyhow::Result<ShellConfig> + Send + Sync + 'static) -> Self {
        Self { resolve: Arc::new(resolve) }
    }
}

/// The script PowerShell runs for `command` with the shell at `shell`.
pub(crate) fn powershell_script(shell: &Path, command: &str) -> String {
    let file_name = shell.to_string_lossy().rsplit(['/', '\\']).next().unwrap_or_default().to_ascii_lowercase();
    // A final backtick would continue the user's last line into the suffix, so leave such commands unchanged.
    let suffix = match file_name == "powershell.exe" && !command.ends_with('`') {
        true => WINDOWS_POWERSHELL_EXIT_SUFFIX,
        false => "",
    };
    format!("{UTF8_OUTPUT_PREFIX}{command}{suffix}")
}

#[async_trait]
impl ShellOperations for LocalPowerShellOperations {
    async fn exec(&self, command: &str, cwd: &Path, options: ShellExecOptions) -> Result<Option<i32>, ShellExecError> {
        let Ok(config) = (self.resolve)() else {
            // The shell operations report the failed lookup where they would.
            let resolve = self.resolve.clone();
            let operations = LocalShellOperations::new("PowerShell", move || resolve());
            return operations.exec(&format!("{UTF8_OUTPUT_PREFIX}{command}"), cwd, options).await;
        };
        let script = powershell_script(&config.shell, command);
        LocalShellOperations::new("PowerShell", move || Ok(config.clone())).exec(&script, cwd, options).await
    }
}

impl ShellTool {
    pub fn powershell(cwd: PathBuf, options: PowerShellToolOptions) -> Self {
        let operations = options.operations.unwrap_or_else(|| Arc::new(LocalPowerShellOperations::default()));
        let mut tool = Self::with_config(cwd, POWERSHELL_TOOL_CONFIG, operations);
        tool.expose_session_environment = options.expose_session_environment;
        tool.spawn_hook = options.spawn_hook;
        tool.session_environment = options.session_environment;
        tool
    }
}
