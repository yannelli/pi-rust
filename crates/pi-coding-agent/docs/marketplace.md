# Extension marketplace

The marketplace has native Rust extensions for pi-rust. Each release has a signed index and binary archives for the supported platforms.

## Find an extension

```sh
pi extensions search
pi extensions search todo
pi extensions info todo
```

Search checks names, descriptions, and tags. Results show the release tag of each installed extension.

For an extension from another repository, `pi extensions info` shows a `Repository` line with the URL and the commit the binary was built from.

In interactive mode, `/extensions` shows the installed extensions and the marketplace. You can search, install, update, remove, enable, and disable extensions there. The [/extensions](commands.md#extensions) section lists the keys.

The Installed tab shows **Native port** for a running npm extension when the signed marketplace index lists its exact installed version under `npmParity` and a compatible binary exists. pi does not suggest partial ports or ports you already installed. To switch, disable the npm package, install the suggested extension from Marketplace, and reload. pi never switches on its own.

### Authors and parity

The details on the Marketplace tab of `/extensions` show these lines when the index has them. `Author` and `Ported by` link to the GitHub profile when the index gives a handle. The other lines link to their web pages.

| Line | Meaning |
| --- | --- |
| `Author` | Who wrote the extension. For a port, who wrote the original. |
| `Ported by` | Who wrote the Rust port, when that is someone else |
| `Ported from` | The original package and the version that the port follows |
| `Inspired by` | A package that gave the extension ideas. The extension is not a port of it and has no parity with it. |
| `Repository` | The code of the released version |
| `Website` | A page about the extension |

`full parity` means that the port was checked against that version of the original. `partial parity` means that something differs or was not checked. The README of most ports lists the differences.

## Install an extension

```sh
pi install marketplace:todo
pi extensions install marketplace:todo
```

Both commands install the extension and add its source to `settings.json`. Restart pi or run `/reload` to load it.

To select a release, add its tag:

```sh
pi install marketplace:todo@v0.1.0
```

A source with a tag stays on that release. Install the source without a tag to return to the latest release.

Add `-l` to save the source in project settings. The project must be trusted. Marketplace package files and binaries stay in the agent directory.

## Update or remove an extension

```sh
pi update marketplace:todo
pi update --extensions
pi remove marketplace:todo
```

Updates select the latest release for sources without a tag. A plain `pi update` updates pi itself.

Removal deletes the generated package directory and the cached binaries that no installed marketplace package uses.

## Verification and storage

pi checks the Ed25519 signature over the exact index bytes, then the schema, protocol, minimum pi version, and platform.
Before it extracts an archive, pi checks its SHA-256 digest and byte count against the signed index.

Supported targets:

- macOS on arm64 and x86-64.
- Linux on arm64 and x86-64, with musl binaries.
- Windows on x86-64, with MSVC binaries.

The default agent directory is `~/.pi/agent`. Set `PI_CODING_AGENT_DIR` to use another directory.

| Path under the agent directory | Contents |
| --- | --- |
| `marketplace/packages/<name>/package.json` | The generated manifest, with a `pi.native` command and arguments, and the [shell commands](cli.md#commands-from-extensions) of the extension |
| `marketplace/bin/<tag>/<target>/` | Binaries shared by extensions from the same release |

The default index comes from releases of `yannelli/pi-rust-extensions` on GitHub.

To use another asset base URL, set `PI_MARKETPLACE_URL`. The public key and signature check stay the same. With this override, pi reads these indexes:

- `<base>/index.json` for the latest release.
- `<base>/<tag>/index.json` for a specific release.

The signature file is `index.json.sig` next to the index. Binary URLs come from the signed index.

With `PI_OFFLINE=1`, pi uses installed extensions without a download. Search and new installs need network access. In `/extensions`, the Marketplace tab shows `Marketplace unavailable:` with the error, and the Installed tab keeps working.
