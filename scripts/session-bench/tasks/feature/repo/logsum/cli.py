"""Command-line interface."""

from __future__ import annotations

import argparse
import sys
from collections.abc import Sequence
from datetime import date
from pathlib import Path

from logsum import __version__
from logsum.formatters import format_levels, format_messages, format_services
from logsum.parser import LEVELS, LogEntry, read_log
from logsum.stats import (
    count_levels,
    filter_entries,
    summarize_services,
    top_messages,
)


def positive_int(text: str) -> int:
    value = int(text)
    if value < 1:
        raise argparse.ArgumentTypeError("must be at least 1")
    return value


def run_levels(entries: list[LogEntry], args: argparse.Namespace) -> str:
    return format_levels(count_levels(entries))


def run_services(entries: list[LogEntry], args: argparse.Namespace) -> str:
    summaries = summarize_services(entries)
    return format_services(summaries[: args.limit])


def run_messages(entries: list[LogEntry], args: argparse.Namespace) -> str:
    return format_messages(top_messages(entries)[: args.limit])


def build_parser() -> argparse.ArgumentParser:
    common = argparse.ArgumentParser(add_help=False)
    common.add_argument("logfile", type=Path, help="log file to read")
    common.add_argument("--min-level", choices=LEVELS, help="ignore lower levels")
    common.add_argument(
        "--since", type=date.fromisoformat, metavar="YYYY-MM-DD", help="start date"
    )

    parser = argparse.ArgumentParser(prog="logsum", description="Summarize logs.")
    parser.add_argument("--version", action="version", version=__version__)
    commands = parser.add_subparsers(dest="command", required=True)

    levels = commands.add_parser("levels", parents=[common], help="count by level")
    levels.set_defaults(handler=run_levels)

    services = commands.add_parser(
        "services", parents=[common], help="totals and errors per service"
    )
    services.add_argument("--limit", type=positive_int, help="show the first N")
    services.set_defaults(handler=run_services)

    messages = commands.add_parser(
        "messages", parents=[common], help="most frequent messages"
    )
    messages.add_argument("--limit", type=positive_int, default=10, help="show N")
    messages.set_defaults(handler=run_messages)

    return parser


def main(argv: Sequence[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    try:
        result = read_log(args.logfile)
    except (OSError, UnicodeDecodeError) as error:
        print(f"logsum: cannot read {args.logfile}: {error}", file=sys.stderr)
        return 1
    if result.skipped:
        print(f"logsum: skipped {result.skipped} malformed line(s)", file=sys.stderr)
    entries = filter_entries(result.entries, args.min_level, args.since)
    print(args.handler(entries, args))
    return 0
