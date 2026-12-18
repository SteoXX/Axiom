"""Render a catalog page from a query string, e.g. python3 main.py 'available=yes'."""
import sys
from urllib.parse import parse_qsl
from catalog import ITEMS, select
from view import render

print(render(select, ITEMS, dict(parse_qsl(sys.argv[1] if len(sys.argv) > 1 else ''))))
