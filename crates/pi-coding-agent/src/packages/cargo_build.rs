//! Builds the Rust programs of git packages with `cargo install`. The build runs in a temporary
//! clone: a checkout in `<project>/.pi/git` would join the Cargo workspace of that project.

use std::path::{Path, PathBuf};

use anyhow::{Context, anyhow, bail};
use serde::Deserialize;
use serde_json::{Value, json};

use super::PackageManager;
use super::manifest::{cli_entries, native_entries, native_program, read_package_json};
use super::paths::private_temp_folder;
use super::runner::CommandSpec;
use crate::resources::paths::normalize;
use crate::session::ids::uuid_v4;

/// A crate that depends on this SDK is a pi extension.
const SDK_CRATE: &str = "pi-ext-sdk";

#[derive(Deserialize)]
struct CargoMetadata {
    packages: Vec<CargoPackage>,
    workspace_root: PathBuf,
}

#[derive(Deserialize)]
struct CargoPackage {
    name: String,
    version: String,
    description: Option<String>,
    manifest_path: PathBuf,
    targets: Vec<CargoTarget>,
    dependencies: Vec<CargoDependency>,
}

#[derive(Deserialize)]
struct CargoTarget {
    name: String,
    kind: Vec<String>,
}

#[derive(Deserialize)]
struct CargoDependency {
    name: String,
    /// `None` for normal dependencies, else `dev` or `build`.
    kind: Option<String>,
}

impl CargoPackage {
    fn binaries(&self) -> Vec<&str> {
        let is_binary = |target: &&CargoTarget| target.kind.iter().any(|kind| kind == "bin");
        self.targets.iter().filter(is_binary).map(|target| target.name.as_str()).collect()
    }

    fn is_extension(&self) -> bool {
        let uses_sdk = self.dependencies.iter().any(|dep| dep.name == SDK_CRATE && dep.kind.is_none());
        uses_sdk && !self.binaries().is_empty()
    }
}

impl CargoMetadata {
    /// The `package.json` of a repository that has only a `Cargo.toml`.
    fn native_manifest(&self) -> anyhow::Result<Value> {
        let extensions: Vec<&CargoPackage> = self.packages.iter().filter(|package| package.is_extension()).collect();
        let root = extensions.iter().find(|package| package.manifest_path.parent() == Some(&self.workspace_root));
        let package = match (root, extensions.as_slice()) {
            (Some(package), _) => package,
            (None, [package]) => package,
            (None, []) => bail!("No crate with a binary depends on {SDK_CRATE}"),
            (None, several) => {
                let names: Vec<&str> = several.iter().map(|package| package.name.as_str()).collect();
                bail!("Several crates are extensions: {}. Add a package.json with pi.native entries", names.join(", "))
            }
        };
        let binaries = package.binaries();
        let [binary] = binaries.as_slice() else {
            bail!(
                "{} has several binaries: {}. Add a package.json with pi.native entries",
                package.name,
                binaries.join(", ")
            );
        };
        let mut manifest = json!({
            "name": package.name,
            "version": package.version,
            "pi": { "native": [{ "command": format!("bin/{binary}") }] },
        });
        if let Some(description) = &package.description {
            manifest["description"] = json!(description);
        }
        Ok(manifest)
    }
}

/// Programs that `package` starts from its own directory and that do not exist there.
fn missing_programs(dir: &Path, package: &Value) -> Vec<PathBuf> {
    let dir = normalize(dir);
    let native = native_entries(package).into_iter().map(|entry| entry.command);
    let cli = cli_entries(package).into_iter().filter_map(|entry| entry.command);
    let mut programs: Vec<PathBuf> = native
        .chain(cli)
        .map(|command| normalize(&native_program(&dir, &command)))
        .filter(|program| program.starts_with(&dir) && !program.exists())
        .collect();
    programs.sort();
    programs.dedup();
    programs
}

fn needs_cargo_build(dir: &Path) -> bool {
    let Ok(cargo_toml) = std::fs::read_to_string(dir.join("Cargo.toml")) else { return false };
    let package_json = dir.join("package.json");
    if !package_json.exists() {
        return cargo_toml.contains(SDK_CRATE);
    }
    read_package_json(&package_json).is_some_and(|package| !missing_programs(dir, &package).is_empty())
}

/// A private temporary directory that is deleted on drop.
struct BuildDir(PathBuf);

impl BuildDir {
    /// Cargo and rustup read `.cargo/config.toml` and `rust-toolchain.toml` from every parent of
    /// the build, so it must not run under a shared directory such as `/tmp`.
    fn create(agent_dir: &Path) -> anyhow::Result<Self> {
        let parent = private_temp_folder(agent_dir, "cargo")
            .with_context(|| format!("Could not create {}", agent_dir.join("tmp/cargo").display()))?;
        let path = parent.join(format!("pi-cargo-{}", uuid_v4()));
        create_private_dir(&path).with_context(|| format!("Could not create {}", path.display()))?;
        Ok(Self(path))
    }
}

#[cfg(unix)]
fn create_private_dir(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(path)
}

#[cfg(not(unix))]
fn create_private_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir(path)
}

impl Drop for BuildDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn explain_missing_cargo(error: anyhow::Error) -> anyhow::Error {
    let not_found = |cause: &(dyn std::error::Error + 'static)| {
        cause.downcast_ref::<std::io::Error>().is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound)
    };
    if error.chain().any(not_found) {
        return anyhow!("This is a Rust extension and cargo was not found. Install Rust from https://rustup.rs");
    }
    error
}

/// `PATH` with `bin` first. Without it, cargo tells the user to add the temporary directory.
fn path_with(bin: &Path) -> Option<String> {
    let path = pi_ai::env::process_env_value("PATH").unwrap_or_default();
    let dirs = std::iter::once(bin.to_path_buf()).chain(std::env::split_paths(&path));
    std::env::join_paths(dirs).ok()?.into_string().ok()
}

/// Copy `built` next to `program`, then rename it, so a running program is never overwritten.
fn place_program(built: &Path, program: &Path) -> anyhow::Result<()> {
    let name = program.file_name().unwrap_or_default().to_string_lossy();
    let temp = program.with_file_name(format!(".{name}.{}", uuid_v4()));
    let place = || {
        std::fs::create_dir_all(program.parent().unwrap_or(Path::new(".")))?;
        std::fs::copy(built, &temp)?;
        std::fs::rename(&temp, program)
    };
    place()
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&temp);
        })
        .with_context(|| format!("Could not write {}", program.display()))
}

impl PackageManager {
    /// Build the programs that the checkout in `dir` declares but does not contain. A repository
    /// without a `package.json` gets one when its crate uses the extension SDK.
    pub(crate) async fn build_rust_programs(&self, dir: &Path) -> anyhow::Result<()> {
        if !needs_cargo_build(dir) {
            return Ok(());
        }
        let build = BuildDir::create(&self.agent_dir)?;
        let source = build.0.join("source");
        self.git(&["clone", "--quiet", &dir.display().to_string(), &source.display().to_string()], dir).await?;
        let metadata = self.cargo_metadata(&source).await?;
        let package_json = dir.join("package.json");
        let generated = if package_json.exists() { None } else { Some(metadata.native_manifest()?) };
        let package = generated.clone().or_else(|| read_package_json(&package_json)).unwrap_or_default();
        for program in missing_programs(dir, &package) {
            let built = self.cargo_install(&source, &metadata, &program, &build.0).await?;
            place_program(&built, &program)?;
        }
        if let Some(manifest) = generated {
            std::fs::write(&package_json, serde_json::to_string_pretty(&manifest)?)?;
        }
        Ok(())
    }

    async fn cargo_metadata(&self, source: &Path) -> anyhow::Result<CargoMetadata> {
        let spec = CommandSpec::new("cargo", ["metadata", "--no-deps", "--format-version", "1"]).in_dir(source);
        let output = self.runner.capture(&spec).await.map_err(explain_missing_cargo)?;
        serde_json::from_str(&output).context("cargo metadata returned JSON that is not valid")
    }

    /// Build the binary target with the file name of `program`; returns the built file.
    async fn cargo_install(
        &self,
        source: &Path,
        metadata: &CargoMetadata,
        program: &Path,
        root: &Path,
    ) -> anyhow::Result<PathBuf> {
        let binary = program.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let package = metadata.packages.iter().find(|package| package.binaries().contains(&binary.as_str()));
        let crate_dir = package
            .and_then(|package| package.manifest_path.parent())
            .with_context(|| format!("Cargo.toml has no binary target named {binary}"))?;
        let (crate_dir, root_text) = (crate_dir.display().to_string(), root.display().to_string());
        let args = ["install", "--locked", "--no-track", "--path", &crate_dir, "--bin", &binary, "--root", &root_text];
        let mut spec = CommandSpec::new("cargo", args).in_dir(source);
        if let Some(path) = path_with(&root.join("bin")) {
            spec = spec.with_env("PATH", &path);
        }
        self.runner.run(&spec).await.map_err(explain_missing_cargo)?;
        Ok(root.join("bin").join(format!("{binary}{}", std::env::consts::EXE_SUFFIX)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(name: &str, dir: &str, binaries: &[&str], dependency_kind: Value) -> Value {
        let targets: Vec<Value> = binaries.iter().map(|name| json!({ "name": name, "kind": ["bin"] })).collect();
        json!({
            "name": name, "version": "1.2.0", "description": null, "manifest_path": format!("{dir}/Cargo.toml"),
            "targets": targets, "dependencies": [{ "name": SDK_CRATE, "kind": dependency_kind }],
        })
    }

    fn manifest(packages: Vec<Value>) -> Result<Value, String> {
        let metadata = json!({ "packages": packages, "workspace_root": "/repo" });
        let metadata: CargoMetadata = serde_json::from_value(metadata).unwrap();
        metadata.native_manifest().map_err(|error| error.to_string())
    }

    #[test]
    fn the_root_crate_wins_over_other_extension_crates() {
        let other = package("other", "/repo/other", &["other"], Value::Null);
        let root = package("pi-ext-hello", "/repo", &["hello"], Value::Null);
        assert_eq!(
            manifest(vec![other.clone(), root]).unwrap(),
            json!({ "name": "pi-ext-hello", "version": "1.2.0", "pi": { "native": [{ "command": "bin/hello" }] } })
        );
        assert_eq!(manifest(vec![other]).unwrap()["name"], "other");
    }

    #[test]
    fn ambiguous_repositories_ask_for_a_manifest() {
        let a = package("a", "/repo/a", &["a"], Value::Null);
        let b = package("b", "/repo/b", &["b"], Value::Null);
        assert!(manifest(vec![a, b]).unwrap_err().contains("Several crates are extensions: a, b."));
        let two = package("two", "/repo", &["x", "y"], Value::Null);
        assert!(manifest(vec![two]).unwrap_err().contains("two has several binaries: x, y."));
        let dev = package("dev", "/repo", &["dev"], json!("dev"));
        assert!(manifest(vec![dev]).unwrap_err().contains("No crate with a binary"));
    }

    #[test]
    fn programs_outside_the_package_are_not_built() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Cargo.toml"), "[package]").unwrap();
        let package = |command: &str| json!({ "pi": { "native": [{ "command": command }] } });
        for command in ["../other/ext", "/usr/bin/ext"] {
            assert!(missing_programs(dir.path(), &package(command)).is_empty(), "{command}");
        }
        assert_eq!(missing_programs(dir.path(), &package("bin/ext")).len(), 1);
    }
}
