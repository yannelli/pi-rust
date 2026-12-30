# Documentation index

Created: 2026-10-29. Last updated: 2026-12-30.

| Document | Use it when |
| --- | --- |
| [../crates/pi-coding-agent/docs/settings.md](../crates/pi-coding-agent/docs/settings.md) | You change list overflow, provider identity, the release channel, session sharing, or git worktree settings. |
| [benchmarks/README.md](benchmarks/README.md) | You compare pi-rust and Node pi with and without extensions or rerun the session benchmark. |
| [parity/README.md](parity/README.md) | You look for gaps against upstream pi or port an upstream commit. |
| [parity/GAPS.md](parity/GAPS.md) | You need the open parity gaps and the pi-rust extensions. |
| [parity/extension-packages.md](parity/extension-packages.md) | You check which published Pi extensions run, compare npm extension packages with upstream pi (`scripts/compare-npm-extensions.mjs`), or repeat the checks against a local build. |
| [parity/sdk-child-session.md](parity/sdk-child-session.md) | You change the SDK `AgentSession` of `createAgentSession`. It lists the members that run and the ones that throw. |
| [parity/jsdiff.md](parity/jsdiff.md) | You change the edit diffs, the unified patches, or the word highlights of the diff view, or upstream changes its `diff` package version. |
| [agents/node-compat.md](agents/node-compat.md) | You add a missing Node API to the extension runtime. |
| [agents/ci-triage.md](agents/ci-triage.md) | You diagnose a CI failure or a flaky test. |
| [agents/release.md](agents/release.md) | You ship a change. |
| [model-catalog.md](model-catalog.md) | You change the model catalog server, the Model catalog workflow, or `scripts/publish-model-catalog.mjs`. |
| [agents/daily-gap-check.md](agents/daily-gap-check.md) | You run the scheduled gap review. |
| [providers/usage.md](providers/usage.md) | You change `/usage`, `pi usage`, or `usage.get`. It records each provider's usage endpoints and their sources. |
| [providers/subscription-providers.md](providers/subscription-providers.md) | You change the Cursor or Google Antigravity provider. It records their login flows and wire protocols. |
| [extensions/native-protocol.md](extensions/native-protocol.md) | You change the JSON-RPC protocol between pi and native extensions. |
| [extensions/loaders.md](extensions/loaders.md) | You change extension loaders (`*.loader.js`, `loadExtensions`). |
| [../crates/pi-coding-agent/docs/rpc.md](../crates/pi-coding-agent/docs/rpc.md) | You change RPC mode. It lists the pi-rust additions: built-in commands with `command_output`, and `agentInvoked`. |
| [../crates/pi-coding-agent/docs/deferred-context.md](../crates/pi-coding-agent/docs/deferred-context.md) | You change deferred skills or context entries, the `contextExposure` setting, or what `tool_search` returns for them. It has the extension API for `contextEntries`. |
| [../crates/pi-coding-agent/docs/acp-providers.md](../crates/pi-coding-agent/docs/acp-providers.md) | You change the ACP client provider, the `/acp` browser, or the `acpAgents` setting. It records the ACP registry format and how Kiro CLI and Amp run over ACP. |
| [../crates/pi-coding-agent/docs/mcp.md](../crates/pi-coding-agent/docs/mcp.md) | You change when MCP servers connect (`lifecycle`) or the MCP tool cache in `mcp-cache/`. |
| [../crates/pi-tui/docs/fancy-regex.md](../crates/pi-tui/docs/fancy-regex.md) | You change a markdown rule in pi-tui that uses `fancy-regex`. It records which calls panic and how the lexer handles a backtrack-limit error. |
| [../crates/pi-tui/docs/marked-code-blocks.md](../crates/pi-tui/docs/marked-code-blocks.md) | You change the code block cache or check Mermaid source ranges against marked. |
| [../crates/pi-js/docs/rsa.md](../crates/pi-js/docs/rsa.md) | You change RSA in `node:crypto`. It records the `rsa` 0.10 rules that pi-js depends on and the OpenSSL 3.5 error order that pi-js copies. |
