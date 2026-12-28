import unittest
from unittest import mock

from shiprate.carriers import (
    CarrierRegistry,
    CarrierSuspendedError,
    UnknownCarrierError,
    get_carrier,
)
from shiprate.quoting import (
    NoCarrierAvailableError,
    Parcel,
    ParcelTooHeavyError,
    UnsupportedZoneError,
    cheapest,
    quote,
    rank,
)

from .test_carriers import make_carrier

SMALL = Parcel(weight_g=1_200, length_cm=20, width_cm=15, height_cm=10)


class QuoteTests(unittest.TestCase):
    def setUp(self) -> None:
        self.registry = CarrierRegistry(
            [
                make_carrier("acme"),
                make_carrier("bolt", base_cents=300),
                make_carrier("idle", base_cents=100, suspended=True),
            ]
        )

    def test_price_uses_weight_and_zone(self) -> None:
        result = quote(self.registry, "acme", SMALL, zone=2)
        self.assertEqual((result.price_cents, result.billable_kg), (1110, 2))
        self.assertEqual(result.transit_days, 4)

    def test_volumetric_weight_wins_for_bulky_parcels(self) -> None:
        bulky = Parcel(weight_g=500, length_cm=50, width_cm=40, height_cm=30)
        self.assertEqual(quote(self.registry, "acme", bulky, 1).billable_kg, 12)

    def test_suspended_carrier_is_refused(self) -> None:
        with self.assertRaises(CarrierSuspendedError):
            quote(self.registry, "idle", SMALL, zone=1)

    def test_unsupported_zone(self) -> None:
        with self.assertRaises(UnsupportedZoneError):
            quote(self.registry, "acme", SMALL, zone=9)

    def test_too_heavy(self) -> None:
        anvil = Parcel(weight_g=40_000, length_cm=30, width_cm=30, height_cm=30)
        with self.assertRaises(ParcelTooHeavyError):
            quote(self.registry, "acme", anvil, zone=1)

    def test_quote_looks_the_carrier_up_once(self) -> None:
        target = "shiprate.quoting.calculator.get_carrier"
        with mock.patch(target, wraps=get_carrier) as lookup:
            quote(self.registry, "acme", SMALL, zone=1)
        lookup.assert_called_once_with(self.registry, "acme")


class CompareTests(unittest.TestCase):
    def setUp(self) -> None:
        self.registry = CarrierRegistry(
            [
                make_carrier("acme"),
                make_carrier("bolt", base_cents=300),
                make_carrier("idle", base_cents=100, suspended=True),
            ]
        )

    def test_rank_is_cheapest_first_without_suspended(self) -> None:
        codes = [q.carrier_code for q in rank(self.registry, SMALL, zone=1)]
        self.assertEqual(codes, ["BOLT", "ACME"])

    def test_cheapest_within_requested_codes(self) -> None:
        result = cheapest(self.registry, SMALL, 1, codes=["idle", "acme"])
        self.assertEqual(result.carrier_code, "ACME")

    def test_unregistered_code_raises(self) -> None:
        with self.assertRaises(UnknownCarrierError):
            rank(self.registry, SMALL, 1, codes=["nope"])

    def test_nothing_available(self) -> None:
        with self.assertRaises(NoCarrierAvailableError):
            cheapest(self.registry, SMALL, 1, codes=["idle"])


if __name__ == "__main__":
    unittest.main()
