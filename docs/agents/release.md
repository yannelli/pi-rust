# Release guide

`dev` and `nightly` releases are automatic. A maintainer starts each stable release. Do not edit versions or `CHANGELOG.md` by hand.

| Workflow | Starts | Result |
| --- | --- | --- |
| [Release dev](../../.github/workflows/release-dev.yml) | CI passes on `main` | Prerelease `vX.Y.Z-dev.N` when a releasable commit landed since the last one |
| [Release nightly](../../.github/workflows/release-nightly.yml) | Daily at 06:23 UTC | The `nightly` channel names the newest dev build |
| [Release](../../.github/workflows/release.yml) | By hand | Stable release `vX.Y.Z`, marked Latest |

Release and Release dev both call [Release build](../../.github/workflows/release-build.yml), which builds the 9 targets, runs `scripts/smoke-test.sh` on the Linux x86_64 binary, and publishes.

## Dev builds

1. Work on a branch. Open a PR to `main`. Use Conventional Commits, because they decide whether to release. Refer to the [README](../../README.md#releases).
2. CI must pass on Linux, macOS, and Windows before you merge.
3. After the merge, CI runs on `main`. When it passes, Release dev plans the version, builds, and publishes. Merges that land close together can share one build.

## Stable releases

`main` must have a passed CI run on its newest commit. Start with a dry run, which builds and tests every target and publishes nothing:

```sh
gh workflow run Release -R yannelli/pi-rust -f dry_run=true
gh workflow run Release -R yannelli/pi-rust -f dry_run=false
```

The workflow commits `chore(release): vX.Y.Z`, pushes the commit and the tag to `main`, and then builds the tag. `syncedVersion` in [`docs/parity/upstream.json`](../parity/upstream.json) sets the major and minor version, and each release increases the patch version. To release without a releasable commit, add `-f bump=patch`.

Check the result:

```sh
gh release list -R yannelli/pi-rust -L 3
gh release view <tag> -R yannelli/pi-rust --json assets --jq '.assets[].name'
```

After publishing, the `homebrew` job writes `Formula/pi.rb` in `yannelli/homebrew-tap` from `scripts/homebrew-formula.sh`. It needs the `HOMEBREW_TAP_TOKEN` secret.

## Channels

The `release-channels` branch has the files `dev` and `nightly`. Each holds one release tag, and pi and the install scripts read them. `scripts/move-release-channel.sh` moves a channel after a release is published, and only forward. A stable release moves both channels when it is newer.

Every release is a commit on `main`, and the stable tag is on `main` before the build starts. So a higher version always contains the commits of a lower one. Do not build a stable release first and merge its commit later: users could then update to a build that lacks commits they already have.

## Assets

A complete release has 11 assets: 9 `pi-<tag>-<target>` archives, `SHA256SUMS`, and `pi-env-daemons-<tag>.tar.gz`. The [target table](../../crates/pi-coding-agent/docs/install.md#manual-install) lists the archives.

The Android matrix entries build both `pi` and `pi-env` for `aarch64-linux-android` and `x86_64-linux-android` with the NDK at API 24. Keep the compiler and bindgen on the same target and sysroot. Check that the daemon bundle contains `pi-env-android-arm64/pi-env` and `pi-env-android-x64/pi-env`.

## When it fails

- If a build or daemon job failed, read its log ([CI triage](ci-triage.md)). For a download or runner error, run `gh run rerun <run-id> -R yannelli/pi-rust --failed`. The publish job runs after the rerun passes.
- The workflow retries the Android NDK download three times. If the download still fails, rerun the failed job.
- If a stable build or its smoke test fails, fix the cause on `main` and run the workflow again. It releases the next patch version. The unpublished tag stays unused, and `/releases/latest` still names the previous release.
- Releases are immutable. Do not publish by hand, move a tag, or edit the `release-channels` branch.
