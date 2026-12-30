# Install

## Install script

Linux, Android (Termux), and macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/yannelli/pi-rust/main/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/yannelli/pi-rust/main/install.ps1 | iex
```

The script does these steps:

1. It downloads the latest release for your platform.
2. It compares the archive with `SHA256SUMS`.
3. It installs `pi` in `~/.local/bin`. On Windows, it installs `pi` in `%LOCALAPPDATA%\Programs\pi` and adds that folder to your user `Path`.

The scripts do not use sudo and do not send telemetry. `pi update --self` updates an installation from these scripts.

### Script options

To change the installation, set these environment variables:

| Variable | Effect |
| --- | --- |
| `PI_VERSION` | Install this release, for example `1.4.2`, in place of the latest release. `nightly` and `dev` install the newest release of that [channel](#release-channels). |
| `PI_INSTALL_DIR` | Install `pi` in this directory. |
| `PI_RELEASES_URL` | Download from a mirror of `https://github.com/yannelli/pi-rust/releases`. |

Do not set `PI_INSTALL_DIR` to `~/.cargo/bin`. `pi update --self` treats a binary there as a cargo installation.

The mirror in `PI_RELEASES_URL` must serve `latest/download/SHA256SUMS` and `download/<tag>/<file>`. For `nightly` and `dev`, it must also serve `channels/nightly` and `channels/dev`, each a text file with one release tag.

Example:

```sh
curl -fsSL https://raw.githubusercontent.com/yannelli/pi-rust/main/install.sh | PI_VERSION=1.4.2 sh
```

In PowerShell, set `$env:PI_VERSION = "1.4.2"` before `irm`.

## Homebrew

On macOS and Linux (x86_64 and arm64):

```sh
brew install yannelli/tap/pi
```

The formula installs the release archive for your platform. To update, run `brew upgrade yannelli/tap/pi`. `pi update --self` does not replace a Homebrew installation.

## Manual install

Each [release](https://github.com/yannelli/pi-rust/releases) has one archive for each platform and a `SHA256SUMS` file. Each archive contains a `pi-vX.Y.Z-<target>/` folder with these files:

- `pi` or `pi.exe`
- `README.md` and `CHANGELOG.md`
- The license files

| Platform | Target |
| --- | --- |
| Linux x86_64 | `x86_64-unknown-linux-musl` |
| Linux arm64 | `aarch64-unknown-linux-musl` |
| Linux armv7 (32-bit) | `armv7-unknown-linux-musleabihf` |
| Android arm64 (Termux) | `aarch64-linux-android` |
| Android x86_64 (Termux) | `x86_64-linux-android` |
| macOS Apple silicon | `aarch64-apple-darwin` |
| macOS Intel | `x86_64-apple-darwin` |
| Windows x86_64 | `x86_64-pc-windows-msvc` |
| Windows arm64 | `aarch64-pc-windows-msvc` |

### Linux, Android, and macOS

In Termux, use the Android archive for your architecture. The Android binaries target Android 7.0 (API 24) or later. The Linux archives contain static musl binaries.

```sh
# Pick your target from the table.
target=x86_64-unknown-linux-musl
api=https://api.github.com/repos/yannelli/pi-rust/releases/latest
base=https://github.com/yannelli/pi-rust/releases/download

# Get the tag of the latest release.
tag=$(curl -fsSL "$api" \
  | sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p')
file="pi-$tag-$target.tar.gz"

curl -fsSLO "$base/$tag/$file"
curl -fsSLO "$base/$tag/SHA256SUMS"

# On macOS, use shasum -a 256 -c - in place of sha256sum -c -.
grep " $file$" SHA256SUMS | sha256sum -c -

tar -xzf "$file"

# ~/.local/bin must be on PATH.
mkdir -p ~/.local/bin \
  && install -m 755 "pi-$tag-$target/pi" ~/.local/bin/pi
pi --version
```

If macOS stops `pi` after a browser download, run `xattr -d com.apple.quarantine pi`.

### Windows

```powershell
# For Windows arm64, use aarch64-pc-windows-msvc.
$target = "x86_64-pc-windows-msvc"
$api = "https://api.github.com/repos/yannelli/pi-rust/releases/latest"
$base = "https://github.com/yannelli/pi-rust/releases/download"

# Get the tag of the latest release.
$tag = (Invoke-RestMethod $api).tag_name
Invoke-WebRequest "$base/$tag/pi-$tag-$target.zip" -OutFile pi.zip
Expand-Archive pi.zip -DestinationPath "$env:LOCALAPPDATA\pi" -Force
$bin = "$env:LOCALAPPDATA\pi\pi-$tag-$target"
[Environment]::SetEnvironmentVariable(
  "Path",
  "$([Environment]::GetEnvironmentVariable('Path', 'User'));$bin",
  "User"
)
```

Then open a new terminal. The `Path` change applies only to new terminals.

### GitHub CLI

To download the latest archive with the GitHub CLI, run this command:

```sh
gh release download --repo yannelli/pi-rust --pattern '*<target>*'
```

### Verify the build provenance

Each release file has a signed build provenance attestation. To make sure that a file came from the Release workflow of this repository, run this command:

```sh
gh attestation verify pi-$tag-$target.tar.gz --repo yannelli/pi-rust
```

On Windows, use the `.zip` file name.

## Update

- `pi update --self` replaces a release installation with the newest release of its [channel](#release-channels).
- `brew upgrade yannelli/tap/pi` updates a Homebrew installation.
- `pi update --models` updates the model catalogs.

### Release channels

| Channel | Releases |
| --- | --- |
| `stable` (default) | Releases that a maintainer publishes, such as `1.4.2`. |
| `nightly` | The newest `dev` build, once a day. |
| `dev` | A build after merges to `main`, such as `1.4.2+dev.7`: 7 commits after 1.4.2. |

To choose a channel, open `/settings` and change **Release channel**, or set it in `~/.pi/agent/settings.json`:

```json
{
  "releaseChannel": "nightly"
}
```

`PI_RELEASE_CHANNEL` overrides the setting. A project's `.pi/settings.json` cannot set it. The startup version check and `pi update --self` follow the channel, and `pi doctor` shows it.

A change of channel never installs an older build. After a change from `dev` to `stable`, pi waits for the next stable release. To go back at once, run `pi update --self --force`.

To install a channel with the install script:

```sh
curl -fsSL https://raw.githubusercontent.com/yannelli/pi-rust/main/install.sh | PI_VERSION=dev sh
```

`PI_VERSION` selects only this download. Set `releaseChannel` too, or later updates come from `stable`.

Cargo, Homebrew, and custom update command installations always follow `stable`.

### Custom update command

If a wrapper or another package manager provides pi, set `PI_SELF_UPDATE_COMMAND` so `pi update` runs its update command:

```sh
export PI_SELF_UPDATE_COMMAND="cargo install --locked --git https://github.com/yannelli/pi-rust --tag v{version} {packageName}"
```

`pi update` runs it only when the latest GitHub release is newer, replacing `{packageName}`, `{version}`, and `{installSpec}` (`{packageName}@{version}`) with that release. `{packageName}` is `pi-coding-agent`, the Cargo package of pi-rust. The value is split on spaces. For arguments with spaces, use the `selfUpdateCommand` setting in `~/.pi/agent/settings.json` instead, an argv array such as `["nix", "profile", "upgrade", "pi"]`. A project's `.pi/settings.json` cannot set it.

The command replaces the release update for every installation, also for cargo and Homebrew. After it exits, `pi update` prints `Updated pi from X to Y` when `pi --version` reports the new version. Otherwise it prints a warning with the version that `pi --version` reports.

## Build from source

You need Rust 1.88 or newer.

```sh
cargo install --path crates/pi-coding-agent
```
