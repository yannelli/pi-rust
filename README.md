<p align="center">
  <a href="https://github.com/yannelli/pi-rust">
    <img alt="pi-rust logo" src="docs/assets/pi-rust-logo.svg" width="128">
  </a>
</p>

# pi-rust

pi-rust is a drop-in Rust port of the [pi](https://github.com/earendil-works/pi) coding agent harness, built for 1:1 parity. "Upstream pi" means the original TypeScript pi.

- Drop-in replacement: the same `pi` command reads your `~/.pi/agent` setup. Session files, settings keys, config paths, and RPC and JSON events match upstream pi byte for byte, so both can share one setup.
- Extensions: your TypeScript extensions, skills, prompt templates, themes, and pi packages work unchanged. Extensions run on an embedded QuickJS engine with the Node built-in modules, so pi-rust needs no Node.js or other JavaScript runtime. To run them on Node 22 or later, set `extensionRuntime` to `"node"`.
- Parity: the major and minor version name the upstream pi release that pi-rust fully matches (see [Releases](#releases)). The [Parity workflow](docs/parity/README.md) compares pi-rust with upstream pi daily and updates the [parity report](https://github.com/yannelli/pi-rust/issues?q=label%3Aparity-report). [Differences from upstream pi](#differences-from-upstream-pi) lists each intended difference.

One binary contains:

- A streaming API for large language models (LLMs) from many providers.
- An agent loop that calls tools.
- The `pi` coding agent command-line interface (CLI).

Website and documentation: [pi-rust.com](https://pi-rust.com).

## Install

Linux, Android (Termux on arm64 or x86_64), and macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/yannelli/pi-rust/main/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/yannelli/pi-rust/main/install.ps1 | iex
```

Homebrew (macOS and Linux):

```sh
brew install yannelli/tap/pi
```

The script downloads the latest stable release, checks it against `SHA256SUMS`, and installs `pi`. [Install](crates/pi-coding-agent/docs/install.md) covers script options, manual install, and building from source.

## Quick start

```sh
# set an API key (ANTHROPIC_API_KEY, OPENAI_API_KEY, GEMINI_API_KEY, ...)
# or run /login
export ANTHROPIC_API_KEY=...

# interactive session in the current directory
pi

pi -p "Summarize src/main.rs"       # print mode: run once, print the answer
pi --mode json -p "List the TODOs"  # one JSON event per line
pi --mode rpc                       # JSON-RPC over stdio for other programs
pi -c                               # continue the latest session here
pi -r                               # pick a session to resume
pi --model openai/gpt-5.5 --thinking high
pi @notes.md @screenshot.png "What changed?"
cat error.log | pi -p "Explain this error"

# install a pi package (extensions, skills, themes)
pi install npm:<package>
```

`pi --help` lists all options. In interactive mode, type `/` to list the commands.

## Documentation

| Page | Contents |
| --- | --- |
| [Install](crates/pi-coding-agent/docs/install.md) | Script options, manual install, provenance check, update, and build from source |
| [Interactive commands](crates/pi-coding-agent/docs/commands.md) | `/diff`, `/context`, `/export`, `/init`, `/review`, `/undo`, `/retry`, and prompt history |
| [CLI commands and flags](crates/pi-coding-agent/docs/cli.md) | `pi completion`, `pi doctor`, `pi sessions`, `pi stats`, run limits, structured output, `pi extensions`, and commands from extensions |
| [Extension marketplace](crates/pi-coding-agent/docs/marketplace.md) | Find, install, update, and remove native Rust extensions |
| [Providers](crates/pi-coding-agent/docs/providers.md) | Wire protocols, logins, Cursor, Google Antigravity, `disabledProviders`, OpenRouter, and account model lists |
| [Status line](crates/pi-coding-agent/docs/status-line.md) | The `marketplace:statusline` extension and the move from the built-in status line |
| [Terminal](crates/pi-coding-agent/docs/terminal.md) | Themes, notifications, and the `marketplace:iterm2` extension |
| [ACP mode](crates/pi-coding-agent/docs/acp.md) | `pi --mode acp` for Zed and other editors |
| [ACP agents](crates/pi-coding-agent/docs/acp-providers.md) | Kiro CLI, Amp, and ACP registry agents as providers, `/acp`, and the `acpAgents` setting |
| [Benchmarks](docs/benchmarks/README.md) | Compare memory, CPU time and startup for pi-rust and Node pi with and without extensions |
| [Docs index](docs/INDEX.md) | Agent playbooks, parity, and the protocol notes of the subscription providers |

## Configuration

pi-rust reads the same files as upstream pi. To use a folder other than `~/.pi/agent`, set `PI_CODING_AGENT_DIR` or pass `--agent-dir <dir>`, which takes precedence.

| Path | Contents |
| --- | --- |
| `~/.pi/agent/auth.json` | API keys and OAuth logins from `/login` or `pi auth` |
| `~/.pi/agent/settings.json` | Settings. In a trusted project, `<project>/.pi/settings.json` overrides them. |
| `~/.pi/agent/appearance.json` | Logo pixels and colors, wordmark, and startup header switches (pi-rust only, see [Appearance](crates/pi-coding-agent/docs/terminal.md#appearance)). |
| `~/.pi/agent/models.json` | Custom providers and models |
| `~/.pi/agent/keybindings.json` | Key bindings |
| `~/.pi/agent/mcp.json`, `<project>/.pi/mcp.json` | MCP servers |
| `~/.pi/agent/{extensions,skills,prompts,themes}/` | Extensions, skills, prompt templates, and themes. `.pi/` in a project and `~/.agents/skills` also work. |
| `AGENTS.md`, `CLAUDE.md`, `SYSTEM.md`, `APPEND_SYSTEM.md` | Context files and system prompt overrides |
| `~/.pi/agent/sessions/` | Sessions as JSONL trees in the pi format |
| `~/.pi/agent/prompt-history.jsonl` | The prompts that you sent, for Up, Down, and Ctrl+R (pi-rust only) |

On first start, pi-rust moves files from older pi layouts as upstream pi does, for example `oauth.json` into `auth.json`.

### JSON schemas

For validation and completion in your editor, add `$schema` to a config file:

```json
{
  "$schema": "https://pi-rust.com/schemas/settings.schema.json"
}
```

| File | Schema |
| --- | --- |
| `settings.json` | `https://pi-rust.com/schemas/settings.schema.json` |
| `models.json` | `https://pi-rust.com/schemas/models.schema.json` |
| `keybindings.json` | `https://pi-rust.com/schemas/keybindings.schema.json` |
| `themes/*.json` | `https://pi-rust.com/schemas/theme.schema.json` |
| `appearance.json` | `https://pi-rust.com/schemas/appearance.schema.json` |
| `mcp.json` | `https://pi-rust.com/schemas/mcp.schema.json` |

The schemas list the pi-rust keys as well as the upstream ones. pi ignores `$schema`, so a file that points to `https://pi.dev/schemas/` still loads. The files are in [`crates/pi-coding-agent/schemas/`](crates/pi-coding-agent/schemas).

## Differences from upstream pi

pi-rust ports the upstream `pi` CLI and its libraries. These are the differences and SDK limits.

### Runtime

- Sessions, settings, and RPC can carry the thinking levels `ultra`, `ultracode`, and `persistent` (see Additions). Upstream pi does not read them. RPC [`get_available_models`](crates/pi-coding-agent/docs/rpc.md#thinking-levels) lists each model's supported levels in `thinkingLevels`.
- Tool search (`tool_search`, `api()`, `searchTools()`) splits Han and Thai text into single characters, where upstream uses ICU dictionary segmentation.
- If an extension adds a custom message after the reply, `pi -p` still prints the reply. Upstream pi prints nothing.
- On Windows, a path shortened to `~` keeps the separators it was written with, so `C:/Users/me/src` shows as `~/src`. Upstream pi shows `~\src`.
- On Windows, path comparisons ignore the case of ASCII letters only, so `ı` and `I` name different folders, as on NTFS. Upstream pi lowercases all of Unicode. When `trust.json` holds one folder in two spellings with different decisions, the denial wins. Keys that are relative or contain `..` never match.
- In print mode (`pi -p`), Ctrl+C stops the run as SIGTERM does: pi aborts the agent, disposes the runtime, and exits with code 130. Before any exit, pi waits up to 15 seconds for the server to cancel a background persistent response. Upstream pi exits on Ctrl+C at once.
- New Kimi Code OAuth logins use the global `.ai` endpoints.
  - For a mainland China login, set `KIMI_CODE_OAUTH_HOST=https://auth.kimi.com`.
  - A new login stores its OAuth and API endpoints for later refreshes. Older logins without this metadata keep their mainland endpoints.
  - `KIMI_CODE_OAUTH_HOST` and `KIMI_CODE_BASE_URL`, when set, override the saved endpoints. A custom model `baseUrl` in `models.json` stays in effect.
- Kimi and Moonshot tool requests infer omitted types from enums, constants, and unambiguous schema structure.
- QuickJS answers `localhost` and loopback reverse queries locally. It rejects `onion` and `invalid` names and their subdomains without contacting a DNS server. If the OS supplies no DNS servers, `getServers()` returns an empty list. Extensions can supply a server with `setServers()`. See [DNS behavior](docs/parity/GAPS.md#extension-runtime-pi-js).
- Extensions run on an embedded QuickJS engine without Node.js. All Node built-in modules load, including:
  - `zlib` with gzip, brotli, and zstd.
  - `async_hooks` with `AsyncLocalStorage`, and `v8` serialization.
  - The network modules `net`, `tls`, `dgram`, `dns`, `http`, `https`, and `http2`. On Windows, QuickJS uses the adapter metric alone if it cannot read the system route table.
  - `vm` contexts with timeouts, `worker_threads`, and `cluster`. They can send socket and server handles over inter-process communication (IPC).
  - `node:sqlite` on the bundled SQLite, `node:test` with TAP and spec output, and `repl` over any streams.
  - In-process `inspector` sessions, and `wasi` with a `WebAssembly` global on the wasmi interpreter.

  Unsupported APIs throw `ERR_PI_UNSUPPORTED`, for example rare `crypto` ciphers such as Camellia and structured cloning of a `CryptoKey`. `crates/pi-js/src/unsupported.rs` lists them all. Native npm addons cannot load on QuickJS. Packages that need one, such as pi-deltabox, @ff-labs/pi-fff, and @onkernel/browser-loop (`sharp`), run with `--extension-runtime auto` or `node`.

  Some supported APIs also differ from Node. For example, `pathToFileURL` uses the host platform even with the `windows` option, and only file-backed Blobs support bring-your-own-buffer readers. See [Extension runtime differences](docs/parity/GAPS.md#extension-runtime-pi-js).

  To run extensions on Node 22 or later, set `extensionRuntime` to `"node"` or `"auto"`, or use `--extension-runtime` or `PI_EXTENSION_RUNTIME`. On Node, native addons, `child_process.fork`, and V8-only modules work. If Node is missing, pi uses QuickJS. See [Node backend](docs/agents/node-compat.md#node-backend).
  The [extension package audit](docs/parity/extension-packages.md) compares the 70 most downloaded npm extension packages with upstream pi and lists the engine each one needs.
- QuickJS child processes need `--input-type` for ES modules or TypeScript passed through `--eval` or stdin. `fork()` drops inherited eval and print options to run the child file. See [Extension runtime](docs/parity/GAPS.md#extension-runtime-pi-js).
- QuickJS uses the ICU 78.2 list patterns from Node 22.22.2 for `Intl.ListFormat`. The Node backend uses the ICU data installed with Node.
- QuickJS is a vendored `rquickjs-sys` 0.14.0 with changes to `quickjs.c` for module loading and evaluation, `require()` of ES modules, CommonJS files that ES modules import, and V8's wording for runtime errors. See `[patch.crates-io]` in `Cargo.toml`.
- `VERSION` of `@earendil-works/pi-coding-agent` is the upstream pi version that pi-rust has parity with, so version checks written for upstream releases pass. `PI_RUST_VERSION` is the pi-rust release. Upstream has no such export.
- IPC handle retries use a pi-js-specific wrapper. Internal handle listeners receive an object with only `close()`. Cluster connections queued to a disconnected worker are not reclaimed. See [Extension runtime](docs/parity/GAPS.md#extension-runtime-pi-js).
- On non-Linux Unix, a concurrent child spawn can inherit an IPC socket before QuickJS marks it close-on-exec. Node closes inherited descriptors in its macOS `posix_spawn` path. See [Platform](docs/parity/GAPS.md#platform).
- In extensions, `ctx.sessionManager` reads return copies of entries, except `getEntries()` and `getBranch()` of the extension's own session. Upstream pi returns its own entry objects from all reads.
  - As in upstream pi, `getEntries()` and `getBranch()` of the extension's own session return the same entry objects on each call, and a message entry holds the message object that the `message_end` handlers received. The `context` of `turn_end` and `agent_before_settle` holds these objects too.
  - `getBranch()` follows the `parentId` that each entry had when it was read from the session. If an extension changes `parentId` on a returned entry, later paths in upstream pi follow the new value, but paths in pi-rust do not.
  - The other reads, such as `getEntry()` and `getLeafEntry()`, return new copies on each call. Changes to returned entries do not change the session.
- User packages can [supply extension factories before import](docs/extensions/loaders.md). Project packages cannot install loaders.
- Extensions such as `@bismawy/pi-arnative` can wrap `InteractiveMode.prototype.showPackageUpdateNotification` and `setExtensionWidget` when they load. These wrappers do not change the native UI.
- The `tui` object of extension component factories has `mode`, but not `layoutRoot`, the fullscreen layout tree that upstream keeps private. pi-rust has layout slots for extension components instead (see Additions).
- The extension SDK has gaps in child sessions, resource loading, and model runtimes.
  - A `DefaultResourceLoader` with extensions serves one child session for each `reload()`. Its factories run in the caller's extension host.
  - `SettingsManager` supports custom storage and queued writes, with limits on JSON values and live object references.
  - `createMcpExtension` starts the native MCP of pi-rust. It registers no `/mcp` command and does not take the callback options.

  See [Extension module exports](docs/parity/GAPS.md#extension-module-exports) for the remaining differences.
- `pi.registerProvider(provider)` with an upstream `Provider` object registers its models, auth, and stream. pi-rust reads the model list of the object at registration and after each `refreshModels` publish, not on every call, and calls only `streamSimple`. An object without `getModels()` registers as a provider config. See [Extension module exports](docs/parity/GAPS.md#extension-module-exports).
- The providers that extensions get from `@earendil-works/pi-ai/providers/all` stream, classify, generate images, and resolve auth in Rust. Their API key login asks for one key, including for Amazon Bedrock, Google Vertex AI, and Cloudflare. See [Extension module exports](docs/parity/GAPS.md#extension-module-exports).
- While the reload notice has focus, pi queues one more `/reload`. If you type only part of the command, pi restores it to an empty editor. Upstream pi ignores that input.
- When you quit interactive mode, pi waits at most 3 seconds for the running turn and the `session_shutdown` handlers. Upstream pi waits until they finish.
- An abort finishes in less than a second. Upstream pi waits for every tool and handler.
  - The running tools and the extension handlers of the run's last events share 400 ms. Slow handlers keep running without blocking.
  - RPC `abort` answers within 1.5 s.
  - A prompt sent while a run aborts starts after the run ends. Upstream pi rejects it.
  - Extension prompts that were waiting to start do not run. Upstream pi starts them.

  See [RPC mode](crates/pi-coding-agent/docs/rpc.md#abort).
- In RPC mode, extension dialogs wait until the client sends a command other than a `get_*` query. `get_commands` answers while a `session_start` handler waits for a dialog. Upstream pi sends dialogs at once and reads no input until its `session_start` handlers finish. See [RPC mode](crates/pi-coding-agent/docs/rpc.md#extension-dialogs).
- `grep` and `find` use the Rust `ignore` crate, so pi-rust downloads no `rg` or `fd`.
- The version check and `pi update --self` use the releases of this repository, from the `stable`, `nightly`, or `dev` [release channel](crates/pi-coding-agent/docs/install.md#release-channels).
- `pi --version`, `pi -v`, and ACP report the pi-rust version. Its major and minor version match the upstream release that pi-rust has parity with (see [Releases](#releases)), so a client that requires that upstream release or an older one accepts pi-rust. Set `PI_REPORT_UPSTREAM_VERSION=1` to report the upstream version. See [Version reporting](crates/pi-coding-agent/docs/acp.md#version-reporting) for Paseo and other clients.
- Newer models come from the catalog at `pi-rust.com` (`PI_CATALOG_URL` overrides it), which this repository generates with upstream's catalog generator at the upstream commit of the latest stable release. Upstream pi reads its catalog from `pi.dev`. See [Model catalog](docs/model-catalog.md).
- `/bug` offers Upload Report, Open GitHub Issue, and Export as Zip. Upload Report sends the report privately to `pi-rust.com` (`PI_BUG_REPORT_URL` overrides it). Open GitHub Issue writes the zip archive and opens a public prefilled issue form on `yannelli/pi-rust`; you submit it and attach the zip yourself. Upstream pi uploads the report to its Radius gateway (`radius.pi.dev`).
- Install telemetry is off until you turn it on with the `enableInstallTelemetry` setting or `PI_TELEMETRY=1`. When on, pi-rust sends the anonymous install and update ping (version and `User-Agent` only) to `pi-rust.com` (`PI_TELEMETRY_URL` overrides it). Upstream pi turns install telemetry on by default and pings `pi.dev`. Likewise, the extension SDK's `SettingsManager.getEnableInstallTelemetry()` returns `false` when the setting is not set. Upstream returns `true`.
- `/share` can upload the session's HTML export to your pi-rust.com account. Set `sessionShareDestination` to `"pi-rust"`. If you are not signed in, the share signs you in first with a device code. `/logout` signs you out. With `sessionShareViewer` set to `"pi-rust"`, gist links open on `pi-rust.com/session/` and `"auto"` uses the account first when you are signed in. By default both work as upstream pi: Radius or a gist, with gist links on `pi.dev`. `PI_SHARE_URL` replaces the `pi-rust.com` service origin. See [Settings](crates/pi-coding-agent/docs/settings.md#session-sharing).
- Shares on a pi-rust.com account can expire (`sessionShareExpiry`) and can be private to you (`sessionShareVisibility`). On pi-rust.com you can rename, download, and delete them, and see their view counts. Upstream pi has no such options.
- The first interactive `/share` asks where it sends sessions: pi.dev, as upstream pi does (Radius, or gists viewed on pi.dev), or a pi-rust.com account. pi.dev is the default, and nothing asks at startup. Upstream pi has no such question. See [Session sharing](crates/pi-coding-agent/docs/settings.md#session-sharing).
- Configuration schemas are published at `https://pi-rust.com/schemas/` with the pi-rust keys, and the built-in themes point to them. Upstream pi publishes its schemas at `https://pi.dev/schemas/`. pi-rust also has schemas for `appearance.json` and `mcp.json`. See [JSON schemas](#json-schemas).
- The `providerIdentity` setting chooses how model provider requests identify pi-rust. With `"pi"` (the default), the `User-Agent` is `pi/<version>` with the upstream pi version that pi-rust has parity with, and attribution headers name pi and `pi.dev`. With `"pi-rust"`, the `User-Agent` is `pi-rust/<pi-rust version>`, and attribution headers name pi-rust and `pi-rust.com`. Attribution headers are sent only while install telemetry is on. Upstream pi always reports its own version. See [Settings](crates/pi-coding-agent/docs/settings.md#provider-identity).
- The editor's completion list, including in an extension editor, differs from upstream pi:
  - An open or loading list stays when its commands or models change or when an extension replaces the editor, for example at the end of startup. Upstream pi closes it.
  - The list follows every edit and cursor move, including spaces, deleted words and lines, yank, and undo. Upstream pi asks again only after letters, Backspace, Delete, and the arrow keys.
  - Tab on a command name lists the arguments of the command, and an argument that takes a value lists the values. Upstream pi closes the list.
  - The argument list starts without a chosen row, so Enter runs `/model ` as typed. Tab takes the first row, and Up and Down choose one. In upstream pi, Enter takes the first row.
  - Enter runs a command with an argument typed in full. In upstream pi, the first Enter only closes the list.
  - An aborted completion request delays the next one by at most 250 ms. In upstream pi, a request that fails or never ends stops completions.
  - Tab after a command name and a space, such as `/model `, lists the arguments of the command, then files. Upstream pi lists files only, and only after more text.
- Word movement in Chinese, Japanese, Korean (CJK), and Thai text uses ICU4X dictionaries, so some word boundaries differ from `Intl.Segmenter` in Node.
- `pi-env` looks for remote daemons in a `pi-env-daemons` folder next to the `pi` program. Each release has a `pi-env-daemons-<tag>.tar.gz` archive with the daemons for Linux, Android (Termux), macOS, and Windows on x86-64 and arm64. Extract it in the folder that contains `pi`.
- For staged remote writes over 512 KiB, `pi-env` checks for cancellation again before sending `commit`. If it sees a cancellation then, it leaves the file unchanged. Upstream pi checks only before sending each chunk.
- pi-rust does not port Chord v2, upstream's framework for apps that run across servers, workers, and browsers. The `pi` CLI does not use it. The pi-rust version number does not cover it, or the parts of upstream `pi-durable` that need it: `StoreStorage` and `registryReader`.
- `pi experimental` and its commands `server`, `client`, `durable`, and `vacation` need `PI_EXPERIMENTAL=1`, as in upstream pi. `server` and `client` use Unix sockets. On Windows, they exit with an error that they need Unix. Upstream pi also has no Windows transport.
- When a local shell command exits, pi-durable stops waiting for output as upstream does: 100 ms after the exit, or 100 ms after the last chunk that follows the exit. Then:
  - It delivers the queued chunks and any chunk that the readers finish reading before they observe the stop signal.
  - On Unix, it also takes at most 64 KiB more per stream, if that data is readable without waiting.
  - On Windows, it starts no further read.

  See [Platform](docs/parity/GAPS.md#platform).
- When you clear the message queue, pi removes only your queued messages. Upstream pi drops queued extension messages with the queue.
  - Esc while the agent works, the dequeue key, and the RPC `clear_queue` command clear the queue.
  - Queued extension messages, such as subagent or background task results, stay queued.
  - When a run is aborted, queued extension messages join the conversation without starting a turn, so the agent sees them with your next prompt.
  - A message that an extension sends with `triggerTurn` while the run is ending continues that run. Upstream pi leaves that message queued until the next prompt.
- In a linked git worktree, pi reads the project files that the worktree lacks from the main checkout. Upstream pi reads only the worktree.
  - Files: `.pi/settings.json`, `.pi/mcp.json`, `.pi/SYSTEM.md`, and `.pi/APPEND_SYSTEM.md`.
  - Folders: `.pi/skills`, `.pi/prompts`, `.pi/extensions`, and `.pi/themes`.
  - The worktree's own copy wins.
  - Project packages and relative entries resolve from the folder of the settings file that applies.
  - A trust decision for the main checkout covers its worktrees, unless the worktree folder has its own.

  See [Settings](crates/pi-coding-agent/docs/settings.md#git-worktrees).
- Extension and login `select` menus show at most 10 options, with a `(n/total)` counter, so the selected option stays visible. Short terminals show fewer options. Upstream pi shows all options.
- An MCP server name in `mcp.json` or `pi.registerMcpServer` can have any characters except control characters and spaces at either end, for example `"Google Drive"` from a Claude Code plugin. In tool names and the server namespace, each character other than an ASCII letter, an ASCII digit, or `_` changes to one `_` for each UTF-16 unit (`😀` gives `__`), so `Google Drive` gives `mcp__Google_Drive`. pi rejects a server whose name gives the same namespace as an earlier server. `/mcp login`, `/mcp logout`, and `/mcp reconnect` use the rest of the line as the server name. Upstream pi accepts only letters, digits, `_`, and `-` in server names.

### Additions

| Addition | Upstream pi | Docs |
| --- | --- | --- |
| The slash commands `/diff`, `/init`, `/review`, `/context`, `/undo`, and `/retry` | Has none of them. Shows context use only in the footer. | [Interactive commands](crates/pi-coding-agent/docs/commands.md) |
| `/clear` clears the chat on the screen and keeps the session and the model context. An extension's `/clear` replaces it. | No built-in `/clear` | [/clear](crates/pi-coding-agent/docs/commands.md#clear) |
| Markdown export: `/export notes.md` and `pi --export session.jsonl notes.md` | Exports only HTML and JSONL | [Export](crates/pi-coding-agent/docs/commands.md#export) |
| Prompt history across sessions, with the Ctrl+R search and the `promptHistory` settings | Keeps prompt history only while the process runs | [Prompt history](crates/pi-coding-agent/docs/commands.md#prompt-history) |
| Alt+Down (Alt+S on Windows, `app.message.sendNow`) sends the queued follow-ups after the current turn. It moves them to the steering queue. | Can only edit the queue or abort the turn | [Interactive commands](crates/pi-coding-agent/docs/commands.md) |
| Ctrl+Enter (`app.message.interrupt`) stops the agent, also during a long tool call, and sends the queued messages and the editor text as one prompt | Needs Esc, which moves the queue to the editor, and then Enter | [Interactive commands](crates/pi-coding-agent/docs/commands.md) |
| Esc clears the input draft when the agent is idle. Undo restores the draft. | | |
| Submitted slash commands join prompts and shell commands in the Up and Down history | | |
| Thinking modes after `max`: `ultra` (Codex Ultra), `ultracode` (Claude Code ultracode), and `persistent` (GPT-6.3 Astra persistent reasoning, with background streams that resume after a dropped connection and cancel on abort) | Thinking levels stop at `max` | [Thinking modes](crates/pi-coding-agent/docs/providers.md#thinking-modes-pi-rust-extension) |
| `pi completion` and `pi doctor` | Has neither command | [CLI](crates/pi-coding-agent/docs/cli.md) |
| Installed packages add shell commands and flags with `pi.cli` in `package.json` | Reads such a word as a prompt and rejects such a flag, unless an extension registers it | [Commands from extensions](crates/pi-coding-agent/docs/cli.md#commands-from-extensions) |
| `ctx.shutdown({ then })` starts another program on the terminal after pi quits | `ctx.shutdown()` only quits | [Handing over the terminal](docs/extensions/native-protocol.md#handing-over-the-terminal) |
| `pi.registerShortcut` takes `when: "emptyEditor"`: the editor keeps the key while it has text | A shortcut always takes its key | [Native extension protocol](docs/extensions/native-protocol.md#initialize-host-to-extension) |
| `pi sessions` and `pi stats` | Lists and deletes sessions only in its session picker (`pi -r` and `/resume`). Shows usage only for the current session (`/session`). | [Sessions](crates/pi-coding-agent/docs/cli.md#sessions) |
| `pi extensions` lists, installs, removes, enables, and disables extensions through the package and resource settings | | [Extensions](crates/pi-coding-agent/docs/cli.md#extensions) |
| `marketplace:` package sources, `pi extensions search`, and `pi extensions info`, which use signed indexes and checksummed native binaries | Has no Rust extension marketplace | [Marketplace](crates/pi-coding-agent/docs/marketplace.md) |
| `pi install git:<repo>` builds Rust extensions with `cargo` | Runs only `npm install` in a git package | [Install from git](docs/extensions/native-protocol.md#install-from-git) |
| `/experimental` lists settings for alpha, beta, and experimental features separately from `/settings` | Has no `/experimental` command | [/experimental](crates/pi-coding-agent/docs/commands.md#experimental) |
| The `/extensions` browser searches, installs, updates, removes, enables, and disables extensions, then offers a reload | Has no `/extensions` command | [/extensions](crates/pi-coding-agent/docs/commands.md#extensions) |
| Run limits (`--max-turns`, `--max-cost`) and structured output (`--output-schema`, `--output-retries`) | | [Run limits](crates/pi-coding-agent/docs/cli.md#run-limits) |
| `pi --mode acp`, with several sessions per connection and the client's stdio and HTTP MCP servers | Needs the separate pi-acp adapter. pi-acp accepts no HTTP MCP servers, keeps one session per connection, rejects a prompt while pi runs on its own, and ends failed turns with `end_turn`. | [ACP mode](crates/pi-coding-agent/docs/acp.md) |
| RPC and ACP modes run `/usage`, `/context`, `/extensions`, `/fast`, and `/reload` without a model call. RPC mode also runs `/session`, `/changelog`, `/export`, and `/name`. | Sends these prompts to the model in RPC mode | [RPC mode](crates/pi-coding-agent/docs/rpc.md) |
| Account model lists for OpenAI Codex, Anthropic, GitHub Copilot, OpenAI, xAI, Google, and Cursor | Limits only OpenRouter | [Account model lists](crates/pi-coding-agent/docs/providers.md#account-model-lists) |
| Claude Mythos 5.2 (`claude-mythos-5-2`) is in the `anthropic` catalog with the settings and prices of Claude Fable 5.2. pi removes it for an account whose model list does not name it. | Has no Mythos 5.2 model | [Account model lists](crates/pi-coding-agent/docs/providers.md#account-model-lists) |
| `/usage`, `pi usage`, and the native extension method `usage.get` show the subscription limits of the Claude, ChatGPT (Codex), Cursor, SuperGrok (`xai`, with Grok Build), and Google Antigravity logins | Has no usage report | [Subscription usage limits](docs/providers/usage.md) |
| Fast mode: `⚡ FAST` in the footer, `/fast status`, `/fast`, `--fast`, the `fastMode` setting, the ACP `speed` selector, and RPC `set_fast_mode` | Has no fast mode | [Fast mode](crates/pi-coding-agent/docs/providers.md#fast-mode-pi-rust-extension) |
| The subscription providers `cursor` and `google-antigravity` | Has none of them | [Subscription providers](crates/pi-coding-agent/docs/providers.md#cursor-and-google-antigravity-pi-rust-extension) |
| ACP agents as providers: Kiro CLI (V3), Amp, and the agents of the ACP registry run over stdio with their own tools. `/acp` manages them and opens remote history. Compatible agents accept system instructions and explicitly shared pi tools. `/acp auto-approve on` approves tool requests for one agent in the current session. | Has no ACP client | [ACP agents](crates/pi-coding-agent/docs/acp-providers.md) |
| The global `disabledProviders` setting hides providers from model selection and keeps their credentials. The TUI `/settings` menu has a **Disabled providers** list. | | [Disable providers](crates/pi-coding-agent/docs/providers.md#disable-providers) |
| The global `rememberLastModel` setting (on by default) saves each model you switch to as the default | Saves the default model only with the selector's set-as-default key | [Remember the last model](crates/pi-coding-agent/docs/providers.md#remember-the-last-model-pi-rust-extension) |
| `/settings` items for the `retry.*` and `retry.provider.*` values | Sets these values only in `settings.json` | [Retry settings](crates/pi-coding-agent/docs/providers.md#retry-settings) |
| `listOverflow` and **List overflow** in `/settings`: truncate, wrap, or scroll long list rows; `PI_REDUCED_MOTION=1` disables scrolling | Truncates list rows | [List overflow](crates/pi-coding-agent/docs/settings.md#list-overflow) |
| A terminal notification when a run takes 10 seconds or more | Has this only as the example extension `notify.ts` | [Notifications](crates/pi-coding-agent/docs/terminal.md#notifications) |
| The status line and `/statusline`, as the `marketplace:statusline` extension | Changes the footer only through extensions | [Status line](crates/pi-coding-agent/docs/status-line.md) |
| More harness themes | | [Themes](crates/pi-coding-agent/docs/terminal.md#themes) |
| `appearance.json` sets logo pixels and colors, the wordmark, and startup header switches | Keeps these values in the compiled source | [Appearance](crates/pi-coding-agent/docs/terminal.md#appearance) |
| Mermaid `gantt` charts and `gitGraph` diagrams render as terminal art. Git graphs are always drawn top to bottom (`BT` flips them). | Shows these diagrams as source | |
| The iTerm2 integration and `/terminal-setup`, as the `marketplace:iterm2` extension | | [iTerm2 integration](crates/pi-coding-agent/docs/terminal.md#iterm2-integration) |
| `ctx.ui.writeTerminal(data, { tmuxPassthrough })` writes raw bytes to the terminal | Has no such call | |
| `ctx.ui.custom(factory, { signal })` takes an abort signal like the other dialogs. An aborted signal shows nothing, and an abort closes the shown component. The call then resolves with `undefined`. | Has no `signal` option for `custom` | [#489](https://github.com/yannelli/pi-rust/issues/489) |
| Footer data of `ctx.ui.setFooter` also has `getSessionStats()` for token counts, context, billing, routing, the login of the latest request, and Fast Mode, plus `getRunState()` (`idle`, `working`, `blocked`, `done`, or `error`) | Has neither | [Footer data](docs/extensions/native-protocol.md#footer-data) |
| Native extensions: a package lists programs in `package.json` `pi.native`, and pi runs each one as an extension over a JSON-RPC protocol on stdio | Loads only TypeScript and JavaScript extensions | [Native extension protocol](docs/extensions/native-protocol.md) |
| Extensions call tools of the session's MCP servers outside a tool call, for example from a hook: `pi.callMcpTool(server, tool, args)` and the native method `mcp.callTool` | Has no MCP tool calls for extensions | [mcp.callTool](docs/extensions/native-protocol.md#mcp) |
| Extension events for hook runners: `instructions_loaded`, `prompt_expansion`, `notification`, `tool_call_blocked`, `cwd_changed`, and `before_provider_auth`. `session_start` handlers can call `ctx.switchSession()`. | Has none of these events. Only command contexts have `switchSession`. | [pi-rust events](docs/extensions/native-protocol.md#pi-rust-events) |
| After compaction, pi carries original user text alongside the summary and recent turns, including when an extension writes the summary. | Relies on the summary for earlier requests | [Compaction](docs/extensions/native-protocol.md#compaction) |
| A `session_before_compact` result can set `customInstructions` for that compaction. The text replaces the instructions of the event, so a handler that keeps them adds its text to `event.customInstructions`. | Reads only `cancel` and `compaction` | [Events](docs/extensions/native-protocol.md#events) |
| Native extensions draw the rows of tools without renderers, such as the built-in tools (`toolRenderers`). They can also animate a spinner inside drawn rows, refresh rows on a timer, read the TUI theme, and set the working indicator. | | [Renderers](docs/extensions/native-protocol.md#renderers) |
| `ctx.ui.setChatStyle` (`ui.setChatStyle`) puts prefixes before user and assistant messages, collapses finished thinking, and rounds the editor. It also sets the editor border color and the prompt layout (`frame`, `caret`, or `harbor`). | | [Chat style](docs/extensions/native-protocol.md#ui) |
| An expanded tool row can show an extension's view of the result (`pi.registerToolResultExpander`, native `toolResultExpander`), for example the full text behind a shortened result | Has no expander for other tools' results | [Renderers](docs/extensions/native-protocol.md#renderers) |
| Native extensions write their own top-level settings key in the global or a trusted project `settings.json` with `settings.set`. pi refuses its own setting keys. | Extensions have no settings write | [settings.set](docs/extensions/native-protocol.md#settings) |
| `pi.registerProvider` takes `oauth: { builtin: "<provider id>", name? }`: the provider logs in and refreshes with a login flow of pi, and stores the credential under its own id | Reuses a flow only through an imported OAuth object | [provider.register](docs/extensions/native-protocol.md#providers) |
| Extension widgets above and below the editor share a budget of a third of the terminal rows. Over the budget, each widget shows its first line. | Caps only text widgets, at 10 lines each | [/widgets](crates/pi-coding-agent/docs/commands.md#widgets) |
| MCP servers with `"lifecycle": "lazy"` in `mcp.json` connect on first use. A saved tool list makes their tools known before they connect. | Connects every enabled server when the session starts | [MCP server lifecycle](crates/pi-coding-agent/docs/mcp.md) |
| MCP elicitation: servers can ask the user for form data or to open a URL. The extension events `mcp_elicitation` and `mcp_elicitation_result` can answer a request or change the user's answer. | Has no MCP elicitation | [MCP elicitation events](docs/extensions/native-protocol.md#mcp-elicitation-events) |
| The extension event `message_display` replaces the text of an assistant message on the screen in the TUI. The session and the model context keep the original text. | Has no display-only event. `registerMarkdownTransformer` changes the Markdown at each render. | [Events](docs/extensions/native-protocol.md#events) |
| Deferred context: the `contextExposure` setting and the skill frontmatter `exposure: deferred` keep skills and extension context entries, such as agent configs, out of the system prompt. `tool_search` finds them. | Lists every skill in the system prompt. Only tools can be deferred. | [Deferred context](crates/pi-coding-agent/docs/deferred-context.md) |
| Fullscreen layout slots ([#320](https://github.com/yannelli/pi-rust/issues/320)): `ctx.ui.setSidePanel(factory, { width })` places an extension component to the right of the transcript and `ctx.ui.setBottomBar(factory)` one below the dock, in fullscreen mode. The panel is drawn at `width` columns, or 30% of the terminal without it, so a panel that fills its width leaves the transcript the rest of the row. `null` or `undefined` clears a slot. | Keeps `tui.layoutRoot` private, so an extension cannot place components beside the chat | [#320](https://github.com/yannelli/pi-rust/issues/320) |
| A choice of extension engine: the `extensionRuntime` setting, `--extension-runtime`, and `PI_EXTENSION_RUNTIME` (`quickjs`, `node`, or `auto`) | Always runs extensions on Node | [Extension runtime](crates/pi-coding-agent/docs/cli.md#extension-runtime) |
| Release channels: the `releaseChannel` setting and `PI_RELEASE_CHANNEL` (`stable`, `nightly`, or `dev`) choose the releases pi updates to | Updates only to the latest release | [Release channels](crates/pi-coding-agent/docs/install.md#release-channels) |

### Bug fixes that are open upstream

The numbers are upstream issue numbers.

- If you remove a tool from the first tool list, later Anthropic requests do not fail (upstream issue 11376).
- On Bedrock, `strict: "prefer"` tools change to non-strict when the strict tools have more than 16 optional parameters (11416).
- `modelOverrides` in `models.json` also apply to classifier and image models: `name`, `input`, `inputLimits`, and `cost`. For classifiers, `contextWindow` and `compat` also apply (11223).
- The editor removes escape sequences from pasted text. If the end marker of a paste does not arrive, the paste ends after 10 seconds without input or at 16 MiB. Then Ctrl+C works again (11383).
- MCP HTTP replies that are plain JSON obey `maxMessageBytes` (11335).
- A code mode script can declare its own top-level `tools` or `console` (11226).
- Branch summaries from `/tree` use the selected thinking level (11444). If you resume a session after `/tree`, pi restores the thinking level that you used last (11451).
- pi removes mouse reports and other escape sequences with private parameters, such as `ESC[<35;59;1M`, from tool output (11377).
- In `pi -p`, a prompt that an extension command sends with `sendUserMessage` runs before pi exits (11238).
- An unpinned `-e npm:` package updates when npm has a newer version (11375).
- `pi.exec` keeps a maximum of 16 MiB of output from a command. It stops the command when the output gets to that limit (11360).
- `pi-env` watches a directory again after the kernel drops the watch and the directory keeps its inode (11342).

## Crates

| Crate | Contents |
| --- | --- |
| [`pi-ai`](crates/pi-ai) | Message types (JSON-compatible with pi), streaming events, providers, OAuth, the model registry, and catalogs |
| [`pi-agent`](crates/pi-agent) | The agent loop, tool argument validation, and the stateful `Agent` |
| [`pi-tui`](crates/pi-tui) | The terminal UI library: differential rendering, editor, markdown, images, and components |
| [`pi-mcp`](crates/pi-mcp) | The MCP client (stdio and HTTP, OAuth) and server manager |
| [`pi-codemode`](crates/pi-codemode) | Codemode: a sandboxed JavaScript runtime in which the model writes scripts that call tools |
| [`pi-js`](crates/pi-js) | Embedded QuickJS with Node-style modules and TypeScript, for pi extensions |
| [`pi-coding-agent`](crates/pi-coding-agent) | Tools, sessions, compaction, resources, extensions, the interactive TUI, the print, JSON, RPC, and ACP modes, and the `pi` CLI |
| [`pi-chord`](crates/pi-chord) | Chord: an application composition runtime for services, replicated state, RPC, and plugins |
| [`pi-telemetry`](crates/pi-telemetry) | Vendor-neutral telemetry contracts and typed schema utilities |
| [`pi-schema`](crates/pi-schema) | TypeBox-compatible JSON Schema checks, defaults, and value cleanup, and the tool argument coercion and errors of upstream pi-schema, for pi-ai, pi-agent, and pi-chord |
| [`pi-embedded`](crates/pi-embedded) | In-process pi sessions for native and Rust applications, with a C ABI (`include/pi_embedded.h`) |
| [`pi-protocol`](crates/pi-protocol), [`pi-client`](crates/pi-client), [`pi-server`](crates/pi-server) | The CBOR wire protocol, its client, and its server over Unix sockets |
| [`pi-durable`](crates/pi-durable) | Pi Durable: durable sessions on memory, SQLite, or JSONL storage, the harness, and its coding tools |
| [`pi-env`](crates/pi-env), [`pi-env-daemon`](crates/pi-env-daemon) | Remote execution environments for Pi Durable over SSH, and the `pi-env` daemon that runs on the remote machine |
| [`pi-evals`](crates/pi-evals) | Behavioral evals for the coding agent: host evals and a documentation-lift comparison in Docker (not published) |

## Development

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The tests use the `faux` provider and local mock HTTP servers, with no API keys or network access.

## Releases

pi-rust's major and minor version are those of the upstream release that pi-rust has full parity with: `syncedVersion` in [`docs/parity/upstream.json`](docs/parity/upstream.json). The patch version counts pi-rust releases and is never lower than upstream's. While `syncedVersion` is 1.4.0, releases are 1.4.0, 1.4.1, 1.4.2, and so on. When it moves to 1.5.0, the next release is 1.5.0. Releases before 1.4.0 used pi-rust's own 0.x versions.

There are three [release channels](crates/pi-coding-agent/docs/install.md#release-channels):

| Channel | Version | Published |
| --- | --- | --- |
| `stable` | `1.4.3` | When a maintainer runs the Release workflow |
| `dev` | `1.4.3+dev.7`, tag `v1.4.3-dev.7`: 7 commits after 1.4.3 | After CI passes on `main`, if a releasable commit landed |
| `nightly` | The version of its `dev` build | Every day at 06:23 UTC, from the newest `dev` build |

Commit messages decide whether a commit is releasable, following [Conventional Commits](https://www.conventionalcommits.org/):

| Commit | Releasable |
| --- | --- |
| `feat:`, `fix:`, `perf:`, `revert:` | yes |
| `feat!:`, `fix!:`, or a `BREAKING CHANGE:` footer | yes, listed under Breaking Changes |
| `docs:`, `chore:`, `ci:`, `test:`, `refactor:`, `style:`, `build:` | no |

A `Thanks: @user` line in a commit message credits that GitHub user in the release notes.

A stable release increases the patch version, adds a section to `CHANGELOG.md`, and tags the commit on `main`. `dev` builds change no file on `main`. See the [release guide](docs/agents/release.md).

```sh
cargo xtask plan                 # next stable version and release decision
cargo xtask plan --channel dev   # next dev build and release decision
cargo xtask notes 1.4.0          # print release notes
```

## License

MIT. pi-rust is based on [pi](https://github.com/earendil-works/pi) by Mario Zechner. See [LICENSE](LICENSE).

These parts come from other projects. Each release archive includes their license notices.

| Part | Source | License file |
| --- | --- | --- |
| ACP mode | [pi-acp](https://github.com/svkozak/pi-acp) by Sergii Kozak | [`LICENSE-pi-acp`](crates/pi-coding-agent/src/acp/LICENSE-pi-acp) |
| ACP wire types | [Agent Client Protocol schema](https://github.com/agentclientprotocol/agent-client-protocol) 0.13.7 | [`LICENSE-agent-client-protocol-schema`](crates/pi-coding-agent/src/acp/schema/LICENSE-agent-client-protocol-schema) |
| Terminal mode and size handling | [crossterm](https://github.com/crossterm-rs/crossterm) 0.29.0 | [`LICENSE-crossterm`](crates/pi-tui/src/process_terminal/LICENSE-crossterm) |
| Some JavaScript modules of the extension runtime | [Node.js](https://github.com/nodejs/node) | [`LICENSE-node`](crates/pi-js/src/js/LICENSE-node) |
| JSON syntax diagnostics in the extension runtime | [V8](https://github.com/nodejs/node/tree/v22.12.0/deps/v8) | [`LICENSE-v8`](crates/pi-js/src/js/LICENSE-v8) |
| MCP OAuth code, ported from upstream pi | [MCP TypeScript SDK](https://github.com/modelcontextprotocol/typescript-sdk) | [`LICENSE-mcp-typescript-sdk`](crates/pi-mcp/src/oauth/LICENSE-mcp-typescript-sdk) |
| Warning colors of `loadProjectContextFiles` in the extension SDK | [chalk](https://github.com/chalk/chalk) 6.0.0 by Sindre Sorhus | [`LICENSE-chalk`](crates/pi-coding-agent/src/extensions/js/LICENSE-chalk) |
| Settings JSON error messages | [V8](https://github.com/v8/v8), BSD 3-Clause | [`LICENSE-v8-settings`](crates/pi-coding-agent/src/settings/LICENSE-v8) |
| Edit diffs and the word highlights of the diff view | [jsdiff](https://github.com/kpdecker/jsdiff) 8.0.4 by Kevin Decker, BSD 3-Clause | [`LICENSE-jsdiff`](crates/pi-durable/src/diff/LICENSE-jsdiff) |
| File locks and exit cleanup for `ProjectTrustStore` | [proper-lockfile](https://github.com/moxystudio/node-proper-lockfile) 4.1.2 and [signal-exit](https://github.com/tapjs/signal-exit) 3.0.7 | [`LICENSE-proper-lockfile`](crates/pi-coding-agent/src/extensions/js/LICENSE-proper-lockfile), [`LICENSE-signal-exit`](crates/pi-coding-agent/src/extensions/js/LICENSE-signal-exit) |

The release archives also include `THIRD-PARTY-LICENSES.md` with the licenses of the third-party Rust crates in the binaries. The Release build workflow writes it with [cargo-about](https://github.com/EmbarkStudios/cargo-about) from `about.toml` and `about.hbs`.
