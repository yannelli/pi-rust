//! Shell commands that installed packages add to pi (a pi-rust extension): the `pi.cli` entries of
//! `package.json`. `pi <name>` or `pi --<flag>` starts the entry's program in place of pi.
//!
//! Only installed user packages count. A project's packages never add commands, so a checkout
//! cannot change what `pi <name>` runs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use pi_ai::env::ChildProcessEnv as _;

use super::manifest::{CliEntry, cli_entries, native_entries, native_program, read_package_json};
use super::marketplace::package_path_in;
use super::resolve::collect_package_resources;
use super::settings_ops::package_source_text;
use super::source::{ParsedSource, parse_source};
use super::{PackageManager, PackageManagerOptions};
use crate::cli::FlagValue;
use crate::cli::table::{CLI_COMMANDS, option_words};
use crate::resources::discovery::ResourceAccumulator;
use crate::resources::paths::resolve_path;
use crate::resources::{PathMetadata, SourceOrigin, SourceScope};
use crate::settings::schema::PackageSource;
use crate::settings::{SettingsManager, SettingsOptions, SettingsScope};

/// The variable that names the running pi for the program of a command.
pub const CLI_PROGRAM_ENV: &str = "PI_CLI_PROGRAM";

/// Commands pi handles that the command table does not list.
const RESERVED_NAMES: [&str; 1] = ["experimental"];

/// One command an installed package adds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionCommand {
    /// The word after `pi`; `None` when only `flags` start it.
    pub name: Option<String>,
    /// Long flags with their dashes, such as `--bg`.
    pub flags: Vec<String>,
    /// Arguments shown after the name in `pi --help`.
    pub usage: String,
    pub description: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    /// The package source from the settings, for messages.
    pub package: String,
}

/// Whether `word` can be a command name: lowercase letters, digits, and hyphens after a letter.
/// Prompts rarely look like this, so most runs never read a package for them.
fn is_command_name(word: &str) -> bool {
    word.len() <= 32
        && word.starts_with(|c: char| c.is_ascii_lowercase())
        && word.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn is_own_command(name: &str) -> bool {
    CLI_COMMANDS.iter().any(|command| command.name == name) || RESERVED_NAMES.contains(&name)
}

/// The names and flags of `entry` that are valid and not pi's own.
fn usable_words(entry: &CliEntry) -> (Option<String>, Vec<String>) {
    let name = entry.name.clone().filter(|name| is_command_name(name) && !is_own_command(name));
    let own = option_words();
    let flags = entry
        .flags
        .iter()
        .filter(|flag| flag.strip_prefix("--").is_some_and(is_command_name) && !own.contains(&flag.as_str()));
    (name, flags.cloned().collect())
}

impl PackageManager {
    /// Where a user package is installed; `None` when it is not. Starts no program.
    fn installed_user_package(&self, source: &str) -> Option<PathBuf> {
        let scope = SourceScope::User;
        let path = match parse_source(source) {
            ParsedSource::Marketplace { name, .. } => package_path_in(&self.agent_dir, &name).ok()?,
            ParsedSource::Local(local) => resolve_path(&local.path, &self.agent_dir),
            ParsedSource::Npm(npm) => self.managed_npm_install_path(&npm, scope).ok()?,
            ParsedSource::Git(git) => self.git_install_path(&git, scope).ok()?,
            ParsedSource::Archive(archive) => self.archive_install_path(&archive, scope).ok()?,
        };
        path.is_dir().then_some(path)
    }

    /// The commands of the installed user packages, in the order of the settings.
    pub fn extension_commands(&self) -> Vec<ExtensionCommand> {
        let packages = self.settings.packages(SettingsScope::Global);
        packages.iter().flat_map(|package| self.package_commands(package)).collect()
    }

    fn package_commands(&self, package: &PackageSource) -> Vec<ExtensionCommand> {
        let source = package_source_text(package);
        let Some(root) = self.installed_user_package(source) else { return Vec::new() };
        let Some(manifest) = read_package_json(&root.join("package.json")) else { return Vec::new() };
        let entries = cli_entries(&manifest);
        if entries.is_empty() {
            return Vec::new();
        }
        // A package whose extensions are all disabled adds no commands.
        if let PackageSource::Filtered(filter) = package {
            let mut resources = ResourceAccumulator::default();
            let mut metadata = PathMetadata {
                base_dir: Some(root.clone()),
                package_root: Some(root.clone()),
                ..PathMetadata::new(source, SourceScope::User, SourceOrigin::Package)
            };
            collect_package_resources(&mut resources, &root, Some(filter), &mut metadata);
            if !resources.into_resolved().extensions.iter().any(|resource| resource.enabled) {
                return Vec::new();
            }
        }
        let native = native_entries(&manifest).into_iter().next().map(|entry| entry.command);
        entries
            .into_iter()
            .filter_map(|entry| {
                let (name, flags) = usable_words(&entry);
                if name.is_none() && flags.is_empty() {
                    return None;
                }
                let command = entry.command.or_else(|| native.clone())?;
                Some(ExtensionCommand {
                    name,
                    flags,
                    usage: entry.usage,
                    description: entry.description,
                    program: native_program(&root, &command),
                    args: entry.args,
                    env: entry.env,
                    package: source.to_string(),
                })
            })
            .collect()
    }
}

/// The manager of the user packages of `agent_dir`. It reads no project settings.
fn user_packages(agent_dir: &Path) -> PackageManager {
    let settings = SettingsManager::create(agent_dir, agent_dir, SettingsOptions { project_trusted: false });
    PackageManager::new(PackageManagerOptions::new(agent_dir, agent_dir, Arc::new(settings)))
}

/// The commands that the user packages of `agent_dir` add to pi.
pub fn extension_commands(agent_dir: &Path) -> Vec<ExtensionCommand> {
    user_packages(agent_dir).extension_commands()
}

/// The first of `commands` that matches. Another package with the same `word` gives a warning.
fn pick(
    commands: Vec<ExtensionCommand>,
    word: &str,
    matches: impl Fn(&ExtensionCommand) -> bool,
) -> Option<ExtensionCommand> {
    let mut found = commands.into_iter().filter(matches);
    let first = found.next()?;
    if let Some(other) = found.find(|command| command.package != first.package) {
        eprintln!("Warning: {} and {} both add \"{word}\"; using {}", first.package, other.package, first.package);
    }
    Some(first)
}

/// Run `pi <name> ...` of an installed package. `None` when `raw` is another command or a prompt.
pub fn run_extension_command(raw: &[String], agent_dir: &Path) -> Option<i32> {
    let word = raw.first().filter(|word| is_command_name(word) && !is_own_command(word))?;
    let command = pick(extension_commands(agent_dir), word, |command| command.name.as_ref() == Some(word))?;
    Some(command.run(&raw[1..]))
}

/// Run the command that claims one of the `unknown` flags, which pi itself does not have. Its
/// program gets the options as typed, then `--`, then the messages and `@files`.
pub fn run_extension_flag(raw: &[String], unknown: &[(String, FlagValue)], agent_dir: &Path) -> Option<i32> {
    if unknown.is_empty() {
        return None;
    }
    let commands = extension_commands(agent_dir);
    let flag = unknown
        .iter()
        .map(|(name, _)| format!("--{name}"))
        .find(|flag| commands.iter().any(|command| command.flags.contains(flag)))?;
    let command = pick(commands, &flag, |command| command.flags.contains(&flag))?;
    Some(command.run(&options_then_messages(raw, &flag)))
}

/// `raw` with the options first and the messages after `--`. `flag` takes no separate value, so
/// a word after it is a message.
fn options_then_messages(raw: &[String], flag: &str) -> Vec<String> {
    let claimed = |arg: &String| arg == flag || arg.strip_prefix(flag).is_some_and(|rest| rest.starts_with('='));
    let separator = raw.iter().position(|arg| arg == "--").unwrap_or(raw.len());
    let own: Vec<String> = raw[..separator].iter().filter(|arg| claimed(arg)).cloned().collect();
    let rest: Vec<String> = raw
        .iter()
        .enumerate()
        .filter(|(index, arg)| *index >= separator || !claimed(arg))
        .map(|(_, a)| a.clone())
        .collect();
    let positionals = crate::cli::parse_args(&rest).positionals;
    let mut args = own;
    let mut messages = Vec::new();
    for (index, arg) in rest.into_iter().enumerate() {
        if positionals.contains(&index) {
            messages.push(arg);
        } else if arg != "--" {
            args.push(arg);
        }
    }
    args.push("--".into());
    args.extend(messages);
    args
}

impl ExtensionCommand {
    /// Starts the program in place of pi: on Unix it replaces this process; elsewhere pi waits and
    /// returns its exit code.
    fn run(&self, args: &[String]) -> i32 {
        let mut command = Command::new(&self.program);
        command.args(&self.args).args(args).child_process_env().envs(&self.env);
        if let Ok(pi) = std::env::current_exe() {
            command.env(CLI_PROGRAM_ENV, pi);
        }
        match crate::platform::process::replace(&mut command) {
            Ok(code) => code,
            Err(error) => {
                eprintln!("Error: cannot start {} of {}: {error}", self.program.display(), self.package);
                1
            }
        }
    }

    /// `agents [--json]`, or the flags of a command without a name.
    pub fn label(&self) -> String {
        let words = self.name.clone().unwrap_or_else(|| self.flags.join(", "));
        format!("{words} {}", self.usage).trim_end().to_string()
    }
}
