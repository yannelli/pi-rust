# shiprate

Parcel shipping rates for a small fulfilment team. Standard library only.

## Layout

- `shiprate/carriers/` - carrier records and the registry
- `shiprate/quoting/` - price a parcel, compare carriers
- `shiprate/admin.py` - suspend and reinstate carriers
- `shiprate/report.py` - carrier status lines for the ops dashboard

## Carriers

`get_carrier(registry, code)` returns the carrier registered under `code`.
Codes are case-insensitive and surrounding whitespace is ignored. An unknown
code raises `UnknownCarrierError`.

A suspended carrier stays in the registry so it can be reinstated later. It
cannot be quoted, and carrier comparison leaves it out.

## Money and weight

Prices are integer cents and weights are integer grams. A parcel is billed on
the larger of its actual and volumetric weight, rounded up to a whole kilogram.

## Tests

    python3 -m unittest -q
