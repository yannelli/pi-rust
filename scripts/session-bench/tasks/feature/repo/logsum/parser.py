"""Read log files into LogEntry records.

Each line looks like:

    2026-03-14T09:26:53 ERROR billing Payment gateway timed out
"""

from __future__ import annotations

from dataclasses import dataclass
from datetime import datetime
from pathlib import Path

LEVELS: tuple[str, ...] = ("DEBUG", "INFO", "WARN", "ERROR", "CRITICAL")


@dataclass(frozen=True)
class LogEntry:
    timestamp: datetime
    level: str
    service: str
    message: str


@dataclass(frozen=True)
class ParseResult:
    entries: list[LogEntry]
    skipped: int


def parse_line(line: str) -> LogEntry | None:
    """Return the entry for one line, or None if the line is malformed."""
    parts = line.strip().split(maxsplit=3)
    if len(parts) != 4:
        return None
    raw_timestamp, level, service, message = parts
    if level not in LEVELS:
        return None
    try:
        timestamp = datetime.fromisoformat(raw_timestamp)
    except ValueError:
        return None
    return LogEntry(timestamp, level, service, message)


def read_log(path: Path) -> ParseResult:
    """Parse every non-blank line of a log file."""
    entries: list[LogEntry] = []
    skipped = 0
    with path.open(encoding="utf-8") as handle:
        for line in handle:
            if not line.strip():
                continue
            entry = parse_line(line)
            if entry is None:
                skipped += 1
            else:
                entries.append(entry)
    return ParseResult(entries, skipped)
