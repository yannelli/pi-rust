"""Command line of the session benchmark. See docs/benchmarks/README.md."""
import argparse
import atexit
import json
import os
import random
import resource
import shutil
import subprocess
import sys
import threading
import time
from http.server import ThreadingHTTPServer
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import batch  # noqa: E402
import provider  # noqa: E402
import sandbox as S  # noqa: E402
import traces  # noqa: E402

TASKS = ['fix-test', 'explore', 'feature', 'refactor']
NETNS = 'session-bench'
PROVIDER_CPU, SUPERVISOR_CPU = '0', 1
SESSION_CPUS = f'2-{os.cpu_count() - 1}'


def isolate(cpu_weight: int = 10000):
    """Re-runs this command in a loopback-only network namespace and a delegated cgroup scope, as the
    current user. Returns only inside the isolated process."""
    if os.environ.get('SESSION_BENCH_ISOLATED') == '1':
        return
    netns = Path('/run/netns') / NETNS
    if not netns.exists():
        subprocess.run(['sudo', '-n', 'ip', 'netns', 'add', NETNS], check=True)
    subprocess.run(['sudo', '-n', 'ip', 'netns', 'exec', NETNS, 'ip', 'link', 'set', 'lo', 'up'], check=True)
    env = {'SESSION_BENCH_ISOLATED': '1', 'HOME': str(Path.home()), 'PATH': os.environ['PATH'],
           'SESSION_BENCH_ROOT': str(S.ROOT), 'LANG': 'C.UTF-8'}
    command = ['systemd-run', '--user', '--scope', '--quiet', '-p', 'Delegate=yes', '-p', f'CPUWeight={cpu_weight}', '--',
               'sudo', '-n', 'nsenter', f'--net={netns}', '-S', str(os.getuid()), '-G', str(os.getgid()),
               '/usr/bin/env', '-i', *[f'{k}={v}' for k, v in env.items()],
               '/usr/bin/python3', str(Path(__file__).resolve()), *sys.argv[1:]]
    raise SystemExit(subprocess.run(command).returncode)


def load_tiers() -> dict[str, list[str]]:
    tiers = json.loads((S.BENCH_DIR / 'tiers.json').read_text())
    paths = {p['name']: p['path'] for p in tiers['packages']}
    return {name: [paths[package] for package in packages] for name, packages in tiers['tiers'].items()}


def start_provider(cgroups: S.Cgroups, out: Path, speed: float, sync_size: int = 0) -> tuple[int, Path]:
    log, ready = out / 'provider.jsonl', out / 'provider.port'
    group = cgroups.group('provider')
    argv = S.launch_prefix(group, PROVIDER_CPU) + ['/usr/bin/python3', str(S.BENCH_DIR / 'provider.py'), 'serve', '0',
                                                   str(S.BENCH_DIR / 'traces'), str(speed), str(log), str(ready), str(sync_size)]
    ready.unlink(missing_ok=True)
    process = subprocess.Popen(argv, stdout=open(out / 'provider.out', 'w'), stderr=subprocess.STDOUT)
    atexit.register(process.terminate)
    while not ready.exists() or not ready.read_text():
        time.sleep(0.05)
    return int(ready.read_text()), log


def package_path(spec: str) -> tuple[str, str, str]:
    """name, version and sandbox path of an installed `name@version`."""
    name, version = spec.rsplit('@', 1)
    return name, version, f"/opt/ext/{name.replace('/', '_').replace('@', '_')}/node_modules/{name}"


def stderr_lines(batch_dir: Path) -> set[str]:
    lines = set()
    for path in (batch_dir / 'logs').glob('*.err'):
        lines |= {line.strip() for line in path.read_text(errors='replace').splitlines() if line.strip()}
    return lines


def cmd_screen(args):
    """Runs each package alone through every task in each harness with instant replies."""
    isolate()
    out = S.ROOT / 'screen'
    out.mkdir(parents=True, exist_ok=True)
    cgroups = S.Cgroups()
    cgroups.setup()
    os.sched_setaffinity(0, {SUPERVISOR_CPU})
    port, log = start_provider(cgroups, out, 0)
    trace_set = provider.load_traces(S.BENCH_DIR / 'traces')
    results_path = out / 'screen.json'
    results = json.loads(results_path.read_text()) if results_path.exists() else {}
    specs = [line.strip() for line in open(args.packages) if line.strip()]
    harness_names = args.harnesses.split(',')

    def screen(label: str, extensions: list[str], harness: str) -> dict:
        batch_id = f"screen-{label.replace('/', '_').replace('@', '_')}-{harness}"
        if (out / batch_id).exists():
            shutil.rmtree(out / batch_id)
        spec = {'id': batch_id, 'harness': harness, 'tier': label, 'extensions': extensions, 'tasks': TASKS,
                'sessions': len(TASKS), 'cpus': SESSION_CPUS, 'speed': 0, 'memory_max': '16G'}
        summary = batch.run(spec, cgroups, out / batch_id, log, port, trace_set, check_task)
        records = json.loads((out / batch_id / 'result.json').read_text())['records']
        return {'valid': summary['valid'], 'sessions': summary['sessions'],
                'problems': sorted({p for r in records for p in r['problems']})[:5],
                'seconds': sorted(r['seconds'] for r in records)[len(records) // 2],
                'peak_mib': round(max(r['cgroup_peak_kib'] for r in records) / 1024, 1),
                'stderr': sorted(stderr_lines(out / batch_id))}

    baseline = {h: screen('baseline', [], h) for h in harness_names}
    results['baseline'] = baseline
    for rank, spec in enumerate(specs, 1):
        name, version, path = package_path(spec)
        if name in results and not args.again:
            continue
        entry = {'rank': rank, 'version': version, 'path': path}
        for harness in harness_names:
            entry[harness] = screen(name, [path], harness)
            entry[harness]['stderr'] = [l for l in entry[harness]['stderr'] if l not in baseline[harness]['stderr']]
        results[name] = entry
        results_path.write_text(json.dumps(results, indent=1))
        verdict = ' '.join(f"{h} {entry[h]['valid']}/{entry[h]['sessions']} {entry[h]['seconds']}s {entry[h]['peak_mib']}MiB"
                           f"{' stderr' if entry[h]['stderr'] else ''}" for h in harness_names)
        print(f'{rank:2d} {name}: {verdict}', flush=True)


def parse_plan(text: str) -> dict[str, list[int]]:
    """'none:20,100;couple:20' -> {'none': [20, 100], 'couple': [20]}"""
    return {tier: list(map(int, counts.split(','))) for tier, counts in (part.split(':') for part in text.split(';'))}


def pending_batches(args, out: Path, configs: list[tuple[str, str, int]], tiers: dict[str, list[str]]) -> list[dict]:
    manifest = out / 'suite.json'
    if manifest.exists():
        previous = json.loads(manifest.read_text())
        settings = ('cpu_weight', 'memory_max', 'speed', 'seed', 'cooldown')
        if previous.get('session_cpus') != SESSION_CPUS or any(
                previous.get('args', {}).get(k) != getattr(args, k) for k in settings):
            raise SystemExit('suite settings changed; choose a new suite name')

    order = random.Random(args.seed)
    pending = {}
    prefix = 'sync-' if args.sync_start else ''
    for round_number in range(1, args.rounds + 1):
        order.shuffle(configs)
        for harness, tier, sessions in configs:
            batch_id = f'{prefix}r{round_number}-{harness}-{tier}-{sessions}'
            spec = {'id': batch_id, 'harness': harness, 'tier': tier, 'sessions': sessions, 'extensions': tiers[tier],
                    'tasks': TASKS, 'cpus': SESSION_CPUS, 'speed': args.speed, 'memory_max': args.memory_max,
                    'cpu_weight': args.cpu_weight, 'sync_start': args.sync_start}
            result = out / batch_id / 'result.json'
            if not result.exists():
                pending[batch_id] = spec
                continue
            cached = json.loads(result.read_text())
            if cached.get('spec') != spec:
                raise SystemExit(f'{batch_id}: incompatible batch settings; choose a new suite name')
            if cached.get('summary', {}).get('valid') != sessions:
                raise SystemExit(f'{batch_id}: cached batch failed; choose a new suite name')
    return list(pending.values())


def cmd_suite(args):
    """Runs every harness, tier and session count for some rounds, in a shuffled order each round."""
    isolate(args.cpu_weight)
    out = S.ROOT / 'results' / args.name
    out.mkdir(parents=True, exist_ok=True)
    plan = parse_plan(args.plan) if args.plan else {t: list(map(int, args.sessions.split(','))) for t in args.tiers.split(',')}
    configs = [(h, t, n) for h in args.harnesses.split(',') for t, counts in plan.items() for n in counts]
    counts = {n for _, _, n in configs}
    if args.sync_start and (len(counts) != 1 or min(counts) < 1):
        raise SystemExit('--sync-start requires a single positive session count')
    batches = pending_batches(args, out, configs, load_tiers())
    if not batches:
        return
    cgroups = S.Cgroups()
    cgroups.setup()
    os.sched_setaffinity(0, {SUPERVISOR_CPU})
    trace_set = provider.load_traces(S.BENCH_DIR / 'traces')
    # The replay provider may hold a connection for every session at once.
    soft, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
    needed = max(counts) + 64
    if soft < needed:
        if hard < needed:
            raise SystemExit(f'suite requires a file descriptor limit of at least {needed}')
        resource.setrlimit(resource.RLIMIT_NOFILE, (needed, hard))
    port, log = start_provider(cgroups, out, args.speed, counts.pop() if args.sync_start else 0)
    manifest = out / 'suite.json'
    if not manifest.exists():
        manifest.write_text(json.dumps({'args': vars(args) | {'run': None}, 'session_cpus': SESSION_CPUS,
                                        'started': time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime())}))
    warmed = set()
    for spec in batches:
        harness, tier, batch_id = spec['harness'], spec['tier'], spec['id']
        # A batch that was cut off starts over.
        shutil.rmtree(out / batch_id, ignore_errors=True)
        if (harness, tier) not in warmed:
            warm_id = f'warm-{harness}-{tier}'
            shutil.rmtree(out / warm_id, ignore_errors=True)
            warm = batch.run(spec | {'id': warm_id, 'sessions': len(TASKS), 'sync_start': False}, cgroups,
                             out / warm_id, log, port, trace_set, check_task)
            print(f"warm {harness} {tier}: {warm['valid']}/{warm['sessions']} valid", flush=True)
            warmed.add((harness, tier))
        summary = batch.run(spec, cgroups, out / batch_id, log, port, trace_set, check_task)
        mib = lambda kib: round((kib or 0) / 1024)
        print(f"{batch_id}: {summary['valid']}/{spec['sessions']} valid, {summary['elapsed_seconds']} s, "
              f"peak {mib(summary['batch_peak_kib'])} MiB, PSS {mib(summary['peak_pss_kib'])} MiB, "
              f"RSS {mib(summary['peak_rss_kib'])} MiB, CPU {summary['batch_cpu_seconds']} s", flush=True)
        time.sleep(args.cooldown)


def load_task(name: str) -> tuple[Path, dict, str]:
    task_dir = S.BENCH_DIR / 'tasks' / name
    return task_dir, json.loads((task_dir / 'task.json').read_text()), (task_dir / 'prompt.txt').read_text().strip()


def check_task(task_dir: Path, workdir: Path) -> tuple[bool, str]:
    result = subprocess.run(['/usr/bin/python3', str(task_dir / 'check.py'), str(workdir)],
                            capture_output=True, text=True, timeout=120)
    return result.returncode == 0, (result.stdout + result.stderr).strip()[-300:]


def cmd_record(args):
    """Runs one task on upstream Node pi with the real model behind the recording proxy."""
    task_dir, task, prompt = load_task(args.task)
    out = S.ROOT / 'recordings' / args.task / time.strftime('%Y%m%dT%H%M%S')
    out.mkdir(mode=0o700, parents=True)
    provider.RecordHandler.out_dir = out / 'requests'
    provider.RecordHandler.out_dir.mkdir()
    server = ThreadingHTTPServer(('127.0.0.1', 0), provider.RecordHandler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    port = server.server_address[1]
    login = dict(json.loads((Path.home() / '.pi/agent/auth.json').read_text())[args.auth_from])
    # Never let a recording rotate the original refresh token.
    login['refresh'] = 'session-bench-no-refresh'
    auth = json.dumps({'anthropic': login}).encode()
    home = out / 'home'
    S.prepare_home(home, task_dir, {'providers': {'anthropic': {'baseUrl': f'http://127.0.0.1:{port}'}}})
    harness = S.harnesses()['node-pi']
    argv = S.bwrap(home, S.agent_argv(harness, 'anthropic', prompt, []), auth_from_stdin=True)
    started = time.monotonic()
    with open(out / 'stdout.txt', 'w') as stdout, open(out / 'stderr.txt', 'w') as stderr:
        code = subprocess.run(argv, stdout=stdout, stderr=stderr, input=auth, timeout=1800).returncode
    seconds = round(time.monotonic() - started, 1)
    passed, detail = check_task(task_dir, home / 'work')
    print(f'{args.task}: exit {code}, {seconds} s, check {"passed" if passed else "failed"}: {detail}', flush=True)
    meta = {'model': S.MODEL, 'thinking': 'high', 'recorded_with': f'{harness.label} {harness.version}',
            'recorded_at': time.strftime('%Y-%m-%d', time.gmtime()), 'wall_seconds': seconds}
    trace = traces.build(out / 'requests', task, meta)
    summary = f"{len(trace['turns'])} requests, tools {trace['tool_calls']}"
    print(f'{args.task}: {summary}', flush=True)
    if code != 0 or not passed:
        raise SystemExit(f'{args.task}: not saved, the session failed')
    target = S.BENCH_DIR / 'traces' / f'{args.task}.json'
    target.parent.mkdir(exist_ok=True)
    target.write_text(json.dumps(trace, indent=1))
    print(f'{args.task}: saved {target}', flush=True)


def main():
    parser = argparse.ArgumentParser(prog='session-bench')
    commands = parser.add_subparsers(dest='command', required=True)
    record = commands.add_parser('record', help='record one task with the real model')
    record.add_argument('task', choices=TASKS)
    record.add_argument('--auth-from', default='anthropic', help='login to use from ~/.pi/agent/auth.json')
    record.set_defaults(run=cmd_record)
    screen = commands.add_parser('screen', help='run each extension package alone')
    screen.add_argument('packages', help='file with one name@version per line, most downloaded first')
    screen.add_argument('--harnesses', default='pi-rust,node-pi')
    screen.add_argument('--again', action='store_true')
    screen.set_defaults(run=cmd_screen)
    suite = commands.add_parser('suite', help='run batches in the isolated sandbox')
    suite.add_argument('name', help='results directory name')
    suite.add_argument('--harnesses', default='pi-rust,node-pi')
    suite.add_argument('--tiers', default='none')
    suite.add_argument('--sessions', default='100', help='comma-separated session counts')
    suite.add_argument('--plan', help="session counts per tier, such as 'none:20,100;couple:20'")
    suite.add_argument('--rounds', type=int, default=3)
    suite.add_argument('--speed', type=float, default=1.0, help='replay speed; 0 replays without delays')
    suite.add_argument('--sync-start', action='store_true', help='wait for every first request before replaying replies')
    suite.add_argument('--seed', type=int, default=20261228)
    suite.add_argument('--cooldown', type=float, default=10.0)
    suite.add_argument('--memory-max', default='48G', help='memory.max of each batch cgroup')
    suite.add_argument('--cpu-weight', type=int, default=10000, help='systemd scope CPU weight; 100 is normal priority')
    suite.set_defaults(run=cmd_suite)
    args = parser.parse_args()
    args.run(args)


if __name__ == '__main__':
    main()
