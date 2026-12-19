"""External black-box acceptance. Keep this file outside the worker repository."""
import csv
import io
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from urllib.error import HTTPError
from urllib.request import urlopen
from contextlib import closing


CHECKOUT = Path(sys.argv.pop(1)).resolve()
ROWS = {
    1: ("2026-01-31", "Travel", "Bus", 275),
    2: ("2026-02-01", "Food", 'Caffè, "Roma"', 145),
    3: ("2026-02-02", "Travel", "Train", 2450),
    4: ("2026-02-02", "Food", "Lunch", 1275),
    5: ("2026-02-03", "Books", "Atlas", 1920),
    6: ("2026-02-04", "Home & pets", "One\ntwo", 11),
}


class Acceptance(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        subprocess.run(["dotnet", "build", "src", "--disable-build-servers", "-v:q"], cwd=CHECKOUT,
                       timeout=120, check=True)
        work = tempfile.TemporaryDirectory()
        cls.addClassCleanup(work.cleanup)
        database = Path(work.name) / "independent.db"
        cls.app = subprocess.Popen(
            ["dotnet", "bin/Debug/net10.0/Expenses.dll", "--urls", "http://127.0.0.1:0"],
            cwd=CHECKOUT / "src", env=dict(os.environ, EXPENSE_DB=str(database)),
            stdout=subprocess.PIPE, text=True)
        cls.addClassCleanup(cls.stop)
        cls.url = next(line.split()[-1] for line in cls.app.stdout if "Now listening on:" in line)
        with closing(sqlite3.connect(database)) as db:
            db.execute("INSERT INTO expenses VALUES (6,?,?,?,?)", ROWS[6])
            db.commit()

    @classmethod
    def stop(cls):
        cls.app.terminate()
        try:
            cls.app.wait(timeout=5)
        except subprocess.TimeoutExpired:
            cls.app.kill()
            cls.app.wait()
        cls.app.stdout.close()

    def report(self, query, ids, cents):
        with urlopen(self.url + "/api/expenses" + query, timeout=5) as response:
            rows = [dict(zip(("id", "date", "category", "note", "cents"), (i, *ROWS[i]))) for i in ids]
            self.assertEqual(json.load(response), {"items": rows, "totalCents": cents})

    def test_existing(self):
        with urlopen(self.url + "/health", timeout=5) as response:
            self.assertEqual(json.load(response)["status"], "ready")
        self.report("", [1, 2, 3, 4, 5, 6], 6076)

    def test_inclusive(self):
        self.report("?from=2026-02-01&to=2026-02-02", [2, 3, 4], 3870)
        self.report("?from=2026-02-02&to=2026-02-02", [3, 4], 3725)
        self.report("?from=2026-02-03", [5, 6], 1931)
        self.report("?to=2026-01-31", [1], 275)

    def test_invalid(self):
        for suffix in ("", ".csv"):
            for query in ("?from=2026-02-04&to=2026-02-01", "?to=2026-02-30", "?from=2026-2-1"):
                with self.subTest(suffix=suffix, query=query):
                    with self.assertRaises(HTTPError) as err:
                        with urlopen(self.url + "/api/expenses" + suffix + query, timeout=5):
                            self.fail("Invalid dates accepted")
                    with closing(err.exception):
                        self.assertEqual(err.exception.code, 400)

    def test_unknown(self):
        self.report("?category=food", [], 0)
        self.report("?category=Missing", [], 0)

    def test_combined(self):
        self.report("?from=2026-02-02&to=2026-02-03&category=Food", [4], 1275)
        self.report("?from=&category=Food&to=", [2, 4], 1420)

    def test_empty(self):
        self.report("?from=2027-01-01", [], 0)

    def test_export(self):
        for query, ids in (("?category=Food&from=2026-02-01&to=2026-02-01", [2]),
                           ("?category=Home%20%26%20pets", [6]), ("?to=2024-01-01", [])):
            with self.subTest(query=query):
                try:
                    response = urlopen(self.url + "/api/expenses.csv" + query, timeout=5)
                except HTTPError as error:
                    error.close()
                    self.fail(f"CSV returned HTTP {error.code}")
                with response as r:
                    self.assertEqual(r.headers.get_content_type(), "text/csv")
                    self.assertEqual(r.headers.get_content_disposition(), "attachment")
                    records = list(csv.reader(io.StringIO(r.read().decode("utf-8-sig"), newline=""), strict=True))
                    self.assertEqual(records, [["id", "date", "category", "note", "cents"]] +
                                     [[str(x) for x in (i, *ROWS[i])] for i in ids])

    def test_page(self):
        subprocess.run([sys.executable, "-B", Path(__file__).with_name("web.py"), self.url],
                       check=True, timeout=30)


if __name__ == "__main__":
    unittest.main(verbosity=2)
