import unittest
from decimal import Decimal

from ledger.money import apply_rate, format_cents, parse_amount


class ParseAmountTest(unittest.TestCase):
    def test_whole_and_fractional_amounts(self) -> None:
        self.assertEqual(parse_amount("12"), 1200)
        self.assertEqual(parse_amount("12.5"), 1250)
        self.assertEqual(parse_amount(" 0.07 "), 7)

    def test_thousands_separators(self) -> None:
        self.assertEqual(parse_amount("1,250.00"), 125000)

    def test_credit(self) -> None:
        self.assertEqual(parse_amount("-3.25"), -325)

    def test_rejects_bad_input(self) -> None:
        for text in ("", "abc", "1.234", "--2", ".5"):
            with self.subTest(text=text), self.assertRaises(ValueError):
                parse_amount(text)


class FormatAndRateTest(unittest.TestCase):
    def test_format(self) -> None:
        self.assertEqual(format_cents(125000), "1,250.00")
        self.assertEqual(format_cents(-5), "-0.05")

    def test_rate_rounds_half_up(self) -> None:
        self.assertEqual(apply_rate(1050, Decimal("0.05")), 53)


if __name__ == "__main__":
    unittest.main()
