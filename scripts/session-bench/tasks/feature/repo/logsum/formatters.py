"""Render aggregated results as text tables."""

from __future__ import annotations

from collections.abc import Sequence

from logsum.stats import ServiceSummary

EMPTY_MESSAGE = "No matching entries."


def format_table(headers: Sequence[str], rows: Sequence[Sequence[object]]) -> str:
    """Align columns: the first is left-justified, the rest right-justified."""
    cells = [[str(value) for value in row] for row in (headers, *rows)]
    widths = [max(len(row[i]) for row in cells) for i in range(len(headers))]
    lines = []
    for row in cells:
        first = row[0].ljust(widths[0])
        rest = [value.rjust(width) for value, width in zip(row[1:], widths[1:])]
        lines.append("  ".join([first, *rest]).rstrip())
    return "\n".join(lines)


def format_levels(counts: Sequence[tuple[str, int]]) -> str:
    if not counts:
        return EMPTY_MESSAGE
    return format_table(("LEVEL", "COUNT"), counts)


def format_services(summaries: Sequence[ServiceSummary]) -> str:
    if not summaries:
        return EMPTY_MESSAGE
    rows = [(s.name, s.total, s.errors) for s in summaries]
    return format_table(("SERVICE", "TOTAL", "ERRORS"), rows)


def format_messages(counts: Sequence[tuple[str, int]]) -> str:
    if not counts:
        return EMPTY_MESSAGE
    return "\n".join(f"{count:>4}  {message}" for message, count in counts)
