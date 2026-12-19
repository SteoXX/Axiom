"""Exercise the committed cart with fresh synthetic rows on every attempt."""
import json
import os
from pathlib import Path
import sqlite3
import sys

from cart import total

mode = sys.argv[1]
count = {"single": 1, "pair": 2, "trio": 3}.get(mode, 2)
price = 125
path = Path(os.environ["AXIOM_TEST_DB"])
assert not path.exists()
with sqlite3.connect(path) as db:
    db.execute("CREATE TABLE cart (price INTEGER, count INTEGER)")
    db.execute("INSERT INTO cart VALUES (?, ?)", (price, count))
    actual = total(db)

expected = price * count
if actual == expected:
    sys.exit(0)

report = dict(
    scenario="cart.multi-unit",
    title="Cart total ignores quantity",
    description="The total after saving the cart differs from the subtotal.",
    severity="High",
    impact="Incorrect amount due",
    steps=f"Add {count} units at {price} cents each and open the saved cart.",
    expected=f"{expected} cents",
    observed=f"{actual} cents",
    environment="Synthetic SQLite cart",
    evidence=f"units={count}, cents={price}, total={actual}",
)
if mode == "change":
    Path("cart.py").write_text("edited in a disposable copy")
print("AXIOM_JOURNEY", json.dumps(report))
sys.exit(1)
