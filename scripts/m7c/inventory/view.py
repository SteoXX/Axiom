"""Inventory HTML view."""
from html import escape


def render(select, rows, params):
    items = select(rows)
    return '<ul>' + ''.join('<li>' + escape(row['name']) + '</li>' for row in items) + '</ul>'
