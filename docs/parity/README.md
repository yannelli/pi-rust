# Parity playbook

pi-rust ports each feature of the TypeScript pi monorepo ([earendil-works/pi](https://github.com/earendil-works/pi)). This playbook covers what to compare, how to find gaps, and how to close them, for people and coding agents (Claude Code, Codex, Cursor) alike.

## Sources of truth

| What | Where |
| --- | --- |
| Upstream code | `earendil-works/pi`, branch `main`, `packages/*` |
| Upstream commit that this port is synced to | [`upstream.json`](upstream.json) (`syncedCommit`) |
| Accepted differences | [`allowlist.json`](allowlist.json), each with a reason |
| Open gaps | [`GAPS.md`](GAPS.md) |
| Node APIs missing from the extension runtime | `crates/pi-js/src/unsupported.rs` (`UNSUPPORTED_APIS`, `DIFFERENCES`) |
| User-facing differences | "Differences from upstream pi" in the [README](../../README.md) |

Compatibility rule: where upstream defines these items, they match upstream byte for byte: JSON field names, session files, settings keys, config paths, RPC and JSON event shapes, and the HTML export.

## Daily gap check

The [Parity workflow](../../.github/workflows/parity.yml) runs daily and on demand. It checks out upstream, generates the upstream model data, runs the report, adds CI health for `main`, and updates the open issue labeled `parity-report`.

Run the same report locally:

```sh
git clone https://github.com/earendil-works/pi ../pi-upstream   # once
git -C ../pi-upstream pull --ff-only
(cd ../pi-upstream && npm ci --ignore-scripts && npm run hydrate-model-data -w packages/ai)   # model catalog only
cargo xtask parity --upstream ../pi-upstream --out parity-report.md
```

`--strict` exits with status 1 when a finding is not in the allowlist. The report compares text, so confirm each finding in the code before you act on it.

| Section | Upstream | pi-rust |
| --- | --- | --- |
| Commits after `syncedCommit` | `git log` on `packages/` | commit messages that name the upstream short SHA |
| CLI flags | `packages/coding-agent/src/cli/args.ts` | `crates/pi-coding-agent/src/cli.rs`, `cli_help.rs` |
| Settings keys | `packages/coding-agent/src/core/settings-schema.ts` | `crates/pi-coding-agent/src/settings/schema.rs` |
| Slash commands | `packages/coding-agent/src/core/slash-commands.ts` | `crates/pi-coding-agent/src/interactive/` |
| Built-in tools | `packages/coding-agent/src/core/tools/` | `crates/pi-coding-agent/src/tools/` |
| Model catalog | `packages/ai/src/providers/data/*.json` (generated, not in git) | `crates/pi-ai/models.json` |
| Extension API | `ExtensionAPI` in `packages/coding-agent/src/core/extensions/types.ts` | `crates/pi-coding-agent/src/extensions/` |
| Node built-ins | `require("module").builtinModules` (Node 22) | `crates/pi-js/src/resolve/mod.rs`, `unsupported.rs` |
| Packages | `packages/*` | `crates/pi-*` |
| Edit diff dependency | `dependencies.diff` in `packages/coding-agent/package.json` | `jsdiffVersion` in `docs/parity/upstream.json` |

The report cannot see TUI rendering, keybindings, themes, the system prompt text, compaction prompts, provider request bodies, or docs. Check these by hand when an upstream commit changes them.

## Triage

For each finding:

1. Confirm it in both codebases. A missing name can be a rename or a different file layout.
2. Do one of these:
   - Port it.
   - Record it as accepted in `allowlist.json` with a reason.
   - List it in `GAPS.md` with what blocks it.
3. Put one upstream commit or one gap in each change. A large item (for example the chord2 runtime) gets its own branch and PR.

To fix a model catalog finding, regenerate `crates/pi-ai/models.json` from the data of a Parity run instead of editing it by hand:

```sh
gh run download <run-id> -R yannelli/pi-rust -n upstream-model-data -D ../model-data
cargo xtask models ../model-data
```

`cargo xtask models` does not change `crates/pi-ai/models.extra.json`, which holds the providers and models that only pi-rust has, such as `anthropic/claude-mythos-5-2`. When the regenerated `models.json` lists a model of that file, delete it from `models.extra.json`.

`cargo xtask models` also copies `generatedAt` from the data's `.manifest.json` to `crates/pi-ai/models.manifest.json`, and stops when the manifest is missing. The Parity artifact includes the hidden `.manifest.json` because its upload step sets `include-hidden-files: true`. Without the manifest, run `npm ci --ignore-scripts` and `npm run hydrate-model-data -w packages/ai` in an upstream checkout, then use `packages/ai/src/providers/data`.

The provider names, base URLs, and auth labels of `@earendil-works/pi-ai/providers/all` come from upstream `builtinProviders()`. Regenerate them in the same upstream checkout, after the model data:

```sh
node scripts/builtin-providers.mjs <upstream-checkout>
```

## Porting an upstream commit

1. Read the upstream diff: `git -C ../pi-upstream show <sha>`.
2. Find the Rust counterpart with the table above. Keep names, JSON shapes, and error messages the same as upstream.
3. Port the tests too. Tests use the `faux` provider or a local mock server, never real provider keys or the network.
4. Write `upstream <sha>` with the 9-character SHA in the commit message, for example `fix(ai): recover from Copilot request-size overflow (upstream 73f8de80b)`. The report marks a commit as ported only when it finds that text.
5. When every commit up to an upstream commit is ported or allowlisted, move `syncedCommit`, `syncedVersion`, and `syncedOn` in `upstream.json` to that commit. The next stable pi-rust release takes the major and minor version of the new `syncedVersion` ([Releases](../../README.md#releases)).

## Verification

Before a PR, run the repository checks:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked --no-fail-fast
```

CI runs them on Linux, macOS, and Windows. If the code has `cfg(windows)` paths and `cargo-zigbuild` is installed, also cross-build locally: `cargo zigbuild --target x86_64-pc-windows-gnu --workspace --tests`. For Windows failures, see [the CI triage guide](../agents/ci-triage.md).

## Release

After a merge to `main` and a passed CI run, the Release dev workflow publishes a dev build when a releasable commit landed. A maintainer starts stable releases. See [the release guide](../agents/release.md).
