"""Offline native regressions for the M12D.3 Projects recovery."""
import json
from pathlib import Path
import sqlite3
import sys
import time

from binding import Projects, Desktop, Atspi, name, state, wait_for, xdotool


def activity_fixture(profile):
    sys.path.insert(0, str(Path.cwd() / "scripts"))
    from smoke_desktop import seed_inbox
    seed_inbox(profile)
    # Extend the synthetic migration fixture only. No decisions or receipts.
    with sqlite3.connect(profile / "clarifications.sqlite3") as db:
        raw = db.execute("SELECT state FROM planning WHERE run_id LIKE '%000030'").fetchone()[0]
        waiting = json.loads(raw)
        assert "NonExecutable" in waiting["state"]
        waiting["state"] = {"NeedsInput": {"question": "Choose a locale?", "reason": "Fixture"}}
        db.execute("UPDATE planning SET state=? WHERE run_id=?", (json.dumps(waiting), waiting["input"]["run"]))


def recover(ui, suffix, title):
    app = ui.app
    ui.replace(ui.draft(), title)
    time.sleep(0.25)
    nodes = app.nodes(lambda n: True)
    i = next(i for i, n in enumerate(nodes) if name(n).endswith(suffix))
    button = next(n for n in nodes[i + 1:] if n.get_role_name() == "button")
    assert name(button) == "Recover project" and state(button, Atspi.StateType.SENSITIVE)
    app.focus(button)
    ui.key("Return")
    app.button("^" + title + " Active work$")
    wait_for("ready", lambda: state(app.button("^New project$"), Atspi.StateType.SENSITIVE))


def running(ui):
    for i, (suffix, title) in enumerate([("000002", "Waiting only"), ("000031", "Mixed work"),
                                         ("000041", "Running only")]):
        if i:
            ui.app.activate("^New project$")
            time.sleep(0.4)
        recover(ui, suffix, title)
        time.sleep(0.4)
    ui.prefix = "activity"
    assert ui.visible() == {"Waiting only", "Running only", "Mixed work"}
    ui.filter("", "running")
    ui.app.screenshot("activity")
    actual = ui.visible()
    assert {"Mixed work", "Running only"} <= actual, "Running or mixed work missing"
    return "waiting" if "Waiting only" in actual else "pass"


def typing(ui):
    app = ui.app
    app.activate("^New project$")
    time.sleep(0.5)
    phrase = "Atlas Project Test"
    failures = 0
    for target in (ui.draft, ui.search):
        for delay in (18, 12, 12):
            app.focus(target())
            ui.key("ctrl+a")
            xdotool("type", "--clearmodifiers", "--delay", delay, phrase)
            time.sleep(0.4)
            value = Atspi.Text.get_text(target(), 0, -1)
            print(target.__name__, delay, repr(value), flush=True)
            if target == ui.draft:
                assert value == phrase, "Keyboard control failed"
            elif value != phrase:
                failures += 1
    assert Atspi.Text.get_text(ui.draft(), 0, -1) == phrase
    app.screenshot("typing")
    return "lost" if failures else "pass"


def seed_clarification(profile, phase):
    run = dict(profile="local/t3@0.1.16/codex/gpt-6.2-sol/medium", revision=1,
               id="41000000-0000-4000-8000-000000000250", project="0e21221e-aae3-4022-a976-3df0b6842371",
               thread="41000000-0000-4000-8000-000000000251", first="41000000-0000-4000-8000-000000000252",
               answer_key=None, second=None, phase=phase)
    with sqlite3.connect(profile / "clarifications.sqlite3") as db:
        assert db.execute("SELECT count(*) FROM clarifications").fetchone() == (0,)
        db.execute("INSERT INTO clarifications(revision,state) VALUES(1,?)", (json.dumps(run),))
    return run["project"]


def clarification(ui, project, phase):
    app = ui.app
    app.activate("^New project$")
    time.sleep(0.5)
    ui.replace(ui.draft(), "Clarification")
    field = app.find("T3", lambda n: n.get_role_name() == "entry" and "T3 project ID" in name(n))
    ui.replace(field, project)
    app.activate("^Save$")
    app.button("^Clarification Active work$")
    time.sleep(0.5)
    ui.prefix = phase
    assert ui.visible() == {"Clarification"}
    ui.filter("", "running")
    time.sleep(1)
    app.screenshot(phase)
    actual = ui.visible()
    print("settled", phase, actual, flush=True)
    if phase == "Asking":
        assert actual == {"Clarification"}
    elif actual:
        assert actual == {"Clarification"}
        return "waiting"
    return "pass"


def main(folder, binary, case):
    profile = folder / "profile"
    profile.mkdir()
    (folder / "config").mkdir()
    activity_fixture(profile)
    if case in ("Waiting", "Asking"):
        project = seed_clarification(profile, case)
    app = Desktop(binary, profile, folder / "config", folder / "images")
    try:
        app.start((1440, 900))
        time.sleep(1)
        app.activate("^Projects$")
        time.sleep(0.8)
        wait_for("ready", lambda: state(app.button("^New project$"), Atspi.StateType.SENSITIVE))
        if case in ("Waiting", "Asking"):
            outcome = clarification(Projects(app), project, case)
        else:
            outcome = {"running": running, "typing": typing}[case](Projects(app))
    finally:
        try:
            if app.process and app.process.poll() is None:
                app.stop_engine()
        finally:
            app.cleanup()
    print("OBSERVATION", outcome, flush=True)


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3])
