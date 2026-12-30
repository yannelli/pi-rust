"""Tests of the replay provider and the trace builder. Run: python3 -m unittest -q (in this directory)."""
import asyncio
import json
import math
import subprocess
import tempfile
import threading
import unittest
from argparse import Namespace
from pathlib import Path
from unittest.mock import Mock, patch

import batch
import bench
import provider
import traces


def sse(event: dict) -> str:
    return f"event: {event['type']}\ndata: {json.dumps(event, separators=(',', ':'))}\n"


def reply(tool_id: str | None, text: str = '') -> list:
    events = [sse({'type': 'message_start', 'message': {'usage': {'input_tokens': 1}}})]
    if tool_id:
        events.append(sse({'type': 'content_block_start', 'index': 0,
                           'content_block': {'type': 'tool_use', 'id': tool_id, 'name': 'Read', 'input': {}}}))
        stop = 'tool_use'
    else:
        events.append(sse({'type': 'content_block_delta', 'index': 0, 'delta': {'type': 'text_delta', 'text': text}}))
        stop = 'end_turn'
    events.append(sse({'type': 'message_delta', 'delta': {'stop_reason': stop}, 'usage': {'output_tokens': 2}}))
    return [[10.0 * i, block] for i, block in enumerate(events)]


def tool_result_message(tool_id: str, is_error: bool = False) -> dict:
    return {'role': 'user', 'content': [{'type': 'tool_result', 'tool_use_id': tool_id, 'content': 'x', 'is_error': is_error}]}


def recorded_session(directory: Path):
    first = [{'role': 'user', 'content': 'question'}]
    second = first + [{'role': 'assistant', 'content': [{'type': 'tool_use', 'id': 't1', 'name': 'Read', 'input': {}}]},
                      tool_result_message('t1'), {'role': 'system', 'content': []}]
    for number, (messages, events) in enumerate([(first, reply('t1')), (second, reply(None, 'the answer'))], 1):
        record = {'number': number, 'path': '/v1/messages', 'status': 200, 'request': {'messages': messages}, 'events': events}
        (directory / f'{number:03d}.json').write_text(json.dumps(record))


class BatchTests(unittest.TestCase):
    def test_exit_status_survives_later_launches(self):
        sessions = {}
        for number in range(3):
            session = batch.Session(number, 't', 'key', Path(), Path())
            session.process = subprocess.Popen(['/bin/sh', '-c', f'exit {number}'])
            sessions[session.process.pid] = session
        done = threading.Event()
        batch.reap(sessions, done)
        self.assertTrue(done.is_set())
        self.assertEqual([s.status for s in sessions.values()], [0, 1, 2])
        self.assertTrue(all(s.process.returncode == s.status for s in sessions.values()))

    def test_reaping_leaves_other_children_their_exit_status(self):
        session = batch.Session(1, 't', 'key', Path(), Path())
        session.process = subprocess.Popen(['/bin/sh', '-c', 'read line || :'], stdin=subprocess.PIPE)
        done = threading.Event()
        reaper = threading.Thread(target=batch.reap, args=({session.process.pid: session}, done), daemon=True)
        reaper.start()
        try:
            codes = [subprocess.run(['/bin/sh', '-c', 'exit 3']).returncode for _ in range(100)]
        finally:
            session.process.stdin.close()
            reaper.join(10)
        self.assertEqual(codes, [3] * 100)
        self.assertTrue(done.is_set())
        self.assertEqual(session.status, 0)

    def test_sync_requires_a_gated_first_reply_and_each_turn_once(self):
        session = batch.Session(1, 't', 'key', Path(), Path(), status=0)
        trace = {'turns': [{}, {}], 'final_text': 'answer'}

        def problems():
            return batch.validate(session, trace, Path(), 'answer', lambda *_: (True, ''), sync_start=True)

        session.log = [{'turn': 0, 'status': 200}, {'turn': 1, 'status': 200}]
        self.assertIn('first reply did not pass the start gate', problems())
        session.log[0]['gate_seconds'] = 0.0
        self.assertEqual(problems(), [])
        session.log[1]['turn'] = 0
        self.assertIn('served turns do not match the trace', problems())


class StartGateTests(unittest.IsolatedAsyncioTestCase):
    async def test_only_distinct_sessions_open_the_gate(self):
        gate = provider.StartGate(2)
        first = asyncio.create_task(gate.arrive('a'))
        duplicate = asyncio.create_task(gate.arrive('a'))
        await asyncio.sleep(0)
        self.assertFalse(gate.ready.is_set())
        await asyncio.wait_for(gate.arrive('b'), timeout=1)
        await asyncio.gather(first, duplicate)
        self.assertTrue(gate.ready.is_set())

    async def test_timeout_rejects_late_arrivals(self):
        gate = provider.StartGate(2)
        with patch.object(gate.ready, 'wait', side_effect=TimeoutError), self.assertRaises(TimeoutError):
            await gate.arrive('a')
        with self.assertRaises(TimeoutError):
            await gate.arrive('b')

    async def test_interrupted_stream_cannot_pass_on_retry(self):
        trace = {'turns': [{'events': reply(None, 'answer')}], 'final_text': 'answer'}

        async def send(session: str, disconnect: bool = False):
            reader = asyncio.StreamReader()
            key = provider.session_key('t', session)
            reader.feed_data(f'POST /messages HTTP/1.1\r\nx-api-key: {key}\r\nContent-Length: 2\r\n\r\n{{}}'.encode())
            reader.feed_eof()
            writer = Mock(spec=asyncio.StreamWriter)
            if disconnect:
                writer.drain.side_effect = ConnectionResetError
            await replay.handle(reader, writer)

        with tempfile.TemporaryDirectory() as directory:
            log = Path(directory) / 'provider.jsonl'
            replay = provider.Replay({'t': trace}, math.inf, log, sync_size=2)
            with replay.log:
                await asyncio.wait_for(asyncio.gather(send('sync-001', True), send('sync-002')), timeout=1)
                await asyncio.wait_for(send('sync-001'), timeout=1)
            entries = [json.loads(line) for line in log.read_text().splitlines()]
        attempts = [e for e in entries if e['session'] == 'sync-001']
        self.assertEqual([e['status'] for e in attempts], [499, 200])
        self.assertEqual(len(entries), 3)
        session = batch.Session(1, 't', 'key', Path(), Path(), status=0, log=attempts)
        problems = batch.validate(session, trace, Path(), 'answer', lambda *_: (True, ''), sync_start=True)
        self.assertIn('provider 499: replay stream interrupted', problems)


class SuiteTests(unittest.TestCase):
    def test_cached_settings_are_checked_before_reuse(self):
        args = Namespace(name='scale', cpu_weight=100, sessions='2', sync_start=True, harnesses='pi-rust',
                         tiers='none', plan=None, speed=1.0, memory_max='42G', rounds=1, cooldown=0, seed=1)
        with (tempfile.TemporaryDirectory() as directory, patch.object(bench.S, 'ROOT', Path(directory)),
              patch.object(bench, 'isolate'), patch.object(bench.S, 'Cgroups', side_effect=AssertionError)):
            out = bench.S.ROOT / 'results' / args.name
            configs = [('pi-rust', 'none', 2)]
            spec, = bench.pending_batches(args, out, configs, bench.load_tiers())
            self.assertEqual((spec['cpu_weight'], spec['sync_start']), (100, True))
            result = out / spec['id'] / 'result.json'
            result.parent.mkdir(parents=True)
            cached = {'spec': spec, 'summary': {'valid': 2}}
            result.write_text(json.dumps(cached))
            manifest = out / 'suite.json'
            original = json.dumps({'args': vars(args), 'session_cpus': bench.SESSION_CPUS, 'started': 'original'})
            manifest.write_text(original)
            bench.cmd_suite(args)
            for change in [{'cpu_weight': 10000}, {'speed': 0}, {'memory_max': '48G'}]:
                with self.subTest(change=change), self.assertRaisesRegex(SystemExit, 'suite settings changed'):
                    bench.cmd_suite(Namespace(**(vars(args) | change)))
            self.assertEqual(manifest.read_text(), original)
            self.assertEqual(json.loads(result.read_text()), cached)
            cached['summary']['valid'] = 1
            result.write_text(json.dumps(cached))
            with self.assertRaisesRegex(SystemExit, 'cached batch failed'):
                bench.cmd_suite(args)
            cached['summary']['valid'] = 2
            del spec['cpu_weight']
            result.write_text(json.dumps(cached))
            with self.assertRaisesRegex(SystemExit, 'incompatible batch settings'):
                bench.cmd_suite(args)
            args.sync_start = False
            normal, = bench.pending_batches(args, out, configs, bench.load_tiers())
            self.assertEqual(normal['id'], 'r1-pi-rust-none-2')


class RecordingTests(unittest.TestCase):
    def test_timeout_leaves_no_login_in_recording(self):
        with tempfile.TemporaryDirectory() as directory:
            home = Path(directory)
            root = home / 'bench'
            auth = home / '.pi/agent/auth.json'
            auth.parent.mkdir(parents=True)
            login = {'type': 'oauth', 'access': 'fake-access', 'refresh': 'fake-refresh'}
            auth.write_text(json.dumps({'anthropic': login}))
            harness = bench.S.Harness('node-pi', 'Node Pi', 'test', ['node'])
            with (patch.object(Path, 'home', return_value=home), patch.object(bench.S, 'ROOT', root),
                  patch.object(bench.S, 'mounts', return_value=[]),
                  patch.object(bench.S, 'harnesses', return_value={'node-pi': harness}),
                  patch.object(bench, 'ThreadingHTTPServer'),
                  patch.object(subprocess, 'run', side_effect=subprocess.TimeoutExpired('bwrap', 1)) as run,
                  self.assertRaises(subprocess.TimeoutExpired)):
                bench.cmd_record(Namespace(task='fix-test', auth_from='anthropic'))
            argv = run.call_args.args[0]
            mount = argv.index('--ro-bind-data')
            self.assertEqual(argv[mount + 1:mount + 3], ['0', '/home/bench/.pi/agent/auth.json'])
            self.assertNotIn(login['access'], str(argv))
            sent = json.loads(run.call_args.kwargs['input'])['anthropic']
            self.assertEqual(sent['access'], login['access'])
            self.assertNotEqual(sent['refresh'], login['refresh'])
            for path in root.rglob('*'):
                if path.is_file():
                    self.assertNotIn(login['access'].encode(), path.read_bytes(), str(path))


class TraceTests(unittest.TestCase):
    def test_builds_a_linear_session_with_pi_tool_names(self):
        with tempfile.TemporaryDirectory() as directory:
            recorded_session(Path(directory))
            trace = traces.build(Path(directory), {'name': 't', 'expect_answer_regex': ['answer']}, {})
        self.assertEqual([turn['tool_use_ids'] for turn in trace['turns']], [['t1'], []])
        self.assertEqual(trace['turns'][0]['tool_results'][0]['id'], 't1')
        self.assertEqual(trace['tool_calls'], ['read'])
        self.assertEqual(trace['final_text'], 'the answer')

    def test_rejects_an_answer_that_misses_the_expected_facts(self):
        with tempfile.TemporaryDirectory() as directory:
            recorded_session(Path(directory))
            with self.assertRaises(ValueError):
                traces.build(Path(directory), {'name': 't', 'expect_answer_regex': ['retry limit']}, {})


class ReplayTests(unittest.TestCase):
    def setUp(self):
        with tempfile.TemporaryDirectory() as directory:
            recorded_session(Path(directory))
            self.trace = traces.build(Path(directory), {'name': 't'}, {})
        self.log = tempfile.NamedTemporaryFile(suffix='.jsonl', delete=False)
        self.replay = provider.Replay({'t': self.trace}, math.inf, Path(self.log.name))

    def tearDown(self):
        self.replay.log.close()
        self.log.close()
        Path(self.log.name).unlink()

    def request(self, messages: list[dict], key: str = provider.session_key('t', 's1'),
                path: str = '/v1/messages?beta=true') -> tuple[str, dict]:
        async def exchange():
            server = await asyncio.start_server(self.replay.handle, '127.0.0.1', 0)
            port = server.sockets[0].getsockname()[1]
            reader, writer = await asyncio.open_connection('127.0.0.1', port)
            body = json.dumps({'messages': messages}).encode()
            writer.write(f'POST {path} HTTP/1.1\r\nHost: x\r\nx-api-key: '.encode() + key.encode() +
                         b'\r\nContent-Length: ' + str(len(body)).encode() + b'\r\n\r\n' + body)
            await writer.drain()
            response = (await reader.read()).decode()
            writer.close()
            server.close()
            return response
        response = asyncio.run(exchange())
        entry = json.loads(Path(self.log.name).read_text().splitlines()[-1])
        return response, entry

    def test_replays_the_reply_for_the_turn(self):
        response, entry = self.request([{'role': 'user', 'content': 'question'}])
        self.assertIn('"id":"t1"', response)
        self.assertEqual((entry['turn'], entry['problems']), (0, []))

    def test_synchronized_batches_have_separate_start_gates(self):
        self.replay.sync_size = 1
        for session in ['warm-pi-rust-001', 'sync-r1-pi-rust-001', 'sync-r2-pi-rust-001']:
            response, entry = self.request([{'role': 'user', 'content': 'q'}], provider.session_key('t', session))
            self.assertTrue(response.startswith('HTTP/1.1 200'))
            self.assertEqual('gate_seconds' in entry, not session.startswith('warm'))
        self.assertEqual(set(self.replay.gates), {'sync-r1-pi-rust', 'sync-r2-pi-rust'})

    def test_flags_a_tool_result_with_another_error_flag(self):
        messages = [{'role': 'user', 'content': 'q'},
                    {'role': 'assistant', 'content': [{'type': 'tool_use', 'id': 't1', 'name': 'read', 'input': {}}]},
                    tool_result_message('t1', is_error=True)]
        response, entry = self.request(messages)
        self.assertIn('the answer', response)
        self.assertEqual(entry['problems'], ['turn 1: tool error flags differ'])

    def test_rejects_a_request_past_the_end_of_the_trace(self):
        assistant = {'role': 'assistant', 'content': [{'type': 'text', 'text': 'x'}]}
        response, entry = self.request([{'role': 'user', 'content': 'q'}, assistant, assistant])
        self.assertTrue(response.startswith('HTTP/1.1 400'))
        self.assertEqual(entry['status'], 400)

    def test_request_urls_stay_out_of_logs_and_errors(self):
        for route, status in [('/v1/messages', 200), ('/other', 404)]:
            response, entry = self.request([], path=f'{route}?token=test-only-value')
            self.assertEqual(entry['status'], status)
            self.assertNotIn('test-only-value', json.dumps(entry) + response)

    def test_rejects_an_unknown_key(self):
        response, entry = self.request([{'role': 'user', 'content': 'q'}], key='invalid-test-key')
        self.assertTrue(response.startswith('HTTP/1.1 401'))
        self.assertNotIn('invalid-test-key', json.dumps(entry))


if __name__ == '__main__':
    unittest.main()
