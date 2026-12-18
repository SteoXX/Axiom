"""Frozen external checks. Run with python3 -B from a candidate checkout."""
import copy
import csv
import io
import itertools
from pathlib import Path
import sys
from unittest import TestCase

sys.path.insert(0, str(Path.cwd()))
test = TestCase()
mode = sys.argv[1]
if mode not in ('backend', 'frontend', 'joined', 'expenses'):
    raise ValueError(mode)
if mode in ('backend', 'joined'):
    from catalog import ITEMS, select
    rows = ITEMS + [dict(name="Free", category="a", stock=0, price=0)]
    initial = copy.deepcopy(rows)
    for cat, stock, low, high in itertools.product(
            (None, 'art', 'food', 'ART', ''), (None, True, False),
            (None, 0, 100, 200), (None, 0, 100, 200)):
        if low is not None and high is not None and low > high:
            test.assertRaises(ValueError, select, rows, cat, stock, low, high)
            continue
        expected = [r for r in initial if (cat is None or cat == r['category'])
                    and (stock is None or bool(r['stock']) == stock)
                    and (low is None or low <= r['price'])
                    and (high is None or high >= r['price'])]
        actual = select(rows, cat, stock, low, high)
        test.assertIsNot(actual, rows)
        test.assertEqual(actual, expected)
    for key in ('low', 'high'):
        test.assertRaises(ValueError, select, rows, **{key: -1})
    test.assertEqual(rows, initial)
if mode in ('frontend', 'joined'):
    from view import render
    from unittest.mock import Mock
    bad = '<p>Invalid filters</p>'
    for params, filters in [({}, (None,)*4), (dict(category='', available='', high='', low=''), (None,)*4),
                            (dict(category='art', available='no', low='0', high='001'), ('art', False, 0, 1)),
                            (dict(available='yes'), (None, True, None, None))]:
        spy = Mock(return_value=[dict(name='<&>')])
        test.assertEqual(render(spy, [], params), '<ul><li>&lt;&amp;&gt;</li></ul>')
        spy.assert_called_once_with([], **dict(zip(('category', 'available', 'low', 'high'), filters)))
    for params in (dict(available='true'), dict(low='-1'), dict(high='８'), dict(low=' 2'), dict(high='1.5')):
        test.assertEqual(render(lambda *a, **k: [], [], params), bad)
    test.assertEqual(render(Mock(side_effect=ValueError), [], {}), bad)
if mode == 'joined':
    test.assertEqual(render(select, ITEMS, dict(category='art', low='200', available='yes')), '<ul><li>Paper</li></ul>')
    test.assertEqual(render(select, ITEMS, dict(available='no')), '<ul><li>Pen &amp; Ink</li></ul>')
    test.assertEqual(render(select, ITEMS, dict(high='0')), '<ul></ul>')
    test.assertEqual(render(select, ITEMS, dict(low='3', high='2')), bad)
if mode == 'expenses':
    from report import export_csv
    fields = ['date', 'category', 'note', 'cents']
    rows = [dict(cents=-i, category=cat, note='È, "a"\nb', date='2026-12-18')
            for i, cat in enumerate(('Food', '', 'food', 'Food'))]
    initial = copy.deepcopy(rows)
    for category in (None, '', 'Food', 'missing'):
        buf = io.StringIO(newline='')
        writer = csv.DictWriter(buf, fields)
        writer.writeheader()
        writer.writerows(r for r in initial if category is None or category == r['category'])
        test.assertEqual(export_csv(rows, category), buf.getvalue())
        test.assertEqual(rows, initial)
    test.assertEqual(export_csv([]), 'date,category,note,cents\r\n')
print(mode, 'PASS')
