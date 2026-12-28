"""Carrier records and lookup by code."""

from __future__ import annotations

from collections.abc import Iterable, Iterator, Mapping
from dataclasses import dataclass, replace


class ShiprateError(Exception):
    """Base class for every error raised by shiprate."""


class UnknownCarrierError(ShiprateError):
    def __init__(self, code: str) -> None:
        super().__init__(f"unknown carrier: {code!r}")
        self.code = code


class DuplicateCarrierError(ShiprateError):
    def __init__(self, code: str) -> None:
        super().__init__(f"carrier already registered: {code!r}")
        self.code = code


class CarrierSuspendedError(ShiprateError):
    def __init__(self, code: str) -> None:
        super().__init__(f"carrier is suspended: {code!r}")
        self.code = code


@dataclass(frozen=True)
class Carrier:
    code: str
    name: str
    base_cents: int
    per_kg_cents: int
    zone_percent: Mapping[int, int]
    transit_days: Mapping[int, int]
    max_weight_g: int = 30_000
    volumetric_divisor: int = 5_000
    suspended: bool = False


def normalize_code(code: str) -> str:
    return code.strip().upper()


class CarrierRegistry:
    """In-memory set of carriers keyed by normalized code."""

    def __init__(self, carriers: Iterable[Carrier] = ()) -> None:
        self._carriers: dict[str, Carrier] = {}
        for carrier in carriers:
            self.add(carrier)

    def add(self, carrier: Carrier) -> None:
        code = normalize_code(carrier.code)
        if code in self._carriers:
            raise DuplicateCarrierError(code)
        self._carriers[code] = replace(carrier, code=code)

    def save(self, carrier: Carrier) -> None:
        """Overwrite the record of an already registered carrier."""
        if carrier.code not in self._carriers:
            raise UnknownCarrierError(carrier.code)
        self._carriers[carrier.code] = carrier

    def find(self, code: str) -> Carrier | None:
        return self._carriers.get(normalize_code(code))

    def codes(self) -> list[str]:
        return sorted(self._carriers)

    def __iter__(self) -> Iterator[Carrier]:
        return iter([self._carriers[code] for code in self.codes()])

    def __len__(self) -> int:
        return len(self._carriers)


def get_carrier(registry: CarrierRegistry, code: str) -> Carrier:
    """Return the carrier registered under ``code``."""
    carrier = registry.find(code)
    if carrier is None:
        raise UnknownCarrierError(normalize_code(code))
    return carrier
