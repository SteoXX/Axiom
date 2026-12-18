"""Prices in integer cents. Rows retain insertion order."""
ITEMS = [
    dict(name="Pen & Ink", category="art", price=100, stock=0),
    dict(name="Paper", category="art", price=200, stock=1),
    dict(name="Tea", category="food", price=200, stock=2),
]


def select(rows, category=None, available=None, low=None, high=None):
    return list(rows)
