import unittest

from ledger import (
    LedgerError,
    customer_balances,
    parse_invoices,
    render_statement,
)

MARCH = """\
invoice_id,customer,issued,description,quantity,unit_price,tax_rate
INV-1001,Birch & Sons,2025-03-04,Site survey,1,480.00,0.08
INV-1001,Birch & Sons,2025-03-04,Travel,2,37.50,
INV-1002,Acme Co,2025-03-09,Design work,12,"1,050.00",0.08
INV-1002,Acme Co,2025-03-09,Loyalty discount,1,-250.00,0.08
INV-1003,Birch & Sons,2025-03-18,Materials,3,19.99,0.05
INV-1003,Birch & Sons,2025-03-18,Rounding adjustment,1,-0.45,
"""


class StatementTest(unittest.TestCase):
    def test_balances_for_march(self) -> None:
        self.assertEqual(
            customer_balances(parse_invoices(MARCH)),
            {"Acme Co": 1333800, "Birch & Sons": 65592},
        )

    def test_statement_layout(self) -> None:
        self.assertEqual(
            render_statement(parse_invoices(MARCH)),
            "\n".join(
                [
                    "Acme Co",
                    "  INV-1002  2025-03-09     13,338.00",
                    "  Balance: 13,338.00",
                    "Birch & Sons",
                    "  INV-1001  2025-03-04        593.40",
                    "  INV-1003  2025-03-18         62.52",
                    "  Balance: 655.92",
                    "Total due: 13,993.92",
                ]
            ),
        )


class ValidationTest(unittest.TestCase):
    HEADER = "invoice_id,customer,issued,description,quantity,unit_price,tax_rate\n"

    def test_missing_column(self) -> None:
        with self.assertRaisesRegex(LedgerError, "tax_rate"):
            parse_invoices("invoice_id,customer,issued,description,quantity,unit_price\n")

    def test_conflicting_customer(self) -> None:
        rows = "A,One,2025-03-01,x,1,1.00,\nA,Two,2025-03-01,y,1,1.00,\n"
        with self.assertRaisesRegex(LedgerError, "line 3"):
            parse_invoices(self.HEADER + rows)

    def test_zero_quantity(self) -> None:
        with self.assertRaisesRegex(LedgerError, "quantity"):
            parse_invoices(self.HEADER + "A,One,2025-03-01,x,0,1.00,\n")


if __name__ == "__main__":
    unittest.main()
