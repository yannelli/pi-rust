"""Grade the feature task: python3 check.py <workdir>. Never writes to workdir."""

import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

BASELINE_TESTS = 9
TIMEOUT = 60

# web and db tie on errors (total decides); auth and cron tie on both (name decides).
FIXTURE = """\
2026-04-01T10:00:00 ERROR db Connection refused
2026-04-02T10:00:00 INFO web Request served
2026-04-02T10:01:00 ERROR web Upstream timeout
2026-04-02T10:02:00 WARN web Slow response
2026-04-03T10:00:00 CRITICAL db Disk full
2026-04-03T10:01:00 ERROR web Upstream timeout
2026-04-03T10:02:00 INFO cron Job finished
2026-04-03T10:03:00 DEBUG auth Cache miss
not a log line
"""


def row(service, total, errors):
    return {"service": service, "total": total, "errors": errors}


JSON_CASES = [
    ([], [row("web", 4, 2), row("db", 2, 2), row("auth", 1, 0), row("cron", 1, 0)]),
    (["--limit", "1"], [row("web", 4, 2)]),
    (["--min-level", "WARN"], [row("web", 3, 2), row("db", 2, 2)]),
    (["--since", "2026-04-03"], [
        row("db", 1, 1), row("web", 1, 1), row("auth", 1, 0), row("cron", 1, 0),
    ]),
    (["--since", "2027-01-01"], []),
]

TABLE = [
    "SERVICE  TOTAL  ERRORS",
    "web          4       2",
    "db           2       2",
    "auth         1       0",
    "cron         1       0",
]


class Failure(Exception):
    pass


def run(workdir, *args):
    env = {**os.environ, "PYTHONDONTWRITEBYTECODE": "1"}
    try:
        return subprocess.run(
            [sys.executable, "-m", *args],
            cwd=workdir,
            env=env,
            capture_output=True,
            text=True,
            timeout=TIMEOUT,
        )
    except subprocess.TimeoutExpired:
        raise Failure(f"timed out: python3 -m {' '.join(args)}") from None


def check_tests(workdir):
    result = run(workdir, "unittest", "-v")
    if result.returncode != 0:
        raise Failure("test suite fails")
    ran = re.findall(r"^Ran (\d+) tests? in", result.stderr, re.MULTILINE)
    if not ran:
        raise Failure("could not count tests")
    skipped = re.findall(r"^OK \(.*?skipped=(\d+)", result.stderr, re.MULTILINE)
    count = int(ran[-1]) - (int(skipped[-1]) if skipped else 0)
    if count <= BASELINE_TESTS:
        raise Failure(f"no new test: {count} run, baseline {BASELINE_TESTS}")


def services(workdir, logfile, *options):
    result = run(workdir, "logsum", "services", str(logfile), *options)
    if result.returncode != 0:
        detail = (result.stderr.strip().splitlines() or ["no stderr"])[-1]
        raise Failure(f"services {' '.join(options)} exited {result.returncode}: {detail}")
    return result.stdout


def check_behavior(workdir):
    with tempfile.TemporaryDirectory() as directory:
        logfile = Path(directory) / "fixture.log"
        logfile.write_text(FIXTURE, encoding="utf-8")

        for options, expected in JSON_CASES:
            args = ["--format", "json", *options]
            output = services(workdir, logfile, *args)
            try:
                actual = json.loads(output)
            except json.JSONDecodeError:
                raise Failure(f"stdout is not JSON for {' '.join(args)}") from None
            if actual != expected:
                raise Failure(f"wrong JSON for {' '.join(args)}: {json.dumps(actual)}")

        for options in ([], ["--format", "text"]):
            if services(workdir, logfile, *options).splitlines() != TABLE:
                raise Failure(f"text table changed for options {options}")


def main():
    if len(sys.argv) != 2:
        raise Failure("usage: check.py <workdir>")
    workdir = Path(sys.argv[1]).resolve()
    if not (workdir / "logsum").is_dir():
        raise Failure(f"no logsum package in {workdir}")
    check_behavior(workdir)
    check_tests(workdir)


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        print(" ".join(f"FAIL: {error}".split()))
        sys.exit(1)
    print("PASS")
