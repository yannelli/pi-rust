# Providers

## Protocols and logins

pi-rust has all the wire protocols of upstream pi:

- `anthropic-messages`
- `openai-responses`
- `openai-completions`
- `openai-codex-responses` (SSE and WebSocket)
- `azure-openai-responses`
- `google-generative-ai`
- `google-vertex`
- `bedrock-converse-stream`
- `mistral-conversations`
- `pi-messages`

The bundled model catalog is the catalog of upstream pi. `pi update --models` updates it.

pi-rust also has `cursor-agent` and `antigravity-acp` for the subscription providers in the next section.

`/login` supports OAuth for Anthropic, OpenAI Codex, GitHub Copilot, OpenRouter, xAI, Kimi, Meta, Radius, Cursor, and Google Antigravity. pi also accepts API keys and the default AWS and Google credentials of your system. llama.cpp servers and virtual models work as in upstream pi.

## Cursor and Google Antigravity (pi-rust extension)

These providers use your subscription. Log in with `/login cursor` or `/login google-antigravity`.

| Provider | Login | Default model |
| --- | --- | --- |
| `cursor` | pi opens the Cursor login page and waits until you approve the login. | `claude-opus-5` |
| `google-antigravity` | Google sign-in. See the steps under this table. | `gemini-3.1-pro` |

To log in to Google Antigravity:

1. Run `/login google-antigravity`. If Google's Antigravity ACP server is not installed, pi asks to install it.
2. Open the Google sign-in link that pi shows.
3. On a remote machine, paste the `127.0.0.1` address from the browser into pi.

- Cursor runs the model on Cursor's agent service. pi gives its tools to Cursor as MCP tools and runs them itself. The model list, the thinking levels, and the context sizes come from your Cursor account.
- Google Antigravity runs through the Antigravity ACP server. The agent uses the pi tools, so pi runs each tool. The agent also connects to your MCP servers. The model list and the thinking levels come from the server.

[Subscription providers](../../../docs/providers/subscription-providers.md) has the protocol details.

## ACP agents (pi-rust extension)

Kiro CLI, Amp, and the agents of the ACP registry run as providers with the API `acp`. Install and manage them with `/acp`. See [ACP agents](acp-providers.md).

## Fast mode (pi-rust extension)

Some models have a fast mode. The provider runs the model faster and charges more. Upstream pi does not have fast mode.

| Provider | Models | Request |
| --- | --- | --- |
| `anthropic` on the Claude API | Claude Fable 5.2, Mythos 5.2, Opus 5.5, Opus 5, and Opus 4.8 | pi sends `speed: "fast"`, with the `fast-mode-2026-02-01` beta header for Opus 5 and Opus 4.8. The price is 2 times the standard price. Anthropic ends fast mode for Opus 4.8 on November 30, 2026. |
| `openai` on the OpenAI API | Models with a Fast price on the OpenAI pricing page, such as GPT-6.2 Sol and GPT-5.5 | pi sends `service_tier: "priority"`. |
| `xai` | All models | pi sends `service_tier: "priority"`. The price is 2 times the standard price, unless the response reports the `default` tier. |
| `openai-codex` | Codex models that offer the priority tier | pi sends `service_tier: "priority"`. |
| `cursor` | Models that have fast variants | pi sends the fast variant of the model. When Cursor offers the fast variant only in max mode, as for Claude models, pi sends it in max mode. |

The `anthropic`, `openai`, and `xai` rows also apply to other provider IDs that use the same API host, for example a second Claude account named `anthropic-2`. When a request already sets a service tier, pi keeps that tier.

Use `/fast status` in the terminal, ACP, or RPC to check the current provider and model without changing the setting. The model picker marks supported models with **Fast available**. The terminal footer shows **⚡ FAST** only while fast mode is active.

To turn fast mode on or off:

- In the TUI, type `/fast` to toggle fast mode. Type `/fast on` or `/fast off` to set it.
- To turn on fast mode for one run, start pi with `--fast`. pi does not save this choice.
- In ACP mode, use the **Fast mode** option or `/fast`. The editor shows the option only for models that have a fast mode.
- In RPC mode, send `{"type": "set_fast_mode", "enabled": true}`, or a `prompt` with `/fast`. `get_state` returns `fastMode` and `fastModeAvailable`.

`/fast`, `/fast on`, `/fast off`, and the ACP **Fast mode** option save the choice as `fastMode` in the global `settings.json`. New sessions read this setting. RPC `set_fast_mode` does not save it.

When you select a model without fast mode, pi sends standard requests and keeps your preference for the next supported model.

To mark a model in `models.json`, set `compat.fastMode`. `true` gives the model a fast mode, and `false` removes it. pi sends the fast request only for the `anthropic-messages`, `openai-responses`, `openai-codex-responses`, and `cursor-agent` APIs.

```json
{
  "providers": {
    "my-gateway": {
      "api": "anthropic-messages",
      "models": [{ "id": "my-model", "compat": { "fastMode": true } }]
    }
  }
}
```

## Thinking modes (pi-rust extension)

Three thinking levels after `max` change how the agent works, not only how much the model reasons. Codex calls the first and the last Ultra and Persistent, and Claude Code calls the second ultracode. Upstream pi does not have them. Cursor, Google Antigravity, and ACP agents offer only the levels of their own service.

| Level | Models | Effort that pi sends | Instructions |
| --- | --- | --- | --- |
| `ultra` | GPT-6.3 Astra, GPT-6.2 Sol and Astra, GPT-6.1 Sol and Terra, GPT-6 Astra and Sol, and GPT-5.6 Sol and Terra, on each provider that serves them | The effort that Codex uses for Ultra: `xhigh` for GPT-6.1 and later and for GPT-6 Astra, `max` for the others, clamped to the highest effort that the provider offers | Delegate parallel work to other agents without an explicit request, as Codex Ultra does |
| `ultracode` | Claude models with `xhigh` effort, on each provider that serves them | `xhigh`, as `claude --effort ultracode` does | Orchestrate a workflow for each substantive task, as Claude Code ultracode does |
| `persistent` | GPT-6.3 Astra on OpenAI's own APIs: `openai`, `azure`, and `openai-codex` | A 24-hour deadline instead of an effort (see below) | Keep working, improve, and verify until the goal is met, as Codex Persistent mode does |

pi puts the instructions of a mode in the `thinking_mode` section of the system prompt. When the level changes, pi sends a system update that adds, replaces, or removes the section. On APIs that take system messages mid-conversation, such as OpenAI and Codex, the prompt cache stays. Other APIs get the changed prompt at the start, so their cache starts again.

`ultra` and `ultracode` use the agent tools of your extensions, such as the `subagent` tool of `marketplace:subagents` and the `workflow` tool of `marketplace:workflows`. Without such a tool, the model works alone at the effort of the mode. A child agent of these extensions that inherits a mode runs at its effort instead: `xhigh` for `ultra` and `ultracode`, `max` for `persistent`.

### Persistent reasoning

pi sends persistent reasoning in one of two ways:

- With an OpenAI API key, and on Azure, pi sends `reasoning.experimental.persistent.deadline: "24h"` with the hosted `clock` tool and no effort. The request runs in background mode: the stream sends keepalives, a dropped connection continues from the last event, and an abort cancels the response on the server. pi keeps the timing items of each reply (the deadline and the clock checks), shows them as thinking, and sends them back in order. When one turn runs longer than 12 hours, pi renews the deadline with a `configuration_update` item.
- With Sign in with ChatGPT and with `openai-codex`, the API does not accept the hosted clock. pi sends the effort `disabled` as the Codex CLI does, and a developer message with the Codex turn budget and a deadline 24 hours after your prompt. pi renews the deadline every 12 hours.

Each turn gets its own 24-hour window. A turn starts with your prompt; steering messages during the turn keep its deadline. When a turn passes its deadline, the reply ends with an error. Send a message to start a new window. If you abort a hosted persistent turn, or its stream fails, pi cancels the background response so that it stops on the server.

### Choose a mode

- Select the mode in the thinking selector or with `/thinking ultra`. The selector lists the modes of the current model after `max`. Shift+Tab cycles through the effort levels only and skips the modes.
- `--thinking persistent`, a model suffix such as `--model openai/gpt-6.3-astra:persistent`, `defaultThinkingLevel`, `modelThinkingLevels`, RPC `set_thinking_level`, and the ACP Thinking option also accept the modes.
- On a model without the mode, `ultra` and `ultracode` stand in for each other. Otherwise pi uses the effort of the mode, clamped to the model.
- Compaction and branch summaries are single requests, so they run at the effort of the mode.

To turn a mode on or off for a model in `models.json`, add it to `thinkingLevelMap`. `null` turns the mode off. An effort level name turns it on and sets the effort that the mode uses. `persistent` works only on the Responses APIs; there, a value other than `persistent` is the effort that the Codex wire sends instead of `disabled`.

```json
{
  "providers": {
    "my-gateway": {
      "api": "anthropic-messages",
      "models": [{ "id": "claude-opus-5-5", "thinkingLevelMap": { "ultracode": "max" } }]
    }
  }
}
```

## Remember the last model (pi-rust extension)

When the global setting `rememberLastModel` is `true` (the default), each model you switch to becomes the default model. pi saves it as `defaultProvider` and `defaultModel` in the global `settings.json`. These switches save it:

- A pick in the `/model` selector, and `/model <provider>/<id>`. The status line then shows `Default model: <provider>/<id>`.
- Model cycling (Ctrl+P by default).
- ACP model changes: the model selector (`session/set_config_option`) and `session/set_model`.

When `--models` or `enabledModels` limits the cycle, a saved model outside it joins the cycle, and pi adds it to `enabledModels` when that setting is set. The selector's set-as-default key does the same.

To keep the default model fixed, set `rememberLastModel` to `false` in `settings.json`, or turn off **Remember last model** in `/settings`. Then only the selector's set-as-default key and model cycling save it. This matches upstream pi except for model cycling: upstream pi does not save the model on Ctrl+P, and pi-rust saves it with either setting.

RPC `set_model` and `cycle_model` change only the model of the session and never save it, as in upstream pi. RPC clients such as Paseo set the model of each session they run, so saving it would change the default model of every other session.

`--model`, model changes from extensions, and logins keep their own behavior with either setting.

## Disable providers

To hide a provider from model selection, add its exact ID to `disabledProviders` in `~/.pi/agent/settings.json`. If you set `PI_CODING_AGENT_DIR`, use the `settings.json` in that directory.

```json
{
  "disabledProviders": ["openrouter", "google-antigravity"]
}
```

You can also open `/settings` in the TUI and use **Disabled providers**. Press Enter to switch the selected provider between enabled and disabled. Type to search the list. When the search box is empty, Space also switches the provider. The change applies immediately and pi saves it to the global settings file.

After you edit the file manually, restart pi or its ACP connection.

- pi removes the models of these providers from model selection. This applies to ACP, RPC, the TUI, CLI lists, and completions.
- The filter stays after a catalog refresh. It also applies to custom models and extension models.
- Project settings cannot override the filter.
- pi keeps the credentials and the cached catalogs. To show the models again, remove the ID.

## Retry settings

The TUI `/settings` menu shows these items after **Cache warming**. Each change applies immediately and pi saves it to the global settings file.

| Item | Setting | Default |
| --- | --- | --- |
| Auto-retry | `retry.enabled` | `true` |
| Max retries | `retry.maxRetries` | `3` |
| Retry base delay | `retry.baseDelayMs` | 2 sec |
| Max retry wait | `retry.maxAgentDelayMs` | 1 min |
| Provider request timeout | `retry.provider.timeoutMs` | `default`: `httpIdleTimeoutMs`, or the provider timeout when that is 0 |
| Provider max retries | `retry.provider.maxRetries` | `default`: the provider limit |
| Max server retry delay | `retry.provider.maxRetryDelayMs` | 1 min; `no limit` writes 0 |

When you set **Provider request timeout** or **Provider max retries** to `default`, pi removes the key from `settings.json`. After you edit the file manually, restart pi.

## OpenRouter

To log in, use `/login openrouter` or set `OPENROUTER_API_KEY`.

With a key, pi lists only the OpenRouter chat models that the key can use. For each model, it shows the context size, the maximum output, and the prices for that key. This data comes from the OpenRouter `/models/user` endpoint. Thus it includes the guardrails and provider limits that you set in OpenRouter. pi does not filter image and classifier models.

pi updates the list in the background at these times:

- When it starts in interactive, RPC, or ACP mode.
- When `/model` opens.
- After `/login`.
- When you run `pi update --models`.

pi saves the last list in `models-store.json`. It uses this list offline, in `pi -p`, and until an update finishes. If you change keys outside `/login`, pi keeps the list of the old key until the next update.

Regional endpoints show only the models of their region. To use a regional endpoint, set the base URL in `models.json`:

```json
{
  "providers": {
    "openrouter": { "baseUrl": "https://us.openrouter.ai/api/v1" }
  }
}
```

If the base URL rejects the key at `/models/user`, or does not have that endpoint, pi lists all OpenRouter models. A proxy that you set as the OpenRouter base URL is an example.

## Account model lists

Upstream pi limits only OpenRouter to the models of your key. pi-rust does the same for other providers. With a credential, pi gets the model list of the provider a maximum of 1 time in 4 hours. pi also gets the list immediately after `/login` and when you run `pi update --models`.

When pi gets the list, it does these steps:

1. It removes the catalog chat models that the list does not name.
2. It uses the context size and maximum output from the list, if the list has them.
3. It adds the listed chat models that the catalog does not have. Each one is a copy of the nearest catalog model.

If the list does not name the default model of the provider, pi removes no models. It only uses the limits and adds models.

- pi does not filter image and classifier models.
- pi saves the list in `models-store.json` with the pi version. It does not save the credential.
- The base URL that you set in `models.json` applies.
- After an upgrade, pi shows the full catalog until a new list arrives.
- Model list requests do not follow redirects, so pi sends the credential only to the configured host.

### Full catalog

To get the full catalog, set the `baseUrl` of the provider in `models.json` to an endpoint that has no model list, such as a proxy.

pi also shows all catalog models in these cases:

- The model list answers 401, 403, or 404.
- pi cannot read the body of the model list.
- The list is empty or names no catalog chat model. In this case, pi does not save the list.

After other failures, including redirects, pi keeps the last saved list.

### OpenAI Codex

With a ChatGPT login, pi reads the models of the account from the Codex backend at `<base URL>/codex/models`. This is the list that Codex shows. pi skips hidden models. The endpoint is not a public API, so pi accepts some changes in its format. For example, pi uses `id` when `slug` is missing.

pi sends `client_version=0.166.0`, the Codex CLI release of 2026-10-29. The backend leaves out models that need a newer client. pi copies the `service_tiers[].id` values of each model into `compat.serviceTiers`. A model with `priority` in this list has a [fast mode](#fast-mode-pi-rust-extension).

### Anthropic

With an API key or a Claude subscription login, pi reads `GET /v1/models` with the authentication headers of the provider. It reads all pages of the list. The list gives the context size and maximum output of each model.

### GitHub Copilot

With a Copilot login, pi reads `GET /models` from the Copilot endpoint of the login. It keeps the chat models that support tools, that the model picker shows, and that no policy disables. `/login` selects models with the same rules. The endpoint of the token has priority over the `models.json` base URL, as it does for requests.

### OpenAI and xAI

With an API key, pi reads `GET <base URL>/models`. This list also names embedding, audio, image, moderation, and realtime models. Thus pi adds only listed models of a model family that the catalog has, such as `gpt-` or `grok-`. It does not add models of the other types. The list gives no limits, so pi keeps the limits from the catalog.

With a ChatGPT login for `openai`, the same request returns the models of the account by `slug`. pi uses the `context_window` of each model as its context size. It does not use the larger `max_context_window`.

### Google

With a Gemini API key, pi reads `GET <base URL>/models` with `x-goog-api-key` and reads all pages. It uses only the models that support `generateContent`, with their input and output token limits. pi adds new models only for a model family that the catalog has.

### Cursor

With a Cursor login, pi reads `AvailableModels` from the Cursor agent service. pi shows one model for each Cursor model, for example `grok-4.7`. If Cursor also has fast variants, they become the [fast mode](#fast-mode-pi-rust-extension) of the model.

- The effort variants of a model are its thinking levels. `thinking=false` and the effort `none` are the level `off`.
- The context size is the `context` value of the default variant. If the variant has no `context` value, pi uses the limit that Cursor gives for the model.
- pi does not show max mode variants. Fast variants that Cursor offers only in max mode are the fast mode of the model.

### Google Antigravity

With a Google Antigravity login, pi starts the Antigravity ACP server and opens a session. pi reads the `model` selector of the session. For each model, pi reads the values of the `thought_level` selector, which become the thinking levels of the model. The value `extra_high` is the level `xhigh`. The context size comes from the bundled model of the same ID, else from the first bundled Antigravity model.

If the server is not installed, pi shows the bundled models.

### Other providers

Other providers show the full catalog.
