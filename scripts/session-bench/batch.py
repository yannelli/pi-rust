"""One batch: N concurrent sandboxed sessions of one harness and extension tier against the replay provider.

Memory comes from the kernel where it can: `memory.peak` of the batch cgroup and of each session cgroup,
and VmHWM, the peak RSS that the kernel keeps for the harness process. A sampler that starts before the
first launch reads VmHWM and adds up the RSS and PSS of the session processes.
"""
import json
import os
import shutil
import subprocess
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
from pathlib import Path

import provider
import sandbox as S

SAMPLE_SECONDS = 0.25
SESSION_TIMEOUT = 1200


@dataclass
class Session:
    number: int
    task: str
    key: str
    home: Path
    cgroup: Path
    process: subprocess.Popen | None = None
    launched: float = 0.0
    ended: float | None = None
    status: int | None = None
    harness_hwm_kib: int = 0
    cgroup_peak_kib: int = 0
    cgroup_cpu_usec: int = 0
    oom_kills: int = 0
    log: list = field(default_factory=list)


HARNESS_COMMANDS = {'pi', 'node'}


def harness_hwm(pid: str) -> int:
    """VmHWM of a harness process; 0 for tool processes such as bash and python3."""
    try:
        status = Path(f'/proc/{pid}/status').read_text()
    except (FileNotFoundError, ProcessLookupError):
        return 0
    fields = dict(line.split(':', 1) for line in status.splitlines() if ':' in line)
    if fields.get('Name', '').strip() not in HARNESS_COMMANDS:
        return 0
    return int(fields.get('VmHWM', '0 kB').split()[0])


def busy_jiffies(cpus: set[int]) -> int:
    """Busy time of the given CPUs from /proc/stat, in clock ticks."""
    total = 0
    for line in Path('/proc/stat').read_text().splitlines():
        name, *fields = line.split()
        if name.startswith('cpu') and name[3:].isdigit() and int(name[3:]) in cpus:
            user, nice, system, idle, iowait, irq, softirq, steal = map(int, fields[:8])
            total += user + nice + system + irq + softirq + steal
    return total


def cpu_list(spec: str) -> set[int]:
    first, _, last = spec.partition('-')
    return set(range(int(first), int(last or first) + 1))


def smaps(pid: str) -> tuple[int, int]:
    rss = pss = 0
    try:
        with open(f'/proc/{pid}/smaps_rollup') as rollup:
            for line in rollup:
                if line.startswith('Rss:'):
                    rss = int(line.split()[1])
                elif line.startswith('Pss:'):
                    pss = int(line.split()[1])
    except (FileNotFoundError, ProcessLookupError, PermissionError):
        pass
    return rss, pss


class Sampler(threading.Thread):
    def __init__(self, batch_cgroup: Path, sessions: list[Session], start: float):
        super().__init__(daemon=True)
        self.cgroup, self.sessions, self.start_time = batch_cgroup, sessions, start
        self.samples, self.stopping = [], threading.Event()

    def run(self):
        while not self.stopping.is_set():
            began = time.monotonic()
            stat = S.read_flat(self.cgroup, 'memory.stat')
            live = [s for s in self.sessions if s.launched and s.ended is None]
            rss = pss = processes = 0
            for session in live:
                try:
                    pids = (session.cgroup / 'cgroup.procs').read_text().split()
                except FileNotFoundError:
                    continue
                processes += len(pids)
                for pid in pids:
                    a, b = smaps(pid)
                    rss += a
                    pss += b
                    session.harness_hwm_kib = max(session.harness_hwm_kib, harness_hwm(pid))
            self.samples.append({
                't': round(began - self.start_time, 3), 'sweep': round(time.monotonic() - began, 3),
                'active': len(live), 'processes': processes, 'rss_kib': rss, 'pss_kib': pss,
                'current_kib': S.read_kib(self.cgroup, 'memory.current'),
                'anon_kib': stat['anon'] // 1024, 'file_kib': stat['file'] // 1024,
                'kernel_kib': stat.get('kernel', 0) // 1024})
            self.stopping.wait(max(0.0, SAMPLE_SECONDS - (time.monotonic() - began)))


def reap(sessions: dict[int, Session], done: threading.Event):
    """Records the exit time and status of every session as soon as it exits."""
    def wait_for(pid: int, session: Session):
        # Wait on this PID only: waiting on any child would also take the status of a `check.py` run.
        _, status = os.waitpid(pid, 0)
        session.ended = time.monotonic()
        session.status = os.waitstatus_to_exitcode(status)
        session.process.returncode = session.status

    waiters = [threading.Thread(target=wait_for, args=item, daemon=True) for item in sessions.items()]
    for waiter in waiters:
        waiter.start()
    for waiter in waiters:
        waiter.join()
    done.set()


def validate(session: Session, trace: dict, task_dir: Path, stdout: str, check, *, sync_start: bool = False) -> list[str]:
    problems = []
    if session.status != 0:
        problems.append(f'exit {session.status}')
    turns = [e for e in session.log if e.get('status') == 200]
    if len(turns) != len(trace['turns']) or len(session.log) != len(turns):
        problems.append(f'{len(session.log)} requests ({len(turns)} served), trace has {len(trace["turns"])}')
    elif sorted(e['turn'] for e in turns) != list(range(len(turns))):
        problems.append('served turns do not match the trace')
    elif sync_start and not any(e['turn'] == 0 and 'gate_seconds' in e for e in turns):
        problems.append('first reply did not pass the start gate')
    problems += [f"provider {e['status']}: {e['error']}" for e in session.log if 'error' in e]
    problems += [p for e in session.log for p in e.get('problems', [])]
    if trace['final_text'].strip()[:200] not in stdout:
        problems.append('final answer missing from stdout')
    passed, detail = check(task_dir, session.home / 'work')
    if not passed:
        problems.append(f'check: {detail}')
    return problems


def run(spec: dict, cgroups: S.Cgroups, out: Path, provider_log: Path, port: int, traces: dict, check) -> dict:
    """spec: id, harness, tier, extensions (sandbox paths), sessions, tasks, cpus, speed."""
    harness = S.harnesses()[spec['harness']]
    out.mkdir(parents=True)
    batch_cgroup = cgroups.group(spec['id'], parent_of_groups=True, memory_max=spec.get('memory_max'))
    sessions = []
    for number in range(1, spec['sessions'] + 1):
        task = spec['tasks'][(number - 1) % len(spec['tasks'])]
        key = provider.session_key(task, f"{spec['id']}-{number:03d}")
        home = out / 'sessions' / f'{number:03d}'
        S.prepare_home(home, S.BENCH_DIR / 'tasks' / task, S.replay_models(port, key))
        sessions.append(Session(number, task, key, home, cgroups.group(spec['id'], f's{number:03d}')))
    (out / 'logs').mkdir()
    log_offset = provider_log.stat().st_size if provider_log.exists() else 0

    by_pid: dict[int, Session] = {}
    session_cpus = cpu_list(spec['cpus'])
    busy_before = busy_jiffies(session_cpus)
    start = time.monotonic()
    sampler = Sampler(batch_cgroup, sessions, start)
    sampler.start()
    time.sleep(SAMPLE_SECONDS * 2)
    for session in sessions:
        prompt = (S.BENCH_DIR / 'tasks' / session.task / 'prompt.txt').read_text().strip()
        argv = S.launch_prefix(session.cgroup, spec['cpus']) + S.bwrap(
            session.home, S.agent_argv(harness, 'bench', prompt, spec['extensions']))
        log = out / 'logs' / f'{session.number:03d}'
        with log.with_suffix('.out').open('w') as stdout, log.with_suffix('.err').open('w') as stderr:
            session.launched = time.monotonic()
            # Keep Popen alive so its cleanup cannot reap early exits during later launches.
            session.process = subprocess.Popen(argv, stdout=stdout, stderr=stderr, stdin=subprocess.DEVNULL)
        by_pid[session.process.pid] = session
    launch_seconds = time.monotonic() - sessions[0].launched
    reaped = threading.Event()
    threading.Thread(target=reap, args=(by_pid, reaped), daemon=True).start()
    if not reaped.wait(SESSION_TIMEOUT):
        for session in sessions:
            if session.ended is None:
                (session.cgroup / 'cgroup.kill').write_text('1')
        reaped.wait(30)
    time.sleep(SAMPLE_SECONDS * 2)
    sampler.stopping.set()
    sampler.join()

    window = time.monotonic() - start
    busy_seconds = (busy_jiffies(session_cpus) - busy_before) / os.sysconf('SC_CLK_TCK')
    batch_peak = S.read_kib(batch_cgroup, 'memory.peak')
    batch_cpu = S.read_flat(batch_cgroup, 'cpu.stat')
    for session in sessions:
        session.cgroup_peak_kib = S.read_kib(session.cgroup, 'memory.peak')
        session.cgroup_cpu_usec = S.read_flat(session.cgroup, 'cpu.stat')['usage_usec']
        session.oom_kills = S.read_flat(session.cgroup, 'memory.events').get('oom_kill', 0)

    with open(provider_log) as log:
        log.seek(log_offset)
        entries = [json.loads(line) for line in log]
    by_session = {s.key.rsplit('.', 1)[1]: s for s in sessions}
    for entry in entries:
        if entry.get('session') in by_session:
            by_session[entry['session']].log.append(entry)

    def judge(session: Session):
        stdout = (out / 'logs' / f'{session.number:03d}.out').read_text()
        return validate(session, traces[session.task], S.BENCH_DIR / 'tasks' / session.task, stdout, check,
                        sync_start=spec.get('sync_start', False))

    with ThreadPoolExecutor(8) as pool:
        verdicts = list(pool.map(judge, sessions))
    S.Cgroups.remove(batch_cgroup)

    def lag(entry: dict, trace: dict) -> float | None:
        """How late the provider sent the last event of a reply, against the recorded time."""
        if entry.get('status') != 200 or not spec['speed']:
            return None
        scheduled = trace['turns'][entry['turn']]['events'][-1][0] / 1000 / spec['speed']
        return entry['done'] - entry.get('gate_seconds', 0) - scheduled

    records = []
    for session, problems in zip(sessions, verdicts):
        requests = sorted(session.log, key=lambda e: e['t'])
        lags = [l for l in (lag(e, traces[session.task]) for e in requests) if l is not None]
        first = requests[0]['t'] - session.launched if requests else None
        gaps = [round(b['t'] - (a['t'] + a.get('done', 0)), 4) for a, b in zip(requests, requests[1:])]
        records.append({
            'number': session.number, 'task': session.task, 'exit': session.status, 'problems': problems,
            'launched': round(session.launched - start, 3), 'seconds': round((session.ended or start) - session.launched, 3),
            'first_request_seconds': round(first, 4) if first is not None else None, 'gaps_seconds': gaps,
            'request_bytes': [e['bytes'] for e in requests],
            'tool_results': [[r['sha256'] for r in e.get('tool_results', [])] for e in requests],
            'cgroup_peak_kib': session.cgroup_peak_kib, 'harness_hwm_kib': session.harness_hwm_kib,
            'cpu_seconds': round(session.cgroup_cpu_usec / 1e6, 4), 'oom_kills': session.oom_kills,
            'provider_lag_seconds': round(max(lags), 4) if lags else None})
    peak_sample = max(sampler.samples, key=lambda s: s['pss_kib'], default={})
    peak_rss_sample = max(sampler.samples, key=lambda s: s['rss_kib'], default={})
    ends = [s.ended for s in sessions if s.ended]
    summary = {
        'id': spec['id'], 'harness': harness.name, 'label': harness.label, 'version': harness.version,
        'tier': spec['tier'], 'extensions': len(spec['extensions']), 'sessions': len(sessions), 'speed': spec['speed'],
        'valid': sum(1 for r in records if not r['problems']), 'launch_seconds': round(launch_seconds, 3),
        'elapsed_seconds': round(max(ends) - sessions[0].launched, 3) if ends else None,
        'batch_peak_kib': batch_peak, 'batch_cpu_seconds': round(batch_cpu['usage_usec'] / 1e6, 3),
        # CPU time that other work used on the session CPUs during the batch, as cores on average.
        'other_cores_on_session_cpus': round(max(0.0, busy_seconds - batch_cpu['usage_usec'] / 1e6) / window, 3),
        'peak_pss_kib': peak_sample.get('pss_kib'), 'peak_rss_kib': peak_rss_sample.get('rss_kib'),
        'active_at_peak_pss': peak_sample.get('active'), 'samples': len(sampler.samples),
        'max_sweep_seconds': max((s['sweep'] for s in sampler.samples), default=None),
        'max_provider_lag_seconds': max((r['provider_lag_seconds'] for r in records
                                         if r['provider_lag_seconds'] is not None), default=None)}
    (out / 'result.json').write_text(json.dumps({'summary': summary, 'spec': spec, 'records': records,
                                                 'samples': sampler.samples}))
    if summary['valid'] == len(sessions):
        shutil.rmtree(out / 'sessions')
    return summary
