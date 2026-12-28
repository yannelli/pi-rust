"""Totals and plain-text statements."""

from collections import defaultdict
from decimal import Decimal

from ledger.models import Invoice
from ledger.money import apply_rate, format_cents


def invoice_subtotal(invoice: Invoice) -> int:
    return sum(line.amount_cents for line in invoice.lines)


def invoice_tax(invoice: Invoice) -> int:
    """Return tax in cents, rounded once per rate."""
    taxable: defaultdict[Decimal, int] = defaultdict(int)
    for line in invoice.lines:
        taxable[line.tax_rate] += line.amount_cents
    return sum(apply_rate(amount, rate) for rate, amount in taxable.items())


def invoice_total(invoice: Invoice) -> int:
    return invoice_subtotal(invoice) + invoice_tax(invoice)


def customer_balances(invoices: list[Invoice]) -> dict[str, int]:
    """Return the total owed in cents per customer, sorted by name."""
    balances: defaultdict[str, int] = defaultdict(int)
    for invoice in invoices:
        balances[invoice.customer] += invoice_total(invoice)
    return dict(sorted(balances.items()))


def render_statement(invoices: list[Invoice]) -> str:
    """Return one block per customer followed by the grand total."""
    output: list[str] = []
    balances = customer_balances(invoices)
    for customer, balance in balances.items():
        output.append(customer)
        owned = [item for item in invoices if item.customer == customer]
        for invoice in sorted(owned, key=lambda item: (item.issued, item.invoice_id)):
            total = format_cents(invoice_total(invoice))
            output.append(f"  {invoice.invoice_id}  {invoice.issued}  {total:>12}")
        output.append(f"  Balance: {format_cents(balance)}")
    output.append(f"Total due: {format_cents(sum(balances.values()))}")
    return "\n".join(output)
