"""Invoice records."""

from dataclasses import dataclass, field
from datetime import date
from decimal import Decimal


@dataclass(frozen=True)
class LineItem:
    description: str
    quantity: int
    unit_price_cents: int
    tax_rate: Decimal

    @property
    def amount_cents(self) -> int:
        return self.quantity * self.unit_price_cents


@dataclass
class Invoice:
    invoice_id: str
    customer: str
    issued: date
    lines: list[LineItem] = field(default_factory=list)
