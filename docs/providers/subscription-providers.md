# Subscription providers: Cursor and Google Antigravity

Created: 2026-10-29. Last updated: 2026-12-31.

These two providers are pi-rust extensions that upstream pi lacks. Their models are in `crates/pi-ai/models.extra.json`, which `cargo xtask models` does not change when it regenerates `models.json` from the upstream catalog.

| Provider ID | API | Login | Code |
| --- | --- | --- | --- |
| `cursor` | `cursor-agent` | Cursor CLI browser login, then pi polls for the result | `providers/cursor/`, `auth/oauth/cursor.rs` |
| `google-antigravity` | `antigravity-acp` | Google login of the installed Antigravity ACP server | `providers/antigravity_acp/`, `auth/oauth/antigravity_acp.rs` |

All paths are in `crates/pi-ai/src`. The tests use local mock servers; no test calls a live service.

## Cursor

References: [oh-my-pi `cursor.ts`](https://github.com/can1357/oh-my-pi/blob/main/packages/ai/src/providers/cursor.ts), [`agent.proto`](https://github.com/can1357/oh-my-pi/blob/main/packages/ai/src/providers/cursor/proto/agent.proto), and [oh-my-pi Cursor OAuth](https://github.com/can1357/oh-my-pi/blob/main/packages/ai/src/registry/oauth/cursor.ts).

Login:

1. pi makes a PKCE pair and a UUID, then opens `https://cursor.com/loginDeepControl?challenge=…&uuid=…&mode=login&redirectTarget=cli`.
2. pi polls `GET https://api2.cursor.sh/auth/poll?uuid=…&verifier=…`. HTTP 404 means the login is not complete yet. The poll delay starts at 1 s and grows by 1.2 times to at most 10 s. Three errors in a row stop the login.
3. The token expires at the JWT `exp` claim minus 5 minutes.

Refresh: `POST https://api2.cursor.sh/oauth/token` with the client ID `KbZUR41cY7W6zRSdpSUJ7I7mLYBKOCmB`. A reply with `shouldLogout: true` ends the session, and the user must run `/login cursor` again.

Chat goes over HTTP/1.1, so reqwest does not need its `http2` feature.

- `POST /agent.v1.AgentService/RunSSE` sends one Connect frame that holds the request ID. The reply streams Connect frames: 1 flag byte, a 4-byte big-endian length, then the payload. Flag `0x02` marks the end-of-stream JSON.
- Each client message is one `POST /aiserver.v1.BidiService/BidiAppend` with an unframed `BidiAppendRequest{request_id, seqno, data}` body. The run request goes first, and a heartbeat goes every 5 s.
- Each call rebuilds the transcript as blobs keyed by their SHA-256 hash: JSON prompt records (`root_prompt_messages_json`) and structured turns. When the request has history, a `<rules>` record carries the system prompt. pi limits tool call IDs to `[A-Za-z0-9_-]` and 64 characters.
- The pi tools go to Cursor as MCP tools of the `pi-agent` server, in the `requestContext` reply. pi answers each `mcp_args` exec with a handoff text, and the turn ends with stop reason `toolUse`. The next call sends a `ResumeAction` with the tool results in the history.
- pi answers `getBlobArgs`, `setBlobArgs`, `mcp_state`, hook, and interaction queries, and rejects other exec variants with `exec_variant_unsupported`.
- Requests send `x-cursor-client-version: cli-2026.09.02-c22c1a3`. No environment variable replaces it. To send a different version, set the header in the `headers` of the `cursor` provider in `models.json`.
- Model list: after the login, pi sends `POST /aiserver.v1.AiService/AvailableModels` with `AvailableModelsRequest{include_long_context_models, use_model_parameters, do_not_use_markdown, use_cloud_agent_effort_modes}` and groups the variants as the ACP mode of the Cursor CLI does:
  - pi makes one model for each model `name`. The ID is the `name`, and the model name is the `client_display_name`.
  - The normal routes come from the variants without `fast=true`. If a model has only `fast=true` variants, they are the normal routes.
  - The fast routes come from the variants with `fast=true`. If a model has both route sets, `compat.cursorFast` keeps the fast set as `{slug, parameters, levels}`, grouped with the same rules as the normal set. The `levels` key is present only when the fast set has more than one level.
  - If no fast variant is outside max mode, the fast routes come from the max mode variants with `fast=true` whose other parameters match a normal variant with `fast=false`. Claude models list their fast variants this way. Each of these routes has `maxMode: true`.
  - The thinking level of a variant comes from its `effort`, `reasoning_effort`, or `reasoning` parameter. `none` is `off`, and `extra-high` is `xhigh`. With a `thinking` parameter, `thinking=false` is `off`, and `thinking=true` without an effort is `high`. If two variants have the same level, pi keeps the default variant, else the last one.
  - The default route of a set is its default variant (`is_default`), else the variant with the level of the model's default variant.
  - The context size is the `context` parameter of the default route (`256k`, `1m`), else `context_token_limit`.
  - `compat.cursorModel`, `compat.cursorSlug`, `compat.cursorParameters`, and `compat.cursorLevels` keep the normal routes, and the model's thinking levels come from the normal set. For each request, pi clamps the thinking level to the model's levels and sends the route of that level in `RequestedModel`.
  - In fast mode, pi uses the `compat.cursorFast` route of the clamped level, else the default fast route. A route with `maxMode: true` asks for max mode in the run request.
  - pi hides max mode variants, apart from the fast routes above, and hidden models (`is_hidden`).
- Context use: each `conversation_checkpoint_update` carries `token_details.used_tokens`. pi puts the last value in `usage.totalTokens`, which the footer shows as context use.
- Model IDs without a `compat` route: a GPT ID with an effort suffix asks for its base model with a `reasoning` parameter, for example `gpt-5.5-high` gives `gpt-5.5` with `reasoning=high`. `composer-2.5` sends `fast=false`. pi sends other IDs unchanged.

## Google Antigravity

References: [pi-antigravity-acp-provider](https://www.npmjs.com/package/pi-antigravity-acp-provider) and [omp-antigravity-acp-provider](https://www.npmjs.com/package/omp-antigravity-acp-provider).

pi is an Agent Client Protocol (ACP) client of Google's Antigravity ACP server. pi keeps no Google client ID, secret, or token.

- Install: if pi does not find the server, `/login google-antigravity` offers to install it. Then pi:
  1. Downloads Google's release 1.4.3 for the platform from `dl.google.com`.
  2. Checks the size and the SHA-256 of the archive.
  3. Unpacks it with the system `unzip` (or `tar`) into `~/.local/opt/agy-acp/versions/<sha256>/` and checks the names and sizes of the two files in it.
  4. Points `~/.local/opt/agy-acp/current` at that directory.

  You can also install `agy_acp_server.par` (`agy_acp_server.exe` on Windows) with `localharness_external` in the same directory yourself. pi looks for the server in this order:
  1. `PI_ANTIGRAVITY_ACP_SERVER`
  2. `AGY_ACP_BIN`
  3. `~/.local/opt/agy-acp/current/`
  4. `~/.local/bin/`
  5. `PATH`
- Process: pi starts the server in the working directory and sends JSON-RPC 2.0 messages as newline-delimited JSON on stdin and stdout. pi adds the loopback addresses to `NO_PROXY`. On Linux, pi passes `--uid=` and `--stderrthreshold=warning` to a server file that does not start with `#!`. The second flag copies the server's warnings to stderr; the server otherwise writes its log to `$TMPDIR/agy_acp_server.par.<host>.<user>.log.INFO.<time>.<pid>`.
- Login: `/login google-antigravity` sends ACP `logout` when the server offers it (`agentCapabilities.auth.logout`), then `authenticate` with the server's Google method (`oauth-personal`). The `logout` deletes the server's stored credential (`~/.gemini/antigravity-acp/acp_token.json`, or the macOS Keychain) and the `auth.type` in `~/.gemini/antigravity-acp/settings.json`, so every login opens the Google sign-in and the user picks the account. The server keeps the new credential; pi stores only the marker `antigravity-acp` in `auth.json`.
  - Every client of the same server install shares that credential, including other pi processes.
  - A cancelled or failed login leaves the server signed out, while pi keeps its earlier marker. The next turn then fails with the login hint below.
  - If `GEMINI_API_KEY` is set, pi sends no `logout` and authenticates with the server's `gemini-api-key` method when the server offers it.
  - The server tries to open the browser and writes `Open the following link to authenticate the ACP server: <url>` to stderr. pi reads stderr and shows the URL as the login link.
  - After the sign-in, Google sends the browser to the server's loopback callback `http://127.0.0.1:<port>/`. The port is in the `redirect_uri` of the URL.
  - On a remote machine, the browser cannot open that page. Copy the page address from the browser and paste it into pi, which sends its query to the callback on the machine that runs pi. Proxies do not apply to this request.
  - The server waits 300 seconds for the callback, and pi waits 330 seconds for `authenticate`.
- Logout: `/logout google-antigravity` sends ACP `logout` to the server, then removes pi's marker. The sign-out is best effort: pi removes the marker even when the server is missing, does not offer `logout`, or fails, because the next `/login` signs the server out again. With `GEMINI_API_KEY`, pi sends no `logout`, which would forget the API key method.
- Account changes: each server sign-out, and each switch to the API key method, moves an account generation of the pi process. A session of that process that started before the change stops its server and starts a new session before its next turn; a running turn keeps its session. Other pi processes keep their sessions.
- Missing login: a server whose `auth.type` is `oauth-personal` but has no usable token starts the Google sign-in on its own and waits 300 seconds for it. Outside `/login`, pi ends `session/new` or the turn as soon as the server prints the sign-in URL, with "Antigravity needs a login. Run /login google-antigravity.", and stops that server. A browser tab the server opened then points at a stopped server. A signed-out server without `auth.type` answers `session/new` with error -32000, which gives the same message and the server's text.
- Model errors: the server retries a failed model request without a limit, for example HTTP 429 `RESOURCE_EXHAUSTED` when the account's quota is used up, and sends the client nothing. Its only trace is the warning `System step error (HTTP <code>): …`. pi shows each one in the turn as a thinking note and ends the turn at the fourth in a row, with the code and status in the error. Any text, thinking, or tool call from the agent resets the count. A 429 error starts with "Antigravity model quota exceeded", which pi's auto-retry skips because the server has already backed off. Other platforms do not get the flag, so there a turn waits until the user aborts it.
- Session: interactive mode opens the selected Antigravity session before the first prompt, which reuses it. pi keeps one ACP session for each pi session. `session/new` gets:
  - pi's `pi-bridge` MCP server;
  - the user's MCP servers that the agent can reach itself;
  - `_meta.antigravity` when the server shows `systemPrompt.append`. This holds the system prompt, `eagerMcpServers: ["pi-bridge"]`, and `enabledTools: []`, which turns off Antigravity's built-in tools.
- Model and thinking: `/model`, model cycling, `/thinking`, and Shift+Tab apply the choice in the agent before pi saves it. The current session supplies its thinking levels, including changes since the catalog refresh. pi sets the `model` and `thought_level` selectors with `session/set_config_option`; an older server gets `session/set_model`. A rejected change leaves pi's selection unchanged.
- Modes and settings: `/acp mode` lists the agent's permission settings and other selectors, including older `session/set_mode` modes. pi keeps a choice only after the agent accepts it. A changed system prompt or tool list starts a new session and reapplies the confirmed settings before the prompt. Changes are refused while a turn runs.
- Shutdown: ending the pi session stops the server's process group and tool bridge and waits for the server to exit.
- Model list: automatic refreshes use the saved model list or the bundled models. Starting the server can open Google sign-in, so only `/login google-antigravity` and `pi update --models` refresh the account list. That lookup starts the server in the temporary directory and sends `session/new` with no MCP servers. Each option of the `model` selector becomes one model. pi selects each model with `session/set_config_option` and reads the `thought_level` values from the reply. The thinking level map sends each pi level to its server value, for example `xhigh` to `extra_high`. A server without config options gives `models.availableModels` without levels. The list has a time limit of 90 s. The forced refresh after `/login` waits up to 120 s, so this list can finish.
- Tools: the bridge is a streamable HTTP MCP server on `127.0.0.1` that accepts only `POST /mcp` with a random bearer token. It shows each pi tool as `pi_<name>`. A `tools/call` stays open while pi runs the tool, with an SSE keepalive every 15 s:
  1. The pi stream ends with stop reason `toolUse`.
  2. The next pi call sends the tool result to the open call.
  3. The same `session/prompt` continues.
- User MCP servers: pi sends the enabled stdio servers, and the HTTP servers that do not use a login that pi holds, to the agent in `session/new`. pi resolves `${VAR}`, `!command`, and `~` as for its own MCP connections. The bridge then hides pi's copies of their tools (`mcp__<server>__*`).
- Prompt: a new session gets one `resource` block with the system prompt (when `_meta` cannot carry it) and the prior conversation, then the user request. A continuing session gets only the messages it has not seen.
- Updates: `agent_message_chunk` becomes text, and `agent_thought_chunk` becomes thinking. `usage_update.used` becomes `usage.totalTokens`, which pi shows as context use. pi selects the first `allow_once` option of a `session/request_permission` request and answers other agent requests with `-32601`.

## Not done yet

- Antigravity: on macOS and Windows, pi does not see the model errors that the server retries, because it does not pass `--stderrthreshold=warning` to a server build it could not test.
- Antigravity: pi does not resume a server session after pi restarts (`session/load`). A new pi process starts a new ACP session with the conversation in the context resource.
- Cursor: pi does not keep a run open between calls over HTTP/2, and does not switch to a new conversation ID after a `resource_exhausted` error.
