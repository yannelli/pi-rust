"""Synthetic Anthropic Messages provider.

`record` forwards requests to api.anthropic.com and saves every SSE event with its time since the
request arrived. `serve` replays those recordings: a session's API key names its task, the number of
assistant messages in the request picks the reply, and each event is sent at its recorded time
divided by `speed`. Every request is checked against the trace and logged as one JSON line.
"""
import asyncio
import hashlib
import http.client
import json
import math
import ssl
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

KEY_PREFIX = 'session-bench.'


def session_key(task: str, session: str) -> str:
    return f'{KEY_PREFIX}{task}.{session}'


def tool_results(message: dict) -> list[dict]:
    """The tool results of a user message, in order: id, error flag and a digest of the text."""
    content = message.get('content')
    if message.get('role') != 'user' or not isinstance(content, list):
        return []
    found = []
    for block in content:
        if block.get('type') != 'tool_result':
            continue
        inner = block.get('content', '')
        if isinstance(inner, list):
            inner = ''.join(part.get('text', '') for part in inner if isinstance(part, dict))
        found.append({'id': block.get('tool_use_id'), 'is_error': bool(block.get('is_error')),
                      'sha256': hashlib.sha256(str(inner).encode()).hexdigest()[:16], 'chars': len(str(inner))})
    return found


def last_tool_results(messages: list[dict]) -> list[dict]:
    """The tool results of the last user message. Node pi can send an empty system message after it."""
    return next((tool_results(m) for m in reversed(messages) if m.get('role') == 'user'), [])


def tool_use_ids(message: dict) -> list[str]:
    content = message.get('content')
    if not isinstance(content, list):
        return []
    return [block.get('id') for block in content if isinstance(block, dict) and block.get('type') == 'tool_use']


# ---------------------------------------------------------------- record


class RecordHandler(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    upstream = 'api.anthropic.com'
    out_dir: Path
    counter = 0
    lock = threading.Lock()

    def log_message(self, *args):
        pass

    def do_POST(self):
        received = time.monotonic()
        body = self.rfile.read(int(self.headers.get('Content-Length', '0')))
        with RecordHandler.lock:
            RecordHandler.counter += 1
            number = RecordHandler.counter
        skip = {'host', 'content-length', 'accept-encoding', 'connection'}
        headers = {k: v for k, v in self.headers.items() if k.lower() not in skip}
        headers['Accept-Encoding'] = 'identity'
        connection = http.client.HTTPSConnection(self.upstream, timeout=600, context=ssl.create_default_context())
        connection.request('POST', self.path, body=body, headers=headers)
        response = connection.getresponse()
        self.send_response(response.status)
        content_type = response.getheader('content-type', 'text/event-stream')
        self.send_header('Content-Type', content_type.replace('\r', '').replace('\n', ''))
        self.send_header('Connection', 'close')
        self.end_headers()
        events, block = [], []
        while True:
            line = response.readline()
            if not line:
                break
            self.wfile.write(line)
            self.wfile.flush()
            text = line.decode()
            if text.strip():
                block.append(text)
            elif block:
                events.append([round((time.monotonic() - received) * 1000, 1), ''.join(block)])
                block = []
        if block:
            events.append([round((time.monotonic() - received) * 1000, 1), ''.join(block)])
        record = {'number': number, 'path': self.path, 'status': response.status,
                  'request': json.loads(body), 'events': events}
        (self.out_dir / f'{number:03d}.json').write_text(json.dumps(record))
        self.close_connection = True


def record(port: int, out_dir: Path):
    out_dir.mkdir(parents=True, exist_ok=True)
    RecordHandler.out_dir = out_dir
    server = ThreadingHTTPServer(('127.0.0.1', port), RecordHandler)
    print(f'recording on 127.0.0.1:{port} into {out_dir}', flush=True)
    server.serve_forever()


# ---------------------------------------------------------------- replay


class StartGate:
    """Release the first replies only when every distinct session has reached the provider."""

    def __init__(self, size: int):
        self.size = size
        self.arrivals: set[str] = set()
        self.ready = asyncio.Event()
        self.failed = False

    async def arrive(self, session: str):
        self.arrivals.add(session)
        if len(self.arrivals) == self.size:
            self.ready.set()
        try:
            await asyncio.wait_for(self.ready.wait(), timeout=90)
        except (TimeoutError, asyncio.CancelledError):
            # A late arrival cannot complete a batch after a waiter has left.
            self.failed = True
            self.ready.set()
            raise
        if self.failed:
            raise TimeoutError


class Replay:
    def __init__(self, traces: dict[str, dict], speed: float, log_path: Path, sync_size: int = 0):
        self.traces = traces
        self.speed = speed
        self.log = open(log_path, 'a', buffering=1)
        self.sync_size = sync_size
        self.gates: dict[str, StartGate] = {}

    def check(self, trace: dict, messages: list[dict], turn: int) -> list[str]:
        """Differences between the conversation a harness sent and the recorded one."""
        problems = []
        assistants = [m for m in messages if m.get('role') == 'assistant']
        for index, message in enumerate(assistants):
            if tool_use_ids(message) != trace['turns'][index]['tool_use_ids']:
                problems.append(f'assistant message {index} has other tool calls')
        if turn:
            expected = trace['turns'][turn - 1]['tool_results']
            sent = last_tool_results(messages)
            if [r['id'] for r in sent] != [r['id'] for r in expected]:
                problems.append(f'turn {turn}: tool results for other calls')
            elif [r['is_error'] for r in sent] != [r['is_error'] for r in expected]:
                problems.append(f'turn {turn}: tool error flags differ')
        return problems

    async def handle(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter):
        try:
            request_line = await reader.readline()
            if not request_line:
                return
            method, path, _ = request_line.decode().split(' ', 2)
            headers = {}
            while (line := await reader.readline()) not in (b'\r\n', b'\n', b''):
                name, _, value = line.decode().partition(':')
                headers[name.strip().lower()] = value.strip()
            if headers.get('transfer-encoding', '').lower() == 'chunked':
                body = b''
                while (size := int((await reader.readline()).strip() or b'0', 16)):
                    body += await reader.readexactly(size)
                    await reader.readline()
                await reader.readline()
            else:
                body = await reader.readexactly(int(headers.get('content-length', '0')))
            received = time.monotonic()
            await self.respond(writer, method, path, headers, body, received)
        except (ConnectionError, asyncio.IncompleteReadError):
            pass
        finally:
            try:
                writer.close()
                await writer.wait_closed()
            except ConnectionError:
                pass

    async def respond(self, writer, method, path, headers, body, received):
        key = headers.get('x-api-key') or headers.get('authorization', '').removeprefix('Bearer ')
        # The log names the session that a benchmark key encodes and never stores the key a client sent.
        entry = {'t': round(received, 4), 'path': path, 'bytes': len(body)}

        def fail(status: int, message: str):
            entry.update(status=status, error=message)
            self.log.write(json.dumps(entry) + '\n')
            payload = json.dumps({'type': 'error', 'error': {'type': 'invalid_request_error', 'message': message}})
            writer.write(f'HTTP/1.1 {status} Error\r\nContent-Type: application/json\r\nContent-Length: {len(payload)}\r\n'
                         f'Connection: close\r\n\r\n{payload}'.encode())

        if method != 'POST' or not path.split('?', 1)[0].endswith('/messages'):
            return fail(404, f'no route {method} {path}')
        if not key.startswith(KEY_PREFIX):
            return fail(401, 'unknown key')
        task, session = key[len(KEY_PREFIX):].split('.', 1)
        trace = self.traces.get(task)
        if trace is None:
            return fail(404, f'no trace for {task}')
        messages = json.loads(body).get('messages', [])
        turn = sum(1 for m in messages if m.get('role') == 'assistant')
        entry.update(task=task, session=session, turn=turn)
        if turn >= len(trace['turns']):
            return fail(400, f'turn {turn} is past the end of the trace')
        problems = self.check(trace, messages, turn)
        # Warm-up sessions only load files into the page cache, so they get their replies at once.
        speed = math.inf if session.startswith('warm') else self.speed
        start = received
        if turn:
            entry['tool_results'] = last_tool_results(messages)
        elif self.sync_size and not session.startswith('warm'):
            batch = session.rsplit('-', 1)[0]
            if batch not in self.gates:
                self.gates[batch] = StartGate(self.sync_size)
            try:
                await self.gates[batch].arrive(session)
            except TimeoutError:
                return fail(503, 'not all sessions reached the start gate')
            start = time.monotonic()
            entry['gate_seconds'] = round(start - received, 4)
        try:
            writer.write(b'HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\n'
                         b'Connection: close\r\n\r\n')
            first = None
            for offset_ms, block in trace['turns'][turn]['events']:
                due = start + offset_ms / 1000 / speed
                delay = due - time.monotonic()
                if delay > 0:
                    await asyncio.sleep(delay)
                writer.write(block.encode() + b'\n')
                await writer.drain()
                first = first or time.monotonic()
        except (OSError, asyncio.IncompleteReadError, asyncio.CancelledError):
            # A successful retry must not hide an interrupted delivery.
            entry.update(status=499, error='replay stream interrupted')
            self.log.write(json.dumps(entry) + '\n')
            raise
        entry.update(status=200, problems=problems, first=round(first - received, 4),
                     done=round(time.monotonic() - received, 4))
        self.log.write(json.dumps(entry) + '\n')


def load_traces(trace_dir: Path) -> dict[str, dict]:
    return {path.stem: json.loads(path.read_text()) for path in sorted(trace_dir.glob('*.json'))}


async def serve(port: int, trace_dir: Path, speed: float, log_path: Path, ready_path: Path | None = None,
                sync_size: int = 0):
    replay = Replay(load_traces(trace_dir), speed, log_path, sync_size)
    server = await asyncio.start_server(replay.handle, '127.0.0.1', port, backlog=1024)
    if ready_path:
        ready_path.write_text(str(server.sockets[0].getsockname()[1]))
    async with server:
        await server.serve_forever()


def main():
    command = sys.argv[1]
    if command == 'record':
        record(int(sys.argv[2]), Path(sys.argv[3]))
    elif command == 'serve':
        port, trace_dir, speed, log_path = int(sys.argv[2]), Path(sys.argv[3]), float(sys.argv[4]), Path(sys.argv[5])
        ready = Path(sys.argv[6]) if len(sys.argv) > 6 else None
        sync_size = int(sys.argv[7]) if len(sys.argv) > 7 else 0
        asyncio.run(serve(port, trace_dir, math.inf if speed <= 0 else speed, log_path, ready, sync_size))
    else:
        raise SystemExit(f'unknown command {command}')


if __name__ == '__main__':
    main()
