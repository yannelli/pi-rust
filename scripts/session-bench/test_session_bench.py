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
from unittest.mock import patch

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

    def request(self, messages: list[dict], key: str = provider.session_key('t', 's1')) -> tuple[str, dict]:
        async def exchange():
            server = await asyncio.start_server(self.replay.handle, '127.0.0.1', 0)
            port = server.sockets[0].getsockname()[1]
            reader, writer = await asyncio.open_connection('127.0.0.1', port)
            body = json.dumps({'messages': messages}).encode()
            writer.write(b'POST /v1/messages?beta=true HTTP/1.1\r\nHost: x\r\nx-api-key: ' + key.encode() +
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

    def test_rejects_an_unknown_key(self):
        response, entry = self.request([{'role': 'user', 'content': 'q'}], key='invalid-test-key')
        self.assertTrue(response.startswith('HTTP/1.1 401'))
        self.assertNotIn('invalid-test-key', json.dumps(entry))


if __name__ == '__main__':
    unittest.main()
