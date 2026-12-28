"""Sandboxes and cgroups for benchmark sessions.

Each session gets its own home and project copy, mounted into a bubblewrap sandbox that hides the real
/home, /tmp and /run and has its own PID, IPC, UTS and cgroup namespaces. The harness builds and the
extension packages are mounted read-only under /opt. Each session runs in its own cgroup, so the
kernel records its memory high-water mark and CPU time.
"""
import json
import os
import shutil
from dataclasses import dataclass
from pathlib import Path

BENCH_DIR = Path(__file__).resolve().parent
ROOT = Path(os.environ.get('SESSION_BENCH_ROOT', Path.home() / 'bench/session-bench'))
SANDBOX_HOME = '/home/bench'
SANDBOX_WORK = f'{SANDBOX_HOME}/work'
MODEL = 'claude-sonnet-5-6'
TOOLS = 'read,bash,edit,write,grep,find,ls'
# Everything optional is off, so a tier loads exactly the packages it lists with -e.
COMMON_FLAGS = ['--thinking', 'high', '--tools', TOOLS, '--approve', '--no-extensions', '--no-mcp',
                '--no-skills', '--no-prompt-templates', '--no-themes']


@dataclass(frozen=True)
class Harness:
    name: str
    label: str
    version: str
    command: list[str]


def node_install() -> Path:
    return Path(shutil.which('node')).resolve().parents[1]


def harnesses() -> dict[str, Harness]:
    bundle = next((ROOT / 'pi-rust').iterdir())
    node_pi = ROOT / 'node-pi/node_modules/@earendil-works/pi-coding-agent'
    return {
        'pi-rust': Harness('pi-rust', 'Pi Rust', bundle.name.split('-')[1].lstrip('v'), ['/opt/pi-rust/pi']),
        'node-pi': Harness('node-pi', 'Node Pi', json.loads((node_pi / 'package.json').read_text())['version'],
                           ['/opt/node/bin/node', '/opt/node-pi/node_modules/@earendil-works/pi-coding-agent/dist/bundle/cli.js']),
    }


def mounts() -> list[tuple[Path, str]]:
    return [(next((ROOT / 'pi-rust').iterdir()), '/opt/pi-rust'), (ROOT / 'node-pi', '/opt/node-pi'),
            (node_install(), '/opt/node'), (ROOT / 'ext', '/opt/ext')]


def sandbox_env() -> dict[str, str]:
    return {'HOME': SANDBOX_HOME, 'USER': 'ubuntu', 'PATH': '/opt/node/bin:/usr/local/bin:/usr/bin:/bin',
            'TERM': 'dumb', 'LANG': 'C.UTF-8', 'NO_COLOR': '1', 'TMPDIR': '/tmp', 'PI_OFFLINE': '1',
            'PI_TELEMETRY': '0'}


def bwrap(home: Path, argv: list[str], *, auth_from_stdin: bool = False) -> list[str]:
    command = ['bwrap', '--die-with-parent', '--unshare-all', '--share-net', '--hostname', 'bench',
               '--ro-bind', '/', '/', '--dev', '/dev', '--proc', '/proc']
    for hidden in ('/home', '/tmp', '/run', '/var/tmp', '/mnt', '/media', '/srv', '/opt'):
        command += ['--tmpfs', hidden]
    for source, target in mounts():
        command += ['--ro-bind', str(source), target]
    command += ['--bind', str(home), SANDBOX_HOME, '--chdir', SANDBOX_WORK, '--clearenv']
    if auth_from_stdin:
        # A crash must not leave credentials in the recording directory.
        command += ['--perms', '0600', '--ro-bind-data', '0', f'{SANDBOX_HOME}/.pi/agent/auth.json']
    for key, value in sandbox_env().items():
        command += ['--setenv', key, value]
    return command + ['--'] + argv


def replay_models(port: int, key: str) -> dict:
    model = {'id': MODEL, 'name': 'Claude Sonnet 5.6 (replay)', 'reasoning': True, 'input': ['text', 'image'],
             'contextWindow': 1000000, 'maxTokens': 128000,
             'cost': {'input': 0, 'output': 0, 'cacheRead': 0, 'cacheWrite': 0}}
    return {'providers': {'bench': {'baseUrl': f'http://127.0.0.1:{port}', 'api': 'anthropic-messages',
                                    'apiKey': key, 'models': [model]}}}


def prepare_home(home: Path, task_dir: Path, models: dict):
    agent = home / '.pi/agent'
    agent.mkdir(parents=True)
    (agent / 'models.json').write_text(json.dumps(models))
    shutil.copytree(task_dir / 'repo', home / 'work')


def agent_argv(harness: Harness, provider: str, prompt: str, extensions: list[str]) -> list[str]:
    loads = [arg for path in extensions for arg in ('-e', path)]
    return harness.command + ['--provider', provider, '--model', MODEL] + COMMON_FLAGS + loads + ['-p', prompt]


class Cgroups:
    """The delegated cgroup this process runs in. `setup` moves its processes into a leaf first,
    because a cgroup that enables controllers for children cannot hold processes itself."""

    def __init__(self):
        relative = Path('/proc/self/cgroup').read_text().strip().split('::', 1)[1]
        self.root = Path('/sys/fs/cgroup' + relative)

    def setup(self):
        leaf = self.root / 'supervisor'
        leaf.mkdir(exist_ok=True)
        for pid in (self.root / 'cgroup.procs').read_text().split():
            try:
                (leaf / 'cgroup.procs').write_text(pid)
            except ProcessLookupError:
                pass
        self.enable(self.root)

    @staticmethod
    def enable(path: Path):
        (path / 'cgroup.subtree_control').write_text('+memory +cpu +pids')

    def group(self, *parts: str, parent_of_groups: bool = False, memory_max: str | None = None) -> Path:
        path = self.root.joinpath(*parts)
        path.mkdir(parents=True)
        (path / 'memory.swap.max').write_text('0')
        if memory_max:
            (path / 'memory.max').write_text(memory_max)
        if parent_of_groups:
            self.enable(path)
        return path

    @staticmethod
    def remove(path: Path):
        for child in sorted(path.glob('*/'), reverse=True):
            if (child / 'cgroup.procs').exists():
                Cgroups.remove(child)
        path.rmdir()


def read_kib(path: Path, name: str) -> int:
    return int((path / name).read_text()) // 1024


def read_flat(path: Path, name: str) -> dict[str, int]:
    return {key: int(value) for key, value in (line.split() for line in (path / name).read_text().splitlines())}


def launch_prefix(cgroup: Path, cpus: str) -> list[str]:
    """Moves the launching shell into `cgroup` and pins it to `cpus` before it execs the sandbox."""
    script = 'echo $$ > "$0" && cpus="$1" && shift && exec taskset -c "$cpus" "$@"'
    return ['/bin/sh', '-c', script, str(cgroup / 'cgroup.procs'), cpus]
