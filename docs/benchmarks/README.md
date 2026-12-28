# Benchmarks

Created 2026-12-28.

pi-rust and Node pi ran the same four recorded coding sessions, from 20 to 400 at a time, with no extensions and with 2, 6, 24 and 56 npm extension packages. A local provider replayed replies that Claude Sonnet 5.6 gave in real sessions, so both harnesses made the same requests and the same tool calls. Each session ran in its own sandbox and cgroup, and the kernel recorded its peak memory and CPU time.

This report replaces the earlier exploratory run of 20 sessions with real provider requests.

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

No extensions. Each value is the median of three rounds. "Peak memory of all sessions" is the kernel's high-water mark for the cgroup that held all 100 sessions. All other memory and CPU values are per session; [Measurement](#measurement) has the sources.

Without extensions, 100 pi-rust sessions peaked at 1,716 MiB, a fifth of Node pi's 8,683 MiB. A pi-rust session peaked at 25.5 MiB with its sandbox and tool processes, and used 0.18 s of CPU. A Node pi session peaked at 102.9 MiB and used 0.68 s. The batches took about as long, 23.7 s and 26.3 s, because most of that time is the recorded model. Starting 100 Node pi processes at once kept the 14 session CPUs busy, so their first requests came after 2.4 s, against 0.27 s for pi-rust.

All 6,300 sessions of the main suite passed the checks in [Synthetic provider](#synthetic-provider).

## Peak memory of 20 sessions with extensions

| Extensions | Pi Rust 0.13.38 | Node Pi 1.12.0 |
| --- | ---: | ---: |
| None | 383 | 1,762 |
| 2 | 4,593 | 7,780 |
| 6 | 5,483 | 15,861 |
| 24 | 8,512 | 21,903 |
| 56 | 13,633 | 28,249 |

Peak memory of all 20 sessions in MiB, median of three rounds. The extensions are the most downloaded npm packages that load in both harnesses; see [Extensions](#extensions).

Extensions take most of the memory in both harnesses. The two most downloaded packages, `pi-mcp-adapter` and `billion-context`, raised a pi-rust session from 26 to 247 MiB and a Node pi session from 105 to 389 MiB. pi-rust runs extensions in an embedded QuickJS engine in each process. In every batch, 86 to 98 percent of the peak was anonymous memory, not file cache.

With extensions, Node pi used 1.7 to 2.9 times the memory of pi-rust, against 4.6 times without. Loading extensions also costs CPU. With all 56, a session used 7.6 s of CPU in pi-rust and 36.0 s in Node pi, and the first request came after 10.1 s and 50.6 s.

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

"Turn gap" is the time from the end of a reply to the next request: the harness handles the reply, runs the tools and sends the results.

## Scale

Peak memory of all sessions, median of three rounds, with the lowest and highest round. Each tier ran up to the largest count at which Node pi fits in the 50 GiB memory limit of a batch.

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

Memory grew in a straight line with the number of sessions. Without extensions, each pi-rust session added about 16 MiB, and each Node pi session about 86 MiB up to 200 sessions. At 400 sessions, Node pi's sessions waited up to 15.5 s for a CPU before their first request, so they reached their peaks at different times and the batch peak grew less. pi-rust sent all 400 first requests within 1.3 s.

## Startup and CPU of one session

One session at a time, 20 runs per row, with instant replies. "First request" is the time from launch to the provider's receipt of the first request, so it covers process start, extension loading and building the request. CPU and peak memory come from the session's cgroup and include the `fix-test` task's tools.

| Extensions | Pi Rust first request (s) | Node Pi first request (s) | Pi Rust CPU (s) | Node Pi CPU (s) | Pi Rust peak (MiB) | Node Pi peak (MiB) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| None | 0.025 (0.021–0.032) | 0.259 (0.255–0.268) | 0.118 | 0.520 | 27 | 113 |
| 2 | 0.581 (0.573–0.661) | 1.881 (1.851–1.917) | 1.147 | 3.071 | 290 | 440 |
| 6 | 0.961 (0.947–0.993) | 4.218 (4.164–4.337) | 1.849 | 6.639 | 362 | 709 |
| 24 | 1.404 (1.389–1.463) | 11.346 (11.149–12.442) | 3.296 | 16.037 | 454 | 995 |
| 56 | 3.290 (3.259–3.397) | 22.872 (22.510–23.311) | 6.540 | 31.636 | 726 | 1,697 |

Alone, a pi-rust session sent its first request 25 ms after launch, and a Node pi session after 259 ms. In every tier, extensions added more startup time in Node pi than in pi-rust. With all 56 packages, the first request came after 3.3 s in pi-rust and 22.9 s in Node pi, and the session used 6.5 s and 31.6 s of CPU. In round 11, other work used 7.5 to 9 cores for a short time. It gave the highest value of two ranges: pi-rust with 2 extensions and Node pi with 24.

## Workload

Four tasks, each a small Python project with a prompt and a check script, in [`scripts/session-bench/tasks/`](../../scripts/session-bench/tasks/). Claude Sonnet 5.6 subagents with high thinking wrote them.

| Task | Prompt | Requests | Tool calls | Recorded length (s) |
| --- | --- | ---: | ---: | ---: |
| `fix-test` | Find why two tests fail and fix the library code. | 4 | 4 | 10.0 |
| `explore` | Name the function, config key and default of a rate limit, without changing files. | 3 | 9 | 10.4 |
| `feature` | Add `--format json` to a CLI subcommand, with a test. | 4 | 3 | 12.9 |
| `refactor` | Rename a function used in five places, add a keyword argument, and keep its behavior. | 4 | 3 | 23.6 |

Claude Sonnet 5.6 with high thinking then ran each task once in upstream Node pi 1.12.0, through a proxy that saved every request and every server-sent event with its time. Each recording passed its check script. The recordings are in [`scripts/session-bench/traces/`](../../scripts/session-bench/traces/). Session `n` of a batch runs task `n mod 4`, so a batch of 100 runs each task 25 times.

## Synthetic provider

[`provider.py`](../../scripts/session-bench/provider.py) serves the Anthropic Messages API on the loopback interface. It replays the recorded events of a task at their recorded times, so each reply starts and streams as it did from the real model. A session's API key names its task, and the number of assistant messages in a request picks the reply.

The provider checks each request against the recording: the earlier tool calls in the conversation, and the IDs and error flags of the tool results. A session counts only when all of these hold:

- Its exit code is 0.
- It made exactly the recorded requests, and each one passed the provider's checks.
- Its output has the recorded final answer.
- The task's check script passes on its project afterwards.

The provider does not compare the text of tool results. It can differ between harnesses, for example in the timing line of a test run.

## Isolation

- **Network:** a network namespace with only the loopback interface. The harnesses could reach the provider and nothing else: no real model, update check or telemetry.
- **Sandbox:** each session ran in bubblewrap with its own PID, IPC, UTS and cgroup namespaces. The real `/home`, `/tmp` and `/run` were hidden. The session had a new home with only `models.json` and its own copy of the project. The harness builds, Node.js and the extension packages were mounted read-only.
- **Flags:** both harnesses ran in print mode with `--no-extensions --no-mcp --no-skills --no-prompt-templates --no-themes`, and with `-e` for each extension package of the tier. Context files and session saving stayed on, as in a normal run.
- **CPU:** the provider ran on CPU 0, the supervisor on CPU 1 and the sessions on CPUs 2 to 15. The benchmark's cgroup had a CPU weight of 10,000, so the machine's other work yielded to the sessions.
- **Memory:** swap was off for the sessions, and each batch of the main suite had a memory limit of 50 GiB.
- **Order:** the order of the configurations was shuffled in each round. Before the first batch of a configuration, four unmeasured sessions read its files into the page cache.

## Measurement

| Value | Source |
| --- | --- |
| Peak memory of all sessions | `memory.peak` of the cgroup that held every session of a batch: the kernel's high-water mark, with no sampling. It counts process memory, files written during the run, and kernel memory. |
| Peak memory per session | `memory.peak` of the session's own cgroup: the harness, the sandbox, and the `bash` and `python3` processes that tools start. The median over the sessions of a batch. |
| Peak RSS of the harness process | `VmHWM` from `/proc/<pid>/status`, the high-water mark that the kernel keeps for the `pi` or `node` process, read every 250 ms. RSS includes the pages of the program files. A cgroup charges those only to the warm-up session that read them first, so this value can be larger than the session's peak. |
| Peak summed PSS and RSS | The highest sums of `Pss` and `Rss` from `/proc/<pid>/smaps_rollup` over all session processes, read every 250 ms from before the first launch. PSS divides shared pages between the processes that map them. RSS counts them once per process, as the earlier report did. |
| CPU time per session | `usage_usec` in `cpu.stat` of the session's cgroup, tools included. |
| Time to first request | From the launch of the session to the provider's receipt of its first request. With many sessions this includes waiting for a CPU. |
| Batch elapsed time | From the first launch to the last exit. Most of it is the recorded model time. |

## Extensions

[`tiers.json`](../../scripts/session-bench/tiers.json) lists the packages of each tier. The candidates were the 70 most downloaded npm packages with the `pi-package` keyword that declare `pi.extensions`, from `scripts/compare-npm-extensions.mjs --top 70` on December 28, 2026. Each package ran alone through all four tasks in both harnesses. A package joined the tiers when every session passed in both. The tiers take the passing packages in download order: the first 2, 6 and 24, and all 56 that load together.

Of the 70 packages, 14 were left out:

| Download rank | Package | Reason |
| ---: | --- | --- |
| 6 | `context-mode` | pi-rust only: its hook stops every bash call with NODE_TOO_OLD, because QuickJS reports Node v22.12.0. |
| 14 | `pi-deltabox` | Changes tool results in both harnesses, so the recorded session cannot replay. |
| 17 | `@onkernel/browser-loop` | pi-rust only: needs the native addon sharp, which QuickJS cannot load. |
| 28 | `pi-lens` | Changes tool results in both harnesses, so the recorded session cannot replay. |
| 34 | `@gotgenes/pi-permission-system` | Changes tool results in both harnesses, so the recorded session cannot replay. |
| 36 | `pi-memory` | Adds model requests in both harnesses. |
| 45 | `holyagent` | Changes tool results in both harnesses, so the recorded session cannot replay. |
| 51 | `@quintinshaw/pi-dynamic-workflows` | pi-rust only: print mode prints nothing, so the final answer is missing. |
| 53 | `gentle-pi` | pi-rust fails to load its pi-pretty.ts; Node pi changes tool results. |
| 54 | `@gotgenes/pi-subagents` | Registers subagent tools that pi-subagents and @tintinweb/pi-subagents also register, so Node pi refuses to start with all three. pi-rust starts. |
| 56 | `@cratis/pi` | Changes tool results in both harnesses, so the recorded session cannot replay. |
| 61 | `pi-kiro-api` | Fails to load in both harnesses without KIRO_API_KEY. |
| 66 | `@amaster.ai/pi-video-gen` | pi-rust only: needs the native addon sharp, which QuickJS cannot load. |
| 68 | `@czottmann/pi-automode` | Adds model requests in both harnesses. |

## Environment

- AWS m9g.4xlarge: 16 Arm Neoverse-V3 cores, 64 GB of memory. Ubuntu 24.04.5 with Linux 7.0, cgroup v2, ext4 on NVMe.
- pi-rust 0.13.38, the `aarch64-unknown-linux-musl` release archive, checked against its `SHA256SUMS`.
- Node pi 1.12.0 (`@earendil-works/pi-coding-agent`) on Node.js 24.19.0.
- Extensions on pi-rust ran on its default QuickJS engine. On Node pi they ran on Node.js.
- The machine was shared. Other work, mostly a monitoring agent, used a median of 1.7 of the 14 session CPUs during the batches of the main suite, and at most 2.0. The CPU weight above gave the sessions priority.

## Run it

You need Linux with cgroup v2 and a systemd user manager, bubblewrap, Python 3.12 or later, Node.js 22 or later, and `sudo` for the network namespace. On Ubuntu 24.04 and later, bubblewrap also needs an AppArmor profile that allows user namespaces:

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

Stage the harnesses and the extension packages in `~/bench/session-bench` (`SESSION_BENCH_ROOT` changes it):

```sh
root=~/bench/session-bench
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

Run the suites and print the tables. A suite skips batches that already have results, so it can resume:

```sh
cd scripts/session-bench
python3 bench.py suite main --plan 'none:20,50,100,200,400;couple:20,50,100;few:20,50;many:20;all:20' \
  --rounds 3 --memory-max 50G
python3 bench.py suite startup --plan 'none:1;couple:1;few:1;many:1;all:1' --rounds 20 --speed 0 --cooldown 0.5
python3 report.py ../../docs/benchmarks/data/results.json "$root/results/main" "$root/results/startup"
```

`python3 bench.py screen <file>` runs each package of a `name@version` list alone in both harnesses. `python3 bench.py record <task>` records a task again with the Anthropic login in `~/.pi/agent/auth.json`; it copies only the access token. `python3 -m unittest -q` tests the provider and the trace builder.

## Limits

- The four tasks are short. Real sessions run longer, and the conversation grows, so memory late in a long session is not measured here.
- Print mode only. The terminal interface, RPC mode and interactive rendering were not measured.
- One machine and one architecture. Absolute times depend on the machine, and the machine was shared.
- Extensions ran with default settings and no network. Extensions that call services at startup failed fast offline, which can make them cheaper than they are with a network.
- "Peak memory of all sessions" counts the page cache of files that the sessions wrote, such as session files and Python bytecode, and kernel memory such as page tables.
- The extensions are the most downloaded ones that replay in both harnesses. Packages that change tool results or add model requests could not take part.

## Data

[`data/results.json`](data/results.json) has every batch: the summary values in MiB and seconds, and for each session its task, cgroup peak, harness peak RSS, CPU time, time to first request and length, in KiB and seconds. Keys are `<suite>/<harness>/<tier>/<sessions>`. [`data/screen.json`](data/screen.json) has the result of each package alone: valid sessions, problems, median session length, largest session peak and new stderr lines, for each harness. Its peaks include the first read of the package files, because the screen ran no warm-up.
