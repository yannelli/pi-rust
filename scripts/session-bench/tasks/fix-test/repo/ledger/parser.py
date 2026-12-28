"""CSV text to Invoice records."""

import csv
import io
from datetime import date
from decimal import Decimal, InvalidOperation

from ledger.models import Invoice, LineItem
from ledger.money import parse_amount

COLUMNS = (
    "invoice_id",
    "customer",
    "issued",
    "description",
    "quantity",
    "unit_price",
    "tax_rate",
)


class LedgerError(ValueError):
    """Raised when the CSV cannot be read as a ledger."""


def parse_invoices(text: str) -> list[Invoice]:
    """Return invoices in the order their first row appears."""
    reader = csv.DictReader(io.StringIO(text))
    missing = [name for name in COLUMNS if name not in (reader.fieldnames or [])]
    if missing:
        raise LedgerError(f"missing columns: {', '.join(missing)}")

    invoices: dict[str, Invoice] = {}
    for row in reader:
        try:
            _add_row(invoices, row)
        except (ValueError, InvalidOperation) as error:
            raise LedgerError(f"line {reader.line_num}: {error}") from error
    return list(invoices.values())


def _add_row(invoices: dict[str, Invoice], row: dict[str, str]) -> None:
    invoice_id = row["invoice_id"].strip()
    if not invoice_id:
        raise ValueError("invoice_id is blank")
    customer = row["customer"].strip()
    issued = date.fromisoformat(row["issued"].strip())

    invoice = invoices.get(invoice_id)
    if invoice is None:
        invoice = invoices[invoice_id] = Invoice(invoice_id, customer, issued)
    elif (invoice.customer, invoice.issued) != (customer, issued):
        raise ValueError(f"{invoice_id} has conflicting customer or date")

    invoice.lines.append(_parse_line(row))


def _parse_line(row: dict[str, str]) -> LineItem:
    quantity = int(row["quantity"])
    if quantity <= 0:
        raise ValueError("quantity must be positive")
    tax_rate = Decimal(row["tax_rate"].strip() or "0")
    if not 0 <= tax_rate <= 1:
        raise ValueError("tax_rate must be between 0 and 1")
    return LineItem(
        description=row["description"].strip(),
        quantity=quantity,
        unit_price_cents=parse_amount(row["unit_price"]),
        tax_rate=tax_rate,
    )
