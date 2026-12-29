# Benchmarks

With 100 concurrent sessions and no extensions, pi-rust used about a fifth of Node pi's peak memory: 1,716 MiB versus 8,683 MiB.

Both ran the same four short coding tasks in print mode. A local provider replayed recorded model replies at their original pace. All 6,300 sessions in the main suite passed the [replay checks](#replay-checks).

The main suite ran each configuration three times. Tables show the median and, in parentheses, the range. Pass counts cover all three rounds.

## Peak memory of 100 concurrent sessions

| Measurement | Pi Rust 0.13.38 | Node Pi 1.12.0 |
| --- | ---: | ---: |
| Peak memory of all sessions (MiB) | 1,716 | 8,683 |
| Peak memory per session (MiB) | 25.5 | 102.9 |
| Peak RSS of the harness process (MiB) | 37.4 | 148.4 |
| Peak summed PSS (MiB) | 1,552 | 8,476 |
| Peak summed RSS (MiB) | 4,163 | 13,756 |
| CPU time per session (s) | 0.177 | 0.677 |
| Time to first request (s) | 0.269 | 2.428 |
| Batch elapsed time (s) | 23.7 | 26.3 |
| Valid sessions | 300/300 | 300/300 |

Without extensions, the median time to first request was 2.16 seconds shorter for pi-rust. Both harnesses spent most of the run waiting for recorded replies.

The [batch peak](#measurement) measures all sessions at once. Individual sessions peak at different times, so adding their peaks overstates the memory needed.

## Peak memory of 20 sessions with extensions

| Extensions | Pi Rust 0.13.38 | Node Pi 1.12.0 |
| --- | ---: | ---: |
| None | 383 | 1,762 |
| 2 | 4,593 | 7,780 |
| 6 | 5,483 | 15,861 |
| 24 | 8,512 | 21,903 |
| 56 | 13,633 | 28,249 |

The values above are batch peaks in MiB. Node pi used 4.6 times as much memory as pi-rust without extensions and 1.7 times as much with `pi-mcp-adapter` and `billion-context`.

### CPU and timing

The turn gap is the time between the end of a reply and the next request, including tool execution.

| Extensions | Harness | Peak, all sessions (MiB) | Peak per session (MiB) | CPU per session (s) | First request (s) | Turn gap (s) | Valid |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| None | Pi Rust 0.13.38 | 383 (372–385) | 26 | 0.17 | 0.07 (0.06–0.07) | 0.035 (0.035–0.036) | 60/60 |
| None | Node Pi 1.12.0 | 1,762 (1,735–1,768) | 105 (103–105) | 0.64 (0.63–0.65) | 0.47 (0.45–0.52) | 0.048 (0.048–0.049) | 60/60 |
| 2 | Pi Rust 0.13.38 | 4,593 (4,551–4,610) | 247 (246–252) | 1.28 (1.27–1.29) | 1.69 (1.68–1.83) | 0.038 | 60/60 |
| 2 | Node Pi 1.12.0 | 7,780 (7,728–7,871) | 389 (388–397) | 3.54 (3.51–3.60) | 4.35 (4.29–4.50) | 0.065 (0.063–0.065) | 60/60 |
| 6 | Pi Rust 0.13.38 | 5,483 (5,455–5,589) | 288 (286–288) | 2.15 (2.14–2.18) | 2.52 (2.52–2.56) | 0.052 (0.051–0.054) | 60/60 |
| 6 | Node Pi 1.12.0 | 15,861 (15,608–15,957) | 820 (817–826) | 8.85 (8.75–8.85) | 9.81 (9.80–9.86) | 0.129 (0.129–0.132) | 60/60 |
| 24 | Pi Rust 0.13.38 | 8,512 (8,509–8,554) | 438 (437–442) | 3.90 (3.90–3.97) | 4.76 (4.66–4.87) | 0.063 (0.062–0.063) | 60/60 |
| 24 | Node Pi 1.12.0 | 21,903 (21,698–22,827) | 1,012 (1,006–1,012) | 19.63 (19.60–19.74) | 26.09 (25.15–26.24) | 0.145 (0.145–0.147) | 60/60 |
| 56 | Pi Rust 0.13.38 | 13,633 (13,618–13,646) | 702 (701–703) | 7.59 (7.58–7.61) | 10.10 (10.01–10.26) | 0.117 (0.115–0.121) | 60/60 |
| 56 | Node Pi 1.12.0 | 28,249 (27,795–28,286) | 1,429 (1,413–1,435) | 35.97 (35.80–36.04) | 50.62 (50.17–50.64) | 0.300 (0.290–0.324) | 60/60 |

## Scaling to 400 sessions

The 50 GiB batch limit capped how many sessions both harnesses could run at each [extension tier](#extensions).

| Extensions | Sessions | Pi Rust (MiB) | Node Pi (MiB) | Node Pi ÷ Pi Rust | Pi Rust first request (s) | Node Pi first request (s) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| None | 20 | 383 (372–385) | 1,762 (1,735–1,768) | 4.6× | 0.07 | 0.47 |
| None | 50 | 872 (869–881) | 4,336 (4,335–4,343) | 5.0× | 0.14 | 1.20 |
| None | 100 | 1,716 (1,694–1,718) | 8,683 (8,669–8,685) | 5.1× | 0.27 | 2.43 |
| None | 200 | 3,305 (3,277–3,372) | 17,289 (17,243–17,299) | 5.2× | 0.48 | 5.20 |
| None | 400 | 6,567 (6,560–6,585) | 30,708 (30,423–31,369) | 4.7× | 0.93 | 10.76 |
| 2 | 20 | 4,593 (4,551–4,610) | 7,780 (7,728–7,871) | 1.7× | 1.69 | 4.35 |
| 2 | 50 | 10,094 (9,938–10,211) | 19,593 (19,554–19,935) | 1.9× | 4.33 | 11.61 |
| 2 | 100 | 17,529 (17,417–17,852) | 37,327 (36,887–37,431) | 2.1× | 8.83 | 24.46 |
| 6 | 20 | 5,483 (5,455–5,589) | 15,861 (15,608–15,957) | 2.9× | 2.52 | 9.81 |
| 6 | 50 | 12,188 (12,137–12,202) | 37,548 (37,546–38,356) | 3.1× | 6.66 | 27.14 |
| 24 | 20 | 8,512 (8,509–8,554) | 21,903 (21,698–22,827) | 2.6× | 4.76 | 26.09 |
| 56 | 20 | 13,633 (13,618–13,646) | 28,249 (27,795–28,286) | 2.1× | 10.10 | 50.62 |

Without extensions, peak memory grew roughly in proportion to the session count up to 200 sessions. At 400 sessions, the longest time from launch to first request was 1.48 s for pi-rust and 16.11 s for Node pi.

## Larger batches without extensions

In the synchronized batch, all 2,200 pi-rust sessions sent their first request before the provider replied. The batch peaked at 41.96 GiB, about 41 MiB below the 42 GiB limit. We stopped increasing the load there.

Each configuration ran once on the same host with the same four tasks and normal CPU priority (weight 100). All 14,450 sessions in the 20 completed batches passed. "In replay" is the peak number of sessions between their first request and final reply. First request is the median time from launch.

### Normal replay

The provider started each replay as soon as the session connected. In the 2,200-session batch, some sessions finished before others sent their first request. Node pi reached 39.36 GiB at 600 sessions, so we stopped testing larger Node pi batches.

| Sessions | Harness | Peak (GiB) | In replay | First request (s) | Elapsed (s) |
| ---: | --- | ---: | ---: | ---: | ---: |
| 500 | pi-rust | 8.04 | 500 | 1.38 | 25.8 |
| 500 | Node pi | 35.16 | 434 | 13.47 | 44.1 |
| 600 | pi-rust | 9.72 | 600 | 1.45 | 26.8 |
| 600 | Node pi | 39.36 | 462 | 16.18 | 54.1 |
| 1,000 | pi-rust | 16.31 | 1,000 | 2.96 | 31.0 |
| 1,600 | pi-rust | 16.79 | 970 | 5.81 | 45.0 |
| 2,200 | pi-rust | 18.09 | 952 | 15.81 | 58.3 |

### Synchronized replay

The provider waited for every session's first request before streaming any replies. Both harnesses ran the same mix of tasks at each shared session count. Elapsed time includes the wait.

At 250 sessions, pi-rust peaked at 4.32 GiB and Node pi at 21.23 GiB. The median time to first request was 0.59 s for pi-rust and 5.54 s for Node pi.

| Sessions | Harness | Peak (GiB) | In replay | First request (s) | Elapsed (s) |
| ---: | --- | ---: | ---: | ---: | ---: |
| 25 | pi-rust | 0.47 | 25 | 0.08 | 23.4 |
| 25 | Node pi | 2.18 | 25 | 0.61 | 24.1 |
| 50 | pi-rust | 0.92 | 50 | 0.12 | 23.5 |
| 50 | Node pi | 4.29 | 50 | 1.17 | 24.8 |
| 100 | pi-rust | 1.76 | 100 | 0.24 | 23.9 |
| 100 | Node pi | 8.55 | 100 | 2.48 | 26.6 |
| 250 | pi-rust | 4.32 | 250 | 0.59 | 24.9 |
| 250 | Node pi | 21.23 | 250 | 5.54 | 31.5 |
| 400 | pi-rust | 7.07 | 400 | 1.29 | 26.6 |
| 400 | Node pi | 33.92 | 400 | 9.19 | 37.5 |
| 1,600 | pi-rust | 31.82 | 1,600 | 6.33 | 49.4 |
| 2,000 | pi-rust | 38.80 | 2,000 | 6.28 | 51.8 |
| 2,200 | pi-rust | 41.96 | 2,200 | 9.13 | 79.1 |

Replay delay measures how late the provider sent the last event of a reply. In synchronized runs, the recorded schedule for each first reply starts when the provider resumes that reply. The longest delay was 0.61 s at 2,000 synchronized sessions and 13.92 s at 2,200. The 600-session Node pi run had a 5.33 s delay. Elapsed times include the wait.

## Single-session startup

Each configuration ran `fix-test` 20 times with no replay delay. All 200 runs passed. Startup ends when the provider receives the first request. CPU and memory cover the whole session, including tools.

| Extensions | Pi Rust first request (s) | Node Pi first request (s) | Pi Rust CPU (s) | Node Pi CPU (s) | Pi Rust peak (MiB) | Node Pi peak (MiB) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| None | 0.025 (0.021–0.032) | 0.259 (0.255–0.268) | 0.118 | 0.520 | 27 | 113 |
| 2 | 0.581 (0.573–0.661) | 1.881 (1.851–1.917) | 1.147 | 3.071 | 290 | 440 |
| 6 | 0.961 (0.947–0.993) | 4.218 (4.164–4.337) | 1.849 | 6.639 | 362 | 709 |
| 24 | 1.404 (1.389–1.463) | 11.346 (11.149–12.442) | 3.296 | 16.037 | 454 | 995 |
| 56 | 3.290 (3.259–3.397) | 22.872 (22.510–23.311) | 6.540 | 31.636 | 726 | 1,697 |

The slowest starts for pi-rust with 2 extensions and Node pi with 24 coincided with other work using 7.5 to 9 CPU cores.

## Workload

Each [task](../../scripts/session-bench/tasks/) has a Python project, a prompt and a check script. Batches cycle through the tasks in order, so a batch of 100 runs each task 25 times.

| Task | Prompt | Requests | Tool calls | Recorded length (s) |
| --- | --- | ---: | ---: | ---: |
| `fix-test` | Fix the library code behind two failing tests. | 4 | 4 | 10.0 |
| `explore` | Find the rate limit check, config key and default without editing files. | 3 | 9 | 10.4 |
| `feature` | Add JSON output to a CLI command and test it. | 4 | 3 | 12.9 |
| `refactor` | Rename a function and add a keyword argument without changing caller behavior. | 4 | 3 | 23.6 |

### Replay checks

The [local provider](../../scripts/session-bench/provider.py) replays [sessions](../../scripts/session-bench/traces/) recorded with Node pi 1.12.0 and Claude Sonnet 5.6 (`--thinking high`) over the Anthropic Messages API.

For a session to pass:

- The process must exit with code 0 and pass the project's check script.
- All requests must succeed. The request count, tool call IDs, result IDs and error flags must match the recording. The provider ignores result text because it can contain variable output such as test timings.
- Standard output must include the first 200 characters of the recorded final answer.

## Measurement

| Metric | Source |
| --- | --- |
| Batch peak | The batch cgroup's `memory.peak`, including kernel memory and cached files written during the run. |
| Session peak | Each session's `memory.peak`, including the harness, sandbox and tools. |
| Harness peak RSS | `VmHWM` from `/proc/<pid>/status` for `pi` or `node`. RSS includes shared pages that the kernel may charge to a different cgroup. |
| Summed PSS and RSS | Highest batch totals from `/proc/<pid>/smaps_rollup`. PSS divides shared pages among processes. RSS counts them once per process. |
| CPU time | `usage_usec` from the session cgroup's `cpu.stat`, including tools. |
| First request | Time from process launch until the provider receives the request, including any wait for a CPU. |
| Batch elapsed time | Time from the first launch to the last exit. |

The kernel tracks cgroup peaks continuously. The runner samples RSS and PSS every 250 ms. Per-session figures use the median within each batch.

## Extensions

On December 28, 2026, `scripts/compare-npm-extensions.mjs --top 70` ranked npm packages with the `pi-package` keyword and a `pi.extensions` entry by downloads. Of those 70, 56 passed all four tasks in both harnesses and loaded together. The [tiers](../../scripts/session-bench/tiers.json) take the first 2, 6, 24 or 56 of those packages in rank order.

| Excluded packages | Reason |
| --- | --- |
| `pi-deltabox`, `pi-lens`, `@gotgenes/pi-permission-system`, `holyagent`, `@cratis/pi` | Changed tool results in both harnesses. |
| `pi-memory`, `@czottmann/pi-automode` | Made extra model requests in both harnesses. |
| `@onkernel/browser-loop`, `@amaster.ai/pi-video-gen` | Require the native `sharp` module, which QuickJS can't load. |
| `context-mode` | Blocked bash calls with `NODE_TOO_OLD` because QuickJS reports Node v22.12.0. |
| `@quintinshaw/pi-dynamic-workflows` | Pi Rust 0.13.38 printed no final answer in any of the four sessions. |
| `gentle-pi` | Failed to load `pi-pretty.ts` in pi-rust and changed tool results in Node pi. |
| `@gotgenes/pi-subagents` | Duplicated tool names from `pi-subagents` and `@tintinweb/pi-subagents`. Node pi rejected the combination; pi-rust accepted it. |
| `pi-kiro-api` | Both harnesses require `KIRO_API_KEY` to load it. |

## Environment

- AWS m9g.4xlarge with 16 Arm Neoverse-V3 cores and 64 GB RAM. Ubuntu 24.04.5, Linux 7.0, cgroup v2 and ext4 on NVMe.
- pi-rust 0.13.38 (`aarch64-unknown-linux-musl`) with QuickJS and Node pi 1.12.0 (`@earendil-works/pi-coding-agent`) with Node.js 24.19.0.
- CPU 0 ran the provider, CPU 1 ran the supervisor and CPUs 2 to 15 ran sessions. Other work used a median of 1.7 of those 14 cores. The main and startup suites used CPU weight 10,000. The larger batches used weight 100.
- Each session ran in its own cgroup with swap disabled. Bubblewrap gave it a fresh home and project copy, read-only builds and packages, and loopback-only networking.
- Both harnesses used `--no-extensions --no-mcp --no-skills --no-prompt-templates --no-themes` and loaded each selected package with `-e`. Extensions ran offline with default settings. Context files and session saving stayed enabled.
- The runner shuffled configurations each round and warmed the file cache with four unmeasured sessions per harness and tier.

## Run it

Use Linux with cgroup v2, a systemd user manager, bubblewrap, Python 3.12+, Node.js 22+ and `sudo` for the network namespace. On Ubuntu 24.04 and later, if AppArmor blocks user namespaces for bubblewrap, add this profile:

```sh
sudo tee /etc/apparmor.d/bwrap >/dev/null <<'EOF'
abi <abi/4.0>,
include <tunables/global>
profile bwrap /usr/bin/bwrap flags=(unconfined) {
  userns,
}
EOF
sudo apparmor_parser -r /etc/apparmor.d/bwrap
```

From the repository root, install the Arm64 build of pi-rust, Node pi and the pinned extensions:

```sh
root=${SESSION_BENCH_ROOT:-$HOME/bench/session-bench}
mkdir -p "$root/dl" "$root/pi-rust"
gh release download v0.13.38 -R yannelli/pi-rust -D "$root/dl" \
  -p 'pi-v0.13.38-aarch64-unknown-linux-musl.tar.gz' -p SHA256SUMS
(cd "$root/dl" && grep aarch64-unknown-linux-musl.tar.gz SHA256SUMS | sha256sum -c -)
tar -xzf "$root/dl/pi-v0.13.38-aarch64-unknown-linux-musl.tar.gz" -C "$root/pi-rust"
npm install --prefix "$root/node-pi" --save-exact @earendil-works/pi-coding-agent@1.12.0
python3 -c 'import json; [print(p["name"] + "@" + p["version"]) for p in json.load(open("scripts/session-bench/tiers.json"))["packages"]]' |
while read -r spec; do
  name="${spec%@*}"
  npm install --prefix "$root/ext/$(printf %s "$name" | tr '/@' '__')" --ignore-scripts --legacy-peer-deps \
    --no-audit --no-fund --save-exact "$spec" || exit 1
done
```

Run both suites and generate the tables. Reruns skip passing batches with matching settings. Use a new suite name after a failed batch or a change to the run settings.

```sh
cd scripts/session-bench
python3 bench.py suite main --plan 'none:20,50,100,200,400;couple:20,50,100;few:20,50;many:20;all:20' \
  --rounds 3 --memory-max 50G
python3 bench.py suite startup --plan 'none:1;couple:1;few:1;many:1;all:1' --rounds 20 --speed 0 --cooldown 0.5
python3 report.py ../../docs/benchmarks/data/results.json "$root/results/main" "$root/results/startup"
```

To repeat one larger batch, set the session count and choose a harness. Omit `--sync-start` for normal replay. The synchronized run needs enough memory for every session at once.

```sh
python3 bench.py suite scale --harnesses pi-rust --sessions 2000 --rounds 1 \
  --tiers none --cpu-weight 100 --memory-max 42G --sync-start
```

Normal and synchronized runs can share a suite name. `suite.json` records the first invocation. Each batch’s `result.json` records its own settings.

Other commands in `scripts/session-bench/`:

- `python3 -m unittest -q` runs the tests.
- `python3 bench.py screen <file>` tests each package separately in both harnesses. List one `name@version` per line in download order.
- `python3 bench.py record <task>` makes live Anthropic requests using the login in `~/.pi/agent/auth.json`. Replay needs no credentials.

## Data

- [Results](data/results.json): batches keyed by `<suite>/<harness>/<tier>/<sessions>`. Each `sessions_detail` row lists the task, cgroup peak and harness RSS in KiB, then CPU time, time to first request and duration in seconds.
- [Larger batches](data/scale.json): one record per run. `scale` uses normal replay and `sync` waits for all first requests. Memory is in MiB and times are in seconds. These results predate the interrupted-stream check. `report.py` does not export this file.
- [Extension checks](data/screen.json): pass counts, failures, timing, peak memory and stderr for each package. These checks ran without a warm-up, so peaks include the first read of package files.
