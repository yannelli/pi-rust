# SDK `SettingsManager` fixture

`golden.json` records 609 cases for all 139 public members of [upstream SettingsManager](https://github.com/earendil-works/pi/blob/35dfa757378bd7a8570670e99c2687bdd1039a06/packages/coding-agent/src/core/settings-manager.ts). Each member appears in at least two cases.

## Provenance

Two runs on macOS with Node v22.23.3 and the upstream lockfile produced identical JSON. The Rust test `the_compact_golden_is_the_oracle_output` checks the SHA-256 hashes of the compact fixture and the original indented output.

The [generator](oracle/README.md) reads the cases and source manifests from `data/`. The repository does not include upstream packages.

## Replay
`replay.ts` is the case loop of `oracle/run.mjs` as a pi extension command. It imports the same `data/` inputs and `oracle/harness.mjs`, and runs them against pi-rust's SDK `SettingsManager`. `tests/sdk_settings_replay.rs` compares its output with `golden.json`. Every value and key order of all 609 cases must match, with no case skipped. The only exceptions are the intended pi-rust differences in `DIVERGENCES`.

## Intended differences
`DIVERGENCES` in `tests/sdk_settings_replay.rs` lists the steps where pi-rust returns a different value on purpose. Each entry names the case id, the step index and member, the value upstream returned, the value pi-rust returns, and the reason. The test replaces the recorded value with pi-rust's value in its in-memory copy of the golden before it compares. `golden.json` itself stays unchanged.

The test fails when an entry is stale: the case or step no longer exists, the step calls another member, or the golden no longer holds the upstream value. `every_divergence_matches_the_golden` checks this without running the replay.

| Case | Step | Upstream | pi-rust | Reason |
| --- | --- | --- | --- | --- |
| `getter/getEnableInstallTelemetry/empty` | 0, `getEnableInstallTelemetry` | `true` | `false` | Install telemetry is off unless the user turns it on. |
| `getter/getEnableInstallTelemetry/invalid` | 0, `getEnableInstallTelemetry` | `true` | `false` | Install telemetry is off unless the user turns it on. |
| `getter/getCacheWarmingMode/empty` | 0, `getCacheWarmingMode` | `"streaming"` | `"idle"` | Upstream 7bcc15c92, after the oracle commit, defaults `cacheWarming` to `"idle"`. |
| `getter/getCacheWarmingMode/invalid` | 0, `getCacheWarmingMode` | `"streaming"` | `"idle"` | Upstream 7bcc15c92, after the oracle commit, defaults `cacheWarming` to `"idle"`. |

Add an entry only for a difference that the README section "Differences from upstream pi" records, or for an upstream change made after the oracle commit.

## Regenerate
Follow the [regeneration steps](oracle/README.md). Update the expected hashes in `tests/sdk_settings_replay.rs` only after checking the output.
