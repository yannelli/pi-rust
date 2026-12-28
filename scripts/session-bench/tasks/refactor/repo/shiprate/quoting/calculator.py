"""Price a single parcel with a single carrier."""

from __future__ import annotations

from dataclasses import dataclass

from ..carriers.registry import (
    Carrier,
    CarrierRegistry,
    CarrierSuspendedError,
    ShiprateError,
    get_carrier,
)


class UnsupportedZoneError(ShiprateError):
    def __init__(self, code: str, zone: int) -> None:
        super().__init__(f"{code} does not ship to zone {zone}")


class ParcelTooHeavyError(ShiprateError):
    def __init__(self, code: str, weight_g: int) -> None:
        super().__init__(f"{code} cannot carry {weight_g} g")


@dataclass(frozen=True)
class Parcel:
    weight_g: int
    length_cm: int
    width_cm: int
    height_cm: int

    def __post_init__(self) -> None:
        if min(self.weight_g, self.length_cm, self.width_cm, self.height_cm) <= 0:
            raise ValueError("parcel weight and dimensions must be positive")


@dataclass(frozen=True)
class Quote:
    carrier_code: str
    price_cents: int
    transit_days: int
    billable_kg: int


def billable_kilograms(carrier: Carrier, parcel: Parcel) -> int:
    volume_cm3 = parcel.length_cm * parcel.width_cm * parcel.height_cm
    volumetric_g = volume_cm3 * 1_000 // carrier.volumetric_divisor
    grams = max(parcel.weight_g, volumetric_g)
    return -(-grams // 1_000)


def quote(registry: CarrierRegistry, code: str, parcel: Parcel, zone: int) -> Quote:
    """Price ``parcel`` to ``zone``. Suspended carriers are refused by name."""
    carrier = get_carrier(registry, code)
    if carrier.suspended:
        raise CarrierSuspendedError(carrier.code)
    if zone not in carrier.zone_percent:
        raise UnsupportedZoneError(carrier.code, zone)
    if parcel.weight_g > carrier.max_weight_g:
        raise ParcelTooHeavyError(carrier.code, parcel.weight_g)

    kilograms = billable_kilograms(carrier, parcel)
    subtotal = carrier.base_cents + carrier.per_kg_cents * kilograms
    price = (subtotal * carrier.zone_percent[zone] + 50) // 100
    return Quote(carrier.code, price, carrier.transit_days[zone], kilograms)
