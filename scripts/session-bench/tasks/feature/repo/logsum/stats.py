"""Filtering and aggregation over parsed entries."""

from __future__ import annotations

from collections import Counter
from collections.abc import Iterable
from dataclasses import dataclass
from datetime import date

from logsum.parser import LEVELS, LogEntry

ERROR_LEVELS: frozenset[str] = frozenset({"ERROR", "CRITICAL"})


@dataclass(frozen=True)
class ServiceSummary:
    name: str
    total: int
    errors: int


def filter_entries(
    entries: Iterable[LogEntry],
    min_level: str | None = None,
    since: date | None = None,
) -> list[LogEntry]:
    """Keep entries at or above min_level and on or after since."""
    threshold = LEVELS.index(min_level) if min_level else 0
    return [
        entry
        for entry in entries
        if LEVELS.index(entry.level) >= threshold
        and (since is None or entry.timestamp.date() >= since)
    ]


def count_levels(entries: Iterable[LogEntry]) -> list[tuple[str, int]]:
    """Count entries per level, in severity order, omitting empty levels."""
    counts = Counter(entry.level for entry in entries)
    return [(level, counts[level]) for level in LEVELS if counts[level]]


def summarize_services(entries: Iterable[LogEntry]) -> list[ServiceSummary]:
    """Summarize each service, noisiest first.

    Ordered by error count, then total count (both descending), then name.
    """
    totals: Counter[str] = Counter()
    errors: Counter[str] = Counter()
    for entry in entries:
        totals[entry.service] += 1
        if entry.level in ERROR_LEVELS:
            errors[entry.service] += 1
    summaries = [
        ServiceSummary(name, total, errors[name]) for name, total in totals.items()
    ]
    return sorted(summaries, key=lambda s: (-s.errors, -s.total, s.name))


def top_messages(entries: Iterable[LogEntry]) -> list[tuple[str, int]]:
    """Count repeated messages, most frequent first, ties broken by text."""
    counts = Counter(entry.message for entry in entries)
    return sorted(counts.items(), key=lambda item: (-item[1], item[0]))
