# RPC mode

`pi --mode rpc` reads JSON commands on stdin and writes responses and session events on stdout, one JSON record per line, as upstream pi does. This page lists what pi-rust adds to the protocol. Upstream clients can ignore the additions.

## Built-in commands

A `prompt` whose message is one of these commands runs in pi without a model call:

| Command | Effect |
| --- | --- |
| `/usage [provider]` | The subscription limits of the logged-in providers, as `pi usage` shows them. |
| `/context` | How the conversation uses the context window of the current model, as the TUI `/context` shows it. |
| `/extensions [list]` | The configured packages and extensions with their enabled state, as `pi extensions list` shows them. `-l` and `--approve` work as in the CLI. |
| `/extensions status` | The extensions this session loaded, their load errors, and the built-in extensions on or off. |
| `/extensions enable <name-or-path>`, `/extensions disable <name-or-path>` | Saves the change as `pi extensions enable` and `disable` do, then reloads the session's extensions and reports the result. |
| `/fast status` | Reports whether fast mode is on, off, or unavailable for the current provider and model. It does not change the setting. |
| `/fast [on\|off]` | Sets fast mode or toggles it, and saves the choice as `fastMode`. The output says when the current model has no fast mode. |
| `/reload` | Reloads extensions, skills, prompts, and context files. It refuses while a response or a compaction runs. |
| `/session` | Session ID, file, message count, cost, and tokens. |
| `/changelog` | The pi changelog, cut after 20,000 characters. |
| `/export` | Writes the session as `pi-session-<id>.html` in the session working directory. |
| `/name <name>` | Sets the session display name. |

The command writes its output as a `command_output` record before the `prompt` response:

```json
{"type": "command_output", "text": "Fast mode on"}
{"id": "1", "type": "response", "command": "prompt", "success": true, "data": {"disposition": "handled", "agentInvoked": false}}
```

The text is plain text that also reads as Markdown. Tables, such as the `/context` and `/usage` reports, are fenced code blocks.

A `/reload` or an extension change binds the extensions again. Extensions from `--extension`, extension dialogs, and the `/mcp` command keep working.

`get_commands` lists these commands after `/mcp` and before the extension commands, in the shape of the `/mcp` entry: `source` is `extension`, and `sourceInfo.path` is `builtin:<name>` with `sourceInfo.source` `builtin`.

An extension command with the same name as a built-in command replaces it: the prompt runs the extension command, and `get_commands` lists only the extension command. Upstream pi has no built-in RPC commands, so its extension commands always run.

## Extension dialogs

pi holds extension dialogs (`select`, `confirm`, `input`, and `editor`) until the client sends a command other than a `get_*` query. Then pi sends the held dialogs and sends later dialogs at once. A client can start pi, query it with `get_state` or `get_commands`, and start to read records before the first dialog arrives. A client that only queries pi, such as the Paseo probe that checks `get_commands` for `/mcp`, gets no dialogs. pi sends notifications and the other records that need no answer at once.

The timeout of a held dialog starts when pi sends the dialog.

`get_commands` waits for the `session_start` and `resources_discover` handlers, as in upstream pi. While a dialog waits for the client, `get_commands` answers at once. That list does not have the skills and prompts that `resources_discover` adds after the dialog. A `prompt` waits until the `session_start` handlers finish.

Upstream pi sends dialogs at once and reads no input until its `session_start` handlers finish. A `session_start` dialog without a timeout stops upstream pi.

## End of input

When the input ends, pi cancels the dialogs that wait for the client, held or sent, answers the commands that wait for the `session_start` and `resources_discover` handlers (such as `get_commands` and `prompt`), and exits. So `echo '{"type":"get_commands"}' | pi --mode rpc` prints the response, as in upstream pi.

Before it exits, on end of input or on SIGTERM, pi waits until an OAuth token refresh in progress is saved. The token endpoint has already spent the old refresh token, so an exit before the save signs the provider out. Give pi time to exit before you kill it. The model refresh at startup never refreshes a login, so a client that only queries pi does not start one.

## agentInvoked

The `prompt` response data has `agentInvoked` when pi knows whether the prompt reached the model:

| Prompt | `disposition` | `agentInvoked` |
| --- | --- | --- |
| A built-in command | `handled` | `false` |
| An extension command, `/mcp`, or an input handler that consumed the prompt, while no run is active | `handled` | `false` |
| An extension command or input handler that sent the agent a prompt (`pi.sendUserMessage`) or a message with `triggerTurn` that has not finished | `handled` | `true` |
| A prompt that started a run | `started` | `true` |
| A prompt queued as steering or a follow-up | `queued` | absent |

A client can finish the turn at once when `agentInvoked` is `false`.

When an extension command sends a prompt, the response can come before the run starts. An abort can cancel that prompt, or an `input` handler can take it. If the prompt then starts no run, pi sends `{"type": "prompt_result", "id": <the prompt's id>, "agentInvoked": false}` once no extension prompt is pending. The client can then finish the turn.

## Abort

`abort` answers after the last event of the aborted run, `agent_settled` with `aborted: true`. Upstream pi answers when the session is idle, which can take seconds when an extension handler or a tool is slow. pi-rust limits this wait:

- After an abort, the running tools and the extension handlers of the run's remaining events (`tool_call`, `tool_result`, `turn_end`, `agent_end`, `agent_settled`, and the others) have 400 ms together. A tool that takes longer stops with the result `Operation aborted`. A handler that takes longer keeps running, and pi does not use its result. An abort that arrives while `agent_settled` handlers run gives them the same 400 ms.
- `abort` answers at most 1.5 s after the command arrives, also when the run has not settled yet. Clients such as Paseo give `clear_queue` and `abort` 2 seconds together.
- As in upstream pi, a run aborted during tool calls ends with an assistant message whose `stopReason` is `aborted`. pi-rust creates this message without the provider request that upstream sends.
- An extension prompt (`pi.sendUserMessage`) or a turn-starting extension message (`pi.sendMessage` with `triggerTurn`) that was waiting to start when the abort arrived does not start a run. The message of a turn-starting extension message joins the conversation without a turn. Upstream pi starts these runs after the abort.

A `prompt` that arrives while an aborted run ends waits for the run to end and then starts a new run. Upstream pi rejects it with `Agent is already processing`, or with `streamingBehavior` adds it to the run that stops. A prompt, or an extension message with `triggerTurn`, that arrives while `agent_settled` handlers run starts after them, as in upstream pi.

## Thinking levels

`get_available_models` includes `thinkingLevels` on each model. Use this ordered list of IDs for a picker before selecting the model. `thinkingLevelMap` maps levels to provider values and can omit [thinking modes](providers.md#thinking-modes-pi-rust-extension) that pi supports. For example, `openai/gpt-6.3-astra` offers `ultra` and `persistent`, while the same model on GitHub Copilot offers `ultra` only among the modes.

`get_available_thinking_levels` lists the current model's levels. Pass one of the IDs to `set_thinking_level`, for example `{"type":"set_thinking_level","level":"persistent"}`.

## Other additions

- `get_available_models` reports `fastModeAvailable` for each provider and model. `get_state` reports the current model's `fastModeAvailable` and the session's `fastMode` preference. Both must be true for fast mode to be active. `set_fast_mode` changes the preference for this session. See [Fast mode](providers.md#fast-mode-pi-rust-extension).
- The `run_limit` event. See [Run limits](cli.md#run-limits).
