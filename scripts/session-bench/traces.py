"""Turns the requests and streams of one recorded session into a replay trace."""
import json
import re
from pathlib import Path

from provider import last_tool_results, tool_use_ids

# Over an Anthropic login, pi sends these tools with Claude Code's capitalized names. The trace keeps
# pi's own names, which an API key provider uses.
CLAUDE_CODE_NAMES = {'Read', 'Write', 'Edit', 'Bash', 'Grep'}


def pi_tool_names(events: list) -> list:
    renamed = []
    for offset, block in events:
        if 'content_block_start' in block and '"tool_use"' in block:
            for name in CLAUDE_CODE_NAMES:
                block = block.replace(f'"name":"{name}"', f'"name":"{name.lower()}"')
        renamed.append([offset, block])
    return renamed


def stream_parts(events: list) -> dict:
    """Tool call ids, text, and usage from the recorded SSE events of one reply."""
    ids, text, thinking, stop, usage = [], [], 0, None, {}
    for _, block in events:
        data = next((line[5:].strip() for line in block.splitlines() if line.startswith('data:')), None)
        if not data:
            continue
        event = json.loads(data)
        kind = event.get('type')
        if kind == 'message_start':
            usage.update(event['message'].get('usage', {}))
        elif kind == 'content_block_start' and event['content_block'].get('type') == 'tool_use':
            ids.append(event['content_block']['id'])
        elif kind == 'content_block_delta':
            delta = event['delta']
            if delta.get('type') == 'text_delta':
                text.append(delta['text'])
            elif delta.get('type') == 'thinking_delta':
                thinking += len(delta['thinking'])
        elif kind == 'message_delta':
            stop = event['delta'].get('stop_reason')
            usage.update(event.get('usage', {}))
    return {'tool_use_ids': ids, 'text': ''.join(text), 'thinking_chars': thinking, 'stop_reason': stop, 'usage': usage}


def build(record_dir: Path, task: dict, meta: dict) -> dict:
    records = [json.loads(path.read_text()) for path in sorted(record_dir.glob('[0-9][0-9][0-9].json'))]
    if not records or any(r['status'] != 200 for r in records):
        raise ValueError('a recorded request failed')
    for record in records:
        record['events'] = pi_tool_names(record['events'])
    turns = []
    for index, record in enumerate(records):
        messages = record['request']['messages']
        assistants = [m for m in messages if m.get('role') == 'assistant']
        if len(assistants) != index:
            raise ValueError(f'request {index + 1} has {len(assistants)} assistant messages, so the session is not linear')
        if index:
            if [tool_use_ids(m) for m in assistants] != [t['tool_use_ids'] for t in turns]:
                raise ValueError(f'request {index + 1} replays other tool calls')
            turns[-1]['tool_results'] = last_tool_results(messages)
        parts = stream_parts(record['events'])
        turns.append({'events': record['events'], 'tool_use_ids': parts['tool_use_ids'], 'tool_results': [],
                      'stop_reason': parts['stop_reason'], 'text_chars': len(parts['text']),
                      'thinking_chars': parts['thinking_chars'], 'usage': parts['usage'],
                      'request_bytes': len(json.dumps(record['request']))})
    final = stream_parts(records[-1]['events'])
    if final['tool_use_ids'] or final['stop_reason'] != 'end_turn':
        raise ValueError('the last reply does not end the turn')
    for pattern in task.get('expect_answer_regex') or []:
        if not re.search(pattern, final['text'], re.IGNORECASE):
            raise ValueError(f'final answer misses /{pattern}/')
    tools = [name for record in records for name in tool_names(record['events'])]
    return {'task': task['name'], 'meta': meta, 'final_text': final['text'], 'tool_calls': tools, 'turns': turns}


def tool_names(events: list) -> list[str]:
    names = []
    for _, block in events:
        if 'tool_use' in block and 'content_block_start' in block:
            data = next(line[5:].strip() for line in block.splitlines() if line.startswith('data:'))
            names.append(json.loads(data)['content_block']['name'])
    return names
