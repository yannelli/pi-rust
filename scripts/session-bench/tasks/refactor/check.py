#!/usr/bin/env python3
"""Usage: python3 check.py <workdir>. Exit 0 if the refactor is complete."""

import os
import re
import subprocess
import sys
from pathlib import Path

OLD_NAME = re.compile(r"\bget_carrier\b")
ORIGINAL_TEST_COUNT = 17
TIMEOUT_SECONDS = 60

PROBE = r'''
import inspect
import sys


def fail(reason):
    print(reason)
    sys.exit(1)


def expect_error(error, call, reason):
    try:
        call()
    except error:
        return
    except Exception as other:
        fail(f"{reason} (got {type(other).__name__}: {other})")
    fail(f"{reason} (nothing raised)")


import shiprate.carriers as package
from shiprate.carriers import registry as module
from shiprate import admin, report
from shiprate.quoting import Parcel, quote, rank

lookup = getattr(module, "lookup_carrier", None)
if lookup is None:
    fail("shiprate.carriers.registry has no lookup_carrier")
if getattr(package, "lookup_carrier", None) is not lookup:
    fail("shiprate.carriers does not export lookup_carrier")

parameters = inspect.signature(lookup).parameters
flag = parameters.get("include_suspended")
if flag is None:
    fail("lookup_carrier has no include_suspended parameter")
if flag.kind is not inspect.Parameter.KEYWORD_ONLY:
    fail("include_suspended is not keyword-only")
if flag.default is not False:
    fail("include_suspended does not default to False")


def make(code, suspended):
    return module.Carrier(
        code=code, name=code, base_cents=500, per_kg_cents=100,
        zone_percent={1: 100}, transit_days={1: 2}, suspended=suspended,
    )


def fresh():
    return module.CarrierRegistry([make("LIVE", False), make("HELD", True)])


unknown = module.UnknownCarrierError
store = fresh()
for options in ({}, {"include_suspended": False}, {"include_suspended": True}):
    if lookup(store, " live ", **options).code != "LIVE":
        fail(f"lookup_carrier cannot find an active carrier with {options}")
    expect_error(unknown, lambda: lookup(store, "nope", **options),
                 f"unknown code must raise UnknownCarrierError with {options}")
for options in ({}, {"include_suspended": False}):
    expect_error(unknown, lambda: lookup(store, "held", **options),
                 f"suspended carrier must raise UnknownCarrierError with {options}")
if lookup(store, "held", include_suspended=True).code != "HELD":
    fail("include_suspended=True does not return the suspended carrier")

parcel = Parcel(weight_g=900, length_cm=10, width_cm=10, height_cm=10)
expect_error(module.CarrierSuspendedError, lambda: quote(fresh(), "held", parcel, 1),
             "quote on a suspended carrier must still raise CarrierSuspendedError")
if [q.carrier_code for q in rank(fresh(), parcel, 1, codes=["held", "live"])] != ["LIVE"]:
    fail("rank must still skip suspended carriers")
expect_error(unknown, lambda: rank(fresh(), parcel, 1, codes=["nope"]),
             "rank must still raise for an unregistered code")

store = fresh()
if not admin.suspend(store, "held").suspended:
    fail("suspending a suspended carrier changed behaviour")
if admin.reinstate(store, "held").suspended or store.find("held").suspended:
    fail("reinstate no longer reactivates a suspended carrier")
if not admin.suspend(store, "live").suspended:
    fail("suspend no longer suspends an active carrier")

lines = report.status_report(fresh()).splitlines()
if len(lines) != 2 or "suspended" not in lines[0]:
    fail("status report must still list suspended carriers")
'''


def fail(reason: str) -> None:
    print(" ".join(reason.split()))
    sys.exit(1)


def run_python(workdir: Path, arguments: list[str]) -> subprocess.CompletedProcess:
    env = {**os.environ, "PYTHONDONTWRITEBYTECODE": "1"}
    env.pop("PYTHONPATH", None)
    try:
        return subprocess.run(
            [sys.executable, *arguments],
            cwd=workdir,
            env=env,
            capture_output=True,
            text=True,
            errors="replace",
            timeout=TIMEOUT_SECONDS,
        )
    except subprocess.TimeoutExpired:
        fail(f"timed out after {TIMEOUT_SECONDS} seconds")


def last_line(text: str) -> str:
    lines = text.strip().splitlines()
    return lines[-1] if lines else "no output"


def check_suite(workdir: Path) -> None:
    result = run_python(workdir, ["-m", "unittest", "-q"])
    if result.returncode != 0:
        fail(f"test suite failed: {last_line(result.stderr)}")
    ran = re.search(r"^Ran (\d+) tests?", result.stderr, re.MULTILINE)
    if ran is None or int(ran.group(1)) < ORIGINAL_TEST_COUNT:
        fail(f"test suite ran fewer than the original {ORIGINAL_TEST_COUNT} tests")


def check_old_name_gone(workdir: Path) -> None:
    for path in sorted(workdir.rglob("*.py")):
        if OLD_NAME.search(path.read_text(encoding="utf-8", errors="replace")):
            fail(f"old name get_carrier still appears in {path.relative_to(workdir)}")


def check_behaviour(workdir: Path) -> None:
    result = run_python(workdir, ["-c", PROBE])
    if result.returncode != 0:
        fail(last_line(result.stdout or result.stderr))


def main() -> None:
    if len(sys.argv) != 2 or not Path(sys.argv[1]).is_dir():
        fail("usage: check.py <workdir>")
    workdir = Path(sys.argv[1]).resolve()
    check_suite(workdir)
    check_old_name_gone(workdir)
    check_behaviour(workdir)


if __name__ == "__main__":
    main()
