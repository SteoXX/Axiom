"""External Projects oracle. Bind controls by their accessible roles after inspection."""
from hashlib import sha256
from pathlib import Path
import sqlite3

LIVE, MAIN, OLD, CITY, PLUS = "Atlas Live", "Atlas", "Atlas Archive", "Città Δelta", "Atlas Plus"
ALL = {LIVE, MAIN, OLD, CITY, PLUS}
SIZES = [(1440, 900), (830, 700)]
LANGUAGES = ["en", "it"]
CASES = [
    ("name", "Atlas P", "all", {PLUS}),
    ("similar", "Atlas", "all", ALL - {CITY}),
    ("repository", "mercury-api", "all", {MAIN}),
    ("first repository", "river-ui", "all", {MAIN}),
    ("path", "orchid lab/river", "all", {MAIN}),
    ("case", "aTlAs lIvE", "all", {LIVE}),
    ("unicode", "CITTÀ δELTA", "all", {CITY}),
    ("empty", "", "all", ALL),
    ("active", "", "active", ALL - {OLD}),
    ("combined", "atlas", "active", {MAIN, PLUS, LIVE}),
    ("archived", "", "archived", {OLD}),
    ("archived repository", "polaris", "archived", {OLD}),
    ("running", "", "running", {LIVE}),
    ("combined running", "aTLAs", "running", {LIVE}),
    ("empty result", "mercury-api", "running", set()),
    ("no result", "unlisted-027", "all", set()),
]


def snapshot(profile):
    """Compare committed application records and desktop selection, ignoring SQLite internals."""
    with sqlite3.connect((profile / "clarifications.sqlite3").as_uri() + "?mode=ro", uri=True) as db:
        db.execute("BEGIN")
        assert db.execute("PRAGMA integrity_check").fetchone() == ("ok",)
        digest = sha256()
        for row in db.iterdump():
            digest.update(row.encode())
    return digest.digest(), (profile / "desktop-selection-v1").read_bytes()


def check(ui, profile):
    """Run on a seeded, offline desktop with Atlas Plus selected. Use keyboard input only."""
    for language in LANGUAGES:
        for size in SIZES:
            ui.prepare(language, size, PLUS, "Unsaved draft")
            assert ui.visible() == ALL
            before = snapshot(Path(profile))
            for label, query, status, expected in CASES:
                ui.filter(query, status)
                assert ui.visible() == expected, (label, ui.visible(), expected)
                if not expected:
                    ui.assert_local_empty_state(language)
                assert ui.editor() == (PLUS, "Unsaved draft"), label
                assert snapshot(Path(profile)) == before, label
            ui.filter("unlisted-027", "archived")
            assert not ui.visible()
            ui.reset()
            assert ui.visible() == ALL and ui.query() == ""
            assert ui.editor() == (PLUS, "Unsaved draft")
            assert snapshot(Path(profile)) == before
            ui.check_tab_order_and_bounds(language, size)
            print(language, size, "passed")
