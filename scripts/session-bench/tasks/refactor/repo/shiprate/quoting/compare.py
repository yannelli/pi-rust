"""Compare several carriers for the same parcel."""

from __future__ import annotations

from collections.abc import Iterable

from ..carriers import CarrierRegistry, ShiprateError, get_carrier
from .calculator import Parcel, ParcelTooHeavyError, Quote, UnsupportedZoneError, quote


class NoCarrierAvailableError(ShiprateError):
    pass


def rank(
    registry: CarrierRegistry,
    parcel: Parcel,
    zone: int,
    codes: Iterable[str] | None = None,
) -> list[Quote]:
    """Quotes from every usable carrier, cheapest first.

    Suspended carriers and carriers that cannot take the parcel are left out.
    A code that was never registered is a caller mistake and still raises.
    """
    quotes: list[Quote] = []
    for code in registry.codes() if codes is None else codes:
        if get_carrier(registry, code).suspended:
            continue
        try:
            quotes.append(quote(registry, code, parcel, zone))
        except (UnsupportedZoneError, ParcelTooHeavyError):
            continue
    return sorted(quotes, key=lambda q: (q.price_cents, q.transit_days, q.carrier_code))


def cheapest(
    registry: CarrierRegistry,
    parcel: Parcel,
    zone: int,
    codes: Iterable[str] | None = None,
) -> Quote:
    quotes = rank(registry, parcel, zone, codes)
    if not quotes:
        raise NoCarrierAvailableError(f"no carrier can ship to zone {zone}")
    return quotes[0]
