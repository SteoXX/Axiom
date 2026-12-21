"""Supplemental input stress comparison, outside the frozen oracle."""
import sys
import time
from pathlib import Path

from binding import Atspi, Desktop, Projects, state, wait_for, xdotool


def probe(app):
    app.start((1440, 900))
    time.sleep(1)
    app.activate("^Projects$")
    wait_for("ready", lambda: state(app.button("^Atlas Plus$"), Atspi.StateType.SENSITIVE))
    time.sleep(0.5)
    app.activate("^Atlas Plus$")
    time.sleep(0.6)
    ui = Projects(app)
    for delay in (120, 75, 45, 30, 18, 12):
        for target in [ui.draft, ui.search]:
            values = []
            for _ in range(3):
                app.focus(target())
                ui.key("ctrl+a")
                xdotool("type", "--clearmodifiers", "--delay", delay, "Atlas Project Test")
                time.sleep(0.3)
                values.append(Atspi.Text.get_text(target(), 0, -1))
            print(delay, target.__name__, values, flush=True)
            if target == ui.search and len(set(values)) > 1:
                app.screenshot("speed-" + str(delay))


if __name__ == "__main__":
    base = Path(sys.argv[1]).resolve()
    desktop = Desktop(Path(sys.argv[2]).resolve(), base / "profile", base / "config", base / "images")
    try:
        probe(desktop)
    finally:
        try:
            if desktop.process and desktop.process.poll() is None:
                desktop.stop_engine()
        finally:
            desktop.cleanup()
