# ledger

Reads invoice line items from CSV and produces customer statements.

## CSV format

One row per line item. Rows that share an `invoice_id` form one invoice.

| Column | Example | Notes |
|---|---|---|
| `invoice_id` | `INV-1001` | |
| `customer` | `Acme Co` | Same on every row of an invoice |
| `issued` | `2025-03-04` | ISO date, same on every row of an invoice |
| `description` | `Design work` | |
| `quantity` | `3` | Positive whole number |
| `unit_price` | `1,250.00` | Negative for credits and adjustments |
| `tax_rate` | `0.08` | Fraction from 0 to 1, blank means 0 |

## Usage

```python
from ledger import parse_invoices, render_statement

with open("march.csv", encoding="utf-8") as handle:
    invoices = parse_invoices(handle.read())
print(render_statement(invoices))
```

Tax is calculated once per tax rate on each invoice and rounded half up.

## Tests

```
python3 -m unittest -q
```
