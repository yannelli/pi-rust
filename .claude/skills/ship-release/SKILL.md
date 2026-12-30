---
name: ship-release
description: Get a pi-rust change from a branch to a published GitHub release. Use when asked to ship, release, or publish pi-rust, or to check why a release did not appear.
---

# Ship a release

Full playbook: `docs/agents/release.md`.

1. Run the repository checks locally. Open a PR to `main` with Conventional Commits; they decide whether to release.
2. Wait for CI on Linux, macOS, and Windows. On a failure, use the `ci-triage` skill.
3. Merge only when the user asks. After CI passes on `main`, the Release dev workflow publishes a dev build if a releasable commit landed.
4. Start a stable release only when the user asks: `gh workflow run Release -R yannelli/pi-rust -f dry_run=false`, after a run with `dry_run=true` passed.
5. Confirm the release: `gh release view <tag> -R yannelli/pi-rust --json assets --jq '.assets[].name'` lists 11 assets (9 platform archives, `SHA256SUMS`, `pi-env-daemons-<tag>.tar.gz`).
6. If a build or daemon job failed outside the code, rerun only the failed jobs. Never publish or tag by hand, and never edit versions or `CHANGELOG.md`.
