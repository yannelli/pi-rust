#!/usr/bin/env bash
# Checks a built pi before it is released: smoke-test.sh <pi binary> <expected version>.
# The prompt goes to a local OpenAI-compatible server, so no provider or key is involved.
set -euo pipefail

pi=$(realpath "$1")
version=$2
work=$(mktemp -d)
server=
cleanup() {
	[ -z "$server" ] || kill "$server" 2>/dev/null || true
	rm -rf "$work"
}
trap cleanup EXIT

fail() {
	printf 'FAIL: %s\n' "$*" >&2
	exit 1
}

cat >"$work/server.py" <<'PY'
import http.server, json

CHUNKS = [
    {"choices": [{"index": 0, "delta": {"content": "smoke ok"}}]},
    {"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]},
    {"choices": [], "usage": {"prompt_tokens": 3, "completion_tokens": 2, "total_tokens": 5}},
]
BODY = ("".join(f"data: {json.dumps(chunk)}\n\n" for chunk in CHUNKS) + "data: [DONE]\n\n").encode()


class Handler(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-Length", 0)))
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(BODY)))
        self.end_headers()
        self.wfile.write(BODY)

    def log_message(self, *args):
        pass


server = http.server.HTTPServer(("127.0.0.1", 0), Handler)
print(server.server_port, flush=True)
server.serve_forever()
PY
python3 "$work/server.py" >"$work/port" &
server=$!
for _ in $(seq 100); do
	[ -s "$work/port" ] && break
	sleep 0.1
done
[ -s "$work/port" ] || fail "the mock provider did not start"

mkdir -p "$work/agent" "$work/project"
cat >"$work/agent/models.json" <<JSON
{"providers": {"mock": {"baseUrl": "http://127.0.0.1:$(cat "$work/port")/v1", "api": "openai-completions",
  "apiKey": "smoke", "models": [{"id": "mock-model", "contextWindow": 100000, "maxTokens": 4000}]}}}
JSON

# A clean environment: no inherited keys, settings, or home directory.
run() {
	(cd "$work/project" && env -i PATH="$PATH" HOME="$work" PI_CODING_AGENT_DIR="$work/agent" PI_OFFLINE=1 \
		timeout 60 "$pi" "$@" </dev/null)
}

got=$(run --version)
[ "$got" = "$version" ] || fail "--version printed '$got', expected '$version'"
run --help | grep -q -- '--list-models' || fail "--help does not list the options"
run --list-models | grep -q 'mock-model' || fail "--list-models does not list the configured model"
got=$(run -p --model mock/mock-model "Say ok")
[ "$got" = "smoke ok" ] || fail "the prompt printed '$got', expected 'smoke ok'"
echo "ok: pi $version"
