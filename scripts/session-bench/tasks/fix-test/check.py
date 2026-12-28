#!/usr/bin/env python3
"""Usage: check.py <workdir>. Exit 0 only if the library was fixed correctly."""

import hashlib
import os
import re
import subprocess
import sys
from pathlib import Path

TEST_HASHES = {
    "tests/__init__.py": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    "tests/test_money.py": "e41e98e7c64fb5517ef686fb331f76a062e4e322b903e2422794a87e8156c3fe",
    "tests/test_report.py": "017c15418ea41889155138788a0122b07058e536bce7f39cdb959aaa01012f28",
}
ORIGINAL_TEST_COUNT = 11

# Inputs the tests do not use, so a fix keyed to the test data does not pass.
PROBE = """
from ledger.money import parse_amount
cases = {"-0.07": -7, "-0.5": -50, "-0": 0, "-12.34": -1234, "0.45": 45, "-1,000.01": -100001}
wrong = [text for text, cents in cases.items() if parse_amount(text) != cents]
raise SystemExit(f"parse_amount is wrong for {wrong}" if wrong else 0)
"""


def fail(reason: str) -> None:
    print(reason)
    sys.exit(1)


def run_python(workdir: Path, *args: str) -> subprocess.CompletedProcess[str]:
    env = {key: value for key, value in os.environ.items() if key != "PYTHONPATH"}
    env["PYTHONDONTWRITEBYTECODE"] = "1"
    try:
        return subprocess.run(
            [sys.executable, *args],
            cwd=workdir,
            env=env,
            capture_output=True,
            text=True,
            timeout=60,
        )
    except subprocess.TimeoutExpired:
        fail("timed out after 60 seconds")


def main() -> None:
    if len(sys.argv) != 2:
        fail("usage: check.py <workdir>")
    workdir = Path(sys.argv[1]).resolve()

    for name, expected in TEST_HASHES.items():
        path = workdir / name
        if not path.is_file():
            fail(f"test file missing: {name}")
        if hashlib.sha256(path.read_bytes()).hexdigest() != expected:
            fail(f"test file was modified: {name}")

    suite = run_python(workdir, "-m", "unittest", "-q")
    lines = suite.stderr.strip().splitlines()
    summary = lines[-1] if lines else "no output"
    if suite.returncode != 0:
        fail(f"test suite failed: {summary}")
    ran = re.search(r"^Ran (\d+) tests?", suite.stderr, re.MULTILINE)
    if not ran or int(ran.group(1)) < ORIGINAL_TEST_COUNT or "skipped=" in summary:
        fail(f"test suite did not run all {ORIGINAL_TEST_COUNT} original tests")

    probe = run_python(workdir, "-c", PROBE)
    if probe.returncode != 0:
        lines = probe.stderr.strip().splitlines()
        fail(lines[-1] if lines else "behavior probe failed")

    print("ok")


if __name__ == "__main__":
    main()
