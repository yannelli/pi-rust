import unittest

from shiprate import admin, report
from shiprate.carriers import (
    Carrier,
    CarrierRegistry,
    DuplicateCarrierError,
    UnknownCarrierError,
    get_carrier,
)


def make_carrier(code: str, **overrides) -> Carrier:
    fields = {
        "name": f"{code.strip().title()} Freight",
        "base_cents": 500,
        "per_kg_cents": 120,
        "zone_percent": {1: 100, 2: 150},
        "transit_days": {1: 2, 2: 4},
    }
    fields.update(overrides)
    return Carrier(code=code, **fields)


class GetCarrierTests(unittest.TestCase):
    def setUp(self) -> None:
        self.registry = CarrierRegistry([make_carrier("acme"), make_carrier("bolt")])

    def test_get_carrier_normalizes_the_code(self) -> None:
        self.assertEqual(get_carrier(self.registry, "  Acme ").code, "ACME")

    def test_unknown_code_raises(self) -> None:
        with self.assertRaises(UnknownCarrierError) as caught:
            get_carrier(self.registry, "nope")
        self.assertEqual(caught.exception.code, "NOPE")

    def test_duplicate_code_is_rejected(self) -> None:
        with self.assertRaises(DuplicateCarrierError):
            self.registry.add(make_carrier("ACME"))


class AdminTests(unittest.TestCase):
    def setUp(self) -> None:
        self.registry = CarrierRegistry([make_carrier("acme")])

    def test_suspend_then_reinstate(self) -> None:
        self.assertTrue(admin.suspend(self.registry, "acme").suspended)
        self.assertFalse(admin.reinstate(self.registry, "acme").suspended)
        self.assertFalse(self.registry.find("acme").suspended)

    def test_suspend_twice_is_harmless(self) -> None:
        admin.suspend(self.registry, "acme")
        self.assertTrue(admin.suspend(self.registry, "acme").suspended)

    def test_reinstate_unknown_carrier_raises(self) -> None:
        with self.assertRaises(UnknownCarrierError):
            admin.reinstate(self.registry, "nope")


class ReportTests(unittest.TestCase):
    def test_report_lists_suspended_carriers(self) -> None:
        registry = CarrierRegistry(
            [make_carrier("acme"), make_carrier("bolt", suspended=True)]
        )
        lines = report.status_report(registry).splitlines()
        self.assertEqual(len(lines), 2)
        self.assertIn("active", lines[0])
        self.assertIn("suspended", lines[1])


if __name__ == "__main__":
    unittest.main()
