"""Plain-text carrier status for the ops dashboard."""

from __future__ import annotations

from collections.abc import Iterable

from .carriers.registry import CarrierRegistry
from .carriers.registry import get_carrier as _carrier


def status_line(registry: CarrierRegistry, code: str) -> str:
    carrier = _carrier(registry, code)
    state = "suspended" if carrier.suspended else "active"
    limit_kg = carrier.max_weight_g // 1_000
    return f"{carrier.code:<6} {carrier.name:<18} {state:<9} max {limit_kg} kg"


def status_report(registry: CarrierRegistry, codes: Iterable[str] | None = None) -> str:
    """One line per carrier, including suspended ones."""
    selected = registry.codes() if codes is None else codes
    return "\n".join(status_line(registry, code) for code in selected)
