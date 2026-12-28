"""Conversion and arithmetic for amounts held as integer cents."""

import re
from decimal import ROUND_HALF_UP, Decimal

_AMOUNT = re.compile(r"-?\d+(\.\d{1,2})?")


def parse_amount(text: str) -> int:
    """Return the number of cents in an amount such as "1,250.5"."""
    cleaned = text.strip().replace(",", "")
    if not _AMOUNT.fullmatch(cleaned):
        raise ValueError(f"invalid amount: {text!r}")
    whole, _, fraction = cleaned.partition(".")
    units = int(whole)
    cents = int(fraction.ljust(2, "0"))
    if units < 0:
        return units * 100 - cents
    return units * 100 + cents


def format_cents(cents: int) -> str:
    """Return cents as a string with thousands separators."""
    sign = "-" if cents < 0 else ""
    units, remainder = divmod(abs(cents), 100)
    return f"{sign}{units:,}.{remainder:02d}"


def apply_rate(cents: int, rate: Decimal) -> int:
    """Return cents multiplied by rate, rounded half up to a whole cent."""
    return int((Decimal(cents) * rate).quantize(Decimal("1"), ROUND_HALF_UP))
