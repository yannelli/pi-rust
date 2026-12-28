"""Operational changes to carriers."""

from __future__ import annotations

from dataclasses import replace

from .carriers import registry as carrier_registry


def suspend(registry: carrier_registry.CarrierRegistry, code: str) -> carrier_registry.Carrier:
    """Stop new quotes for a carrier. Suspending twice is harmless."""
    carrier = carrier_registry.get_carrier(registry, code)
    updated = replace(carrier, suspended=True)
    registry.save(updated)
    return updated


def reinstate(registry: carrier_registry.CarrierRegistry, code: str) -> carrier_registry.Carrier:
    """Allow quotes again for a suspended carrier."""
    carrier = carrier_registry.get_carrier(registry, code)
    updated = replace(carrier, suspended=False)
    registry.save(updated)
    return updated
