# CLI commands and flags

`pi --help` lists all options. This page covers session working directories and what pi-rust adds: `pi completion`, `pi doctor`, `pi sessions`, `pi stats`, `pi usage`, `pi extensions`, commands from extensions, run limits, and structured output.

pi-rust also adds `--fast`, which turns on fast mode for one run. See [Fast mode](providers.md#fast-mode-pi-rust-extension).

## Shell completion

`pi completion bash|zsh|fish|powershell` prints a completion script for options, subcommands, and file paths. For `--model` and `--provider`, the script asks pi for the models of the built-in catalog and `models.json`.

`pi completion --help` shows how to install each script. Examples:

```sh
echo 'eval "$(pi completion bash)"' >> ~/.bashrc
pi completion fish > ~/.config/fish/completions/pi.fish
```

## pi doctor

`pi doctor` prints a short report:

- The version and the target.
- The installation method, path, and release channel.
- Other `pi` programs that come earlier on `PATH`, for example the npm pi.
- Errors in `settings.json`, `models.json`, `auth.json`, and `mcp.json`.
- The providers that have credentials, with their names and sources but not the secrets.
- The Model Context Protocol (MCP) servers, with `not found` for a missing command.
- The features that the terminal supports.

`pi doctor --json` prints the report as JSON. `pi doctor` uses no network and starts no MCP servers. It exits with code 1 when it finds a problem.

## Session working directories

A session records the working directory where it was created. Tools, `@path` references, project configuration, and context files use that directory, even when you open the session from another one.

| Entry point | Working directory |
| --- | --- |
| `--continue`, `-c` | The current directory. Continues its most recent session. |
| `--resume`, `-r`, or `/resume` | The selected session's saved working directory. |
| `--session <path\|id>` | The session's saved working directory. Accepts a file path or full or partial ID. |
| `/import` | The imported JSONL session's saved working directory. Also preserves its ID. |
| `--session-id <id>` | The current directory. Opens its session with this exact ID, or creates one. |
| `--fork <path\|id>` | The current directory, in a new session. Accepts a file path or full or partial ID. |
| A `--session` ID found in another directory, when you choose to fork it | The current directory, in a new session. |

If the saved directory no longer exists, interactive mode asks whether to use the current directory for that run. The saved session header does not change. Other modes return an error.

## Sessions

`pi sessions` lists the saved sessions of the current project, newest first. Each row shows a short ID, the last activity, the number of messages, the cost, and the name or the first prompt.

| Option | Effect |
| --- | --- |
| `--all` | List the sessions of all projects. |
| `--limit <n>` | Show the newest n sessions. |
| `--json` | Print an array. |

To delete sessions:

- `pi sessions rm <id-prefix|path>...` deletes sessions by ID prefix or file path. If a prefix matches more than one session, it deletes nothing and lists the matches.
- `pi sessions prune --older-than 30d` deletes sessions with no activity for that long. Units are `s`, `m`, `h`, `d`, and `w`. It prints the bytes it frees. `--dry-run` lists the sessions it would delete and deletes nothing.

On a terminal, both commands ask before deleting. Elsewhere they need `--yes`.

## MCP sign-in commands

`pi mcp login <server> [-l] [--timeout <seconds>]` signs in to a configured OAuth server. The timeout covers the whole sign-in and defaults to 300 seconds. `pi mcp logout <server> [-l]` deletes its saved OAuth credentials.

With `-l` or `--local`, the server must come from the trusted project's `.pi/mcp.json`; a server that only the global config defines is rejected. Without it, both commands use the configured server from either scope. For a misspelled server name, the error suggests a close match when one exists.

Without `oauth.clientId`, sign-in uses pi's Client ID Metadata Document on pi.dev when the authorization server supports it for public clients, and registers a client dynamically otherwise. A client registered before stays in use while its redirect URI matches, until you sign out. `oauth.clientRegistration` picks the method: `auto` (default), `cimd` to always use the document (sign-in fails without support), or `dcr` to always register. With `oauth.clientName` or a `callbackUrl` other than `/callback` on `localhost` or `127.0.0.1`, `auto` registers. If the authorization page reports an invalid client, set `dcr`. `pi mcp add <server> --url <url> --oauth-client-registration <mode>` sets it when adding a server.

`pi mcp add <server> --lifecycle lazy ...` adds a server that connects on first use. See [MCP server lifecycle](mcp.md).

## Usage stats

`pi stats` totals the sessions of the current project, or of all projects with `--all`:

- The number of sessions, prompts, and assistant turns.
- The input tokens, output tokens, cache tokens, and cost.
- The totals for each model and provider, and for each day of the last 14 days.

`--since 7d` counts only activity within that time. `--json` prints the report as JSON.

`pi stats` and `pi sessions list` only read session files. No session command uses the network. All session commands obey `--session-dir`, `PI_CODING_AGENT_SESSION_DIR`, and the `sessionDir` setting.

```sh
pi sessions --all --limit 10
pi sessions prune --older-than 30d --dry-run
pi stats --since 7d
```

## Subscription limits

`pi usage` shows the limits of the subscription logins:

- Claude and ChatGPT (Codex): the 5-hour and weekly windows.
- Cursor: the billing cycle.
- The `xai` login: the weekly SuperGrok credits and Grok Build use.
- Google Antigravity: the quota.

For each window, it shows the used percentage and the time to the reset.

- `pi usage <provider>` shows one provider.
- `--json` prints `{ "providers": [...] }` in the shape of the native extension method `usage.get`.
- The exit code is 1 when every provider has an error.

```sh
pi usage
pi usage anthropic --json
```

[Subscription usage limits](../../../docs/providers/usage.md) lists the endpoints.

## Run limits

| Flag | Effect |
| --- | --- |
| `--max-turns <n>` | Stops a run after n assistant responses to one prompt. Tool results do not count. The count starts at zero for each prompt. |
| `--max-cost <usd>` | Stops the run when the total cost of the session reaches the limit. This total is the same as the cost in the footer. After this limit stops a run, a new prompt does not start a run. |

Both limits apply in all modes, for the current process only. A limit stops the run as Esc does, after the tool results of the last turn, so the session file stays valid and `pi -c` can continue it. A run that ends by itself on its last turn under the limit ends normally.

```sh
pi -p --max-turns 20 --max-cost 0.50 "Fix the failing tests"
# The exit code is 3 when a limit stopped the run.
echo $?
```

When a limit stops a run in print mode or `--mode json`, pi:

1. Writes a line such as `pi: stopped after 20 turns (--max-turns)` to stderr.
2. Does not print the remaining messages.
3. Exits with code 3.

JSON mode and remote procedure call (RPC) mode also send a `run_limit` event before `agent_end`:

```json
{"type":"run_limit","limit":"maxTurns","max":20,"turns":20,"cost":0.1234,"message":"stopped after 20 turns (--max-turns)"}
```

Fields:

- `limit`: `maxTurns` or `maxCost`.
- `max`: the limit.
- `turns`: the number of responses in the run.
- `cost`: the total cost of the session in US dollars.

If the cost limit stops a prompt before its run starts, pi sends only the event. An RPC `prompt` then gets the disposition `handled`. Interactive mode shows the message as a status line. If an extension registers its own `--max-turns` or `--max-cost` flag, the extension gets the value, as in upstream pi.

## Structured output

`--output-schema <file>` makes the final answer in print mode a JSON value that matches a JSON Schema, for scripts to read. pi:

1. Adds the schema to the system prompt.
2. Checks the last response with the validator it uses for tool arguments. One code fence around the JSON, such as ```` ```json ````, is accepted.
3. If the response is not valid JSON or does not match the schema, sends the errors back in the same session and asks for correct JSON.

`--output-retries <n>` sets how many correction prompts pi sends. The default is 1; `0` sends none.

```sh
pi -p --output-schema review.schema.json \
  "Review the diff in HEAD" > review.json
# The exit code is 4 when the answer still does not match.
echo $?
```

Results:

- If the answer matches the schema, text mode prints only the JSON value, on one compact line. `--mode json` ends with an `output` event:

  ```json
  {"type":"output","value":{"verdict":"approve","issues":[]}}
  ```

- If the answer still does not match after the retries, pi writes the errors to stderr and exits with code 4. Text mode prints nothing to stdout.
- After an error or an aborted response, pi exits with code 1.
- After a run limit, pi exits with code 3. See [Run limits](#run-limits).

pi checks the schema file before it starts. The file must be valid JSON and use only local `$ref`s and the keywords and patterns that the validator supports.

The flag works only in print mode: with `-p`, with `--mode json`, or when stdin or stdout is not a terminal. Interactive mode, RPC mode, and Agent Client Protocol (ACP) mode reject it. If an extension registers its own `--output-schema` or `--output-retries` flag, the extension gets the value.

## Extensions

```sh
# Load a package for this run.
pi -e ./path/to/package
pi -e npm:@narumitw/pi-goal

# List built-in and installed extensions, including disabled ones.
pi extensions list
pi extensions search todo
pi extensions info todo
pi extensions install marketplace:todo

# The source can also be a git URL or a local path.
pi extensions install npm:<package>
pi extensions disable builtin:mcp
pi extensions enable builtin:mcp
pi extensions remove npm:<package>

# Open a TUI to turn resources on and off.
pi config
```

- If a name matches more than one extension, use the exact path from `list`.
- To change the project-local settings, add `-l`. Project changes need trust (`--approve`).
- After a change, restart pi or run `/reload`.
- Third-party extensions are executable code. Install only sources that you trust.
- Use the [marketplace](marketplace.md) to find native Rust extensions in the signed release catalog.
- pi builds a Rust extension from git with `cargo`, for example `pi install git:github.com/<owner>/<repo>@v1.0.0`. See [Install from git](../../../docs/extensions/native-protocol.md#install-from-git).

## Commands from extensions

An installed package can add commands and flags, such as `pi agents` or `pi --bg "<prompt>"`. `pi --help` lists them under "Extension Commands", and the completion scripts include them. To declare them, see [Shell commands](../../../docs/extensions/native-protocol.md#shell-commands).

- Only installed user packages add commands. Project packages (`-l`), `-e`, and disabled packages add none, so a project cannot change what `pi <name>` runs.
- pi's own commands always win. A package cannot replace `pi update` or `--model`. With `--version` or `--help` beside a flag of a package, pi answers itself.
- `pi <name>` runs the command only when `<name>` is the first argument. Without a package that adds `<name>`, the word stays a prompt. To send the word as a prompt when a package adds it, use `pi -- <name>`.
- If two packages add the same name, pi uses the first one in `settings.json` and shows a warning.

## Extension runtime

pi-rust runs extensions on QuickJS by default, or on Node 22 or later.

```sh
# Run extensions on Node.
pi --extension-runtime node

# Use Node when an extension package requires Node 24.15 or later.
PI_NODE_PATH=/opt/node24/bin/node pi --extension-runtime auto

# The same as --extension-runtime node, from the environment.
PI_EXTENSION_RUNTIME=node pi

# Use the node program at this path.
PI_NODE_PATH=/opt/node22/bin/node pi --extension-runtime node
```

| Value | Engine |
| --- | --- |
| `quickjs` | The embedded QuickJS engine (default). |
| `node` | A `node` process. |
| `auto` | Node for an extension package that requests `pi.runtime: "node"`, declares `pi.extensions` and an `engines.node` range requiring a higher Node major than QuickJS, or ships a `.node` addon in its tree or installed runtime dependencies. An `engines.node` range alone needs a Node that meets it. Otherwise QuickJS. |

- pi reads the choice from `--extension-runtime`, then `PI_EXTENSION_RUNTIME`, then `extensionRuntime` in the project settings, then in the global settings.
- pi uses `PI_NODE_PATH` if set, otherwise the first `node` on `PATH`. It does not search for a version that matches each package. The selected engine runs all extensions in the session.
- In `auto`, `>=24.15.0` alone selects Node only if the installed version is 24.15.0 or later. With several higher-major ranges, matching any one is enough. `>=22.19.0` alone does not select Node. Default and explicit QuickJS do not check package engines.
- If Node is missing, older than version 22, or does not start, pi shows one warning and uses QuickJS.

On QuickJS, pi caches the JavaScript it generates for larger extension files in `cache/pi-js` under the agent directory (normally `~/.pi/agent/cache/pi-js`). pi checks the file contents on each launch, so edits and package updates apply without clearing the cache. Delete the directory to reclaim disk space.

[Node backend](../../../docs/agents/node-compat.md#node-backend) explains how the backend works.
