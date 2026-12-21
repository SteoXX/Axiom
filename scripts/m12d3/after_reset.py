"""Run after the frozen checks in a fresh copy of the M12D.2 desktop fixture."""
from pathlib import Path
import sys
import time

from binding import Atspi, Desktop, Projects, acceptance, state, wait_for, xdotool


def check(app):
    app.start((1440, 900))
    time.sleep(1)
    app.activate("^Projects$")
    wait_for("ready", lambda: state(app.button("^Atlas Plus$"), Atspi.StateType.SENSITIVE))
    time.sleep(0.5)
    app.activate("^Atlas Plus$")
    time.sleep(0.6)
    ui = Projects(app)
    ui.prepare("en", (1440, 900), "Atlas Plus", "Unsaved draft")
    before = acceptance.snapshot(app.profile)
    for index in range(3):
        ui.filter("unlisted-027", "archived")
        assert not ui.visible()
        ui.reset()
        time.sleep(0.4)
        assert ui.query() == "" and ui.visible() == acceptance.ALL
        app.focus(ui.search())
        xdotool("type", "--clearmodifiers", "--delay", 12, "mercury-api")
        time.sleep(0.5)
        print(index, ui.query(), ui.visible(), ui.editor(), flush=True)
        assert ui.query() == "mercury-api" and ui.visible() == {"Atlas"}
        assert ui.editor() == ("Atlas Plus", "Unsaved draft")
        assert acceptance.snapshot(app.profile) == before
    app.screenshot("after-repeated-reset")


if __name__ == "__main__":
    base = Path(sys.argv[1]).resolve()
    app = Desktop(Path(sys.argv[2]).resolve(), base / "profile", base / "config", base / "images")
    try:
        check(app)
    finally:
        try:
            if app.process and app.process.poll() is None:
                app.stop_engine()
        finally:
            app.cleanup()
