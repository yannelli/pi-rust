# Benchmarks

Created 2026-12-24.

| Benchmark | What it measures |
| --- | --- |
| [pi-agent-bench](https://github.com/yannelli/pi-agent-bench) | Startup and turn times of `pi --mode rpc` with no extensions, the 5 most common marketplace extensions, 10, 15 and all of them, or each one alone. A loopback provider replays fixed OpenAI and Anthropic streams, and every turn makes real tool calls that must return the expected results. It compares builds with paired rounds and reports the CPU time of pi and of each extension. |
| [Concurrent-session memory](concurrent-sessions/README.md) | Peak memory of 20 concurrent sessions of pi-rust, Node pi and Codex CLI. One exploratory run with real provider requests. |

Use pi-agent-bench to check that a change to the agent loop, the extension runtime or the native extension bridge does not slow down turns. Build both revisions the same way and run them in one session of the benchmark, so the machine's conditions apply to both.
