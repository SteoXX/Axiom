#!/usr/bin/env python3
"""Exercise the real Linux GTK/WebKit Axiom process in an isolated X11 display."""
import argparse
from contextlib import suppress
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time

import gi

gi.require_version("Atspi", "2.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Atspi, Gdk, GLib


def wait_for(description, check):
    limit = time.monotonic() + 10
    last_error = None
    while time.monotonic() < limit:
        try:
            if value := check():
                return value
        except GLib.Error as error:
            last_error = error
        time.sleep(0.06)
    raise AssertionError(f"Timed out waiting for {description}. {last_error or ''}")


def xdotool(*args):
    return subprocess.check_output(["xdotool", *map(str, args)], text=True).strip()


def descendants(node):
    yield node
    for index in range(node.get_child_count()):
        if child := node.get_child_at_index(index):
            yield from descendants(child)


def name(node):
    value = node.get_name()
    if not value and node.get_role_name() in {"paragraph", "text", "static", "label", "description term", "description value"}:
        if "Text" in node.get_interfaces():
            value = Atspi.Text.get_text(node, 0, -1)
    return " ".join((value or "").split())


def state(node, kind):
    return node.get_state_set().contains(kind)


class Desktop:
    def __init__(self, binary, profile, config, images):
        self.binary = binary
        self.profile = profile
        self.config = config
        self.images = images
        self.process = None
        self.window = None
        self.size = None
        self.log = config / "desktop.log"

    def environment(self):
        env = os.environ.copy()
        env.pop("WAYLAND_DISPLAY", None)
        env.pop("AXIOM_DESKTOP_SMOKE", None)
        env.update(
            AXIOM_DATA_DIR=str(self.profile),
            AXIOM_T3_PATH=str(self.config / "absent-t3"),
            GDK_BACKEND="x11",
            NO_AT_BRIDGE="0",
            XDG_CONFIG_HOME=str(self.config),
        )
        return env

    def start(self, size, scale=1, locale="en"):
        assert self.process is None
        self.size = size
        env = self.environment()
        env.update(GDK_SCALE=str(scale), LANGUAGE=locale)
        with self.log.open("ab") as log:
            self.process = subprocess.Popen([self.binary], env=env, stdout=log, stderr=log)

        def window_id():
            if self.process.poll() is not None:
                raise RuntimeError(self.log.read_text())
            try:
                return xdotool("search", "--onlyvisible", "--pid", self.process.pid, "--name", "^Axiom$")
            except subprocess.CalledProcessError:
                return None

        self.window = wait_for("the native Axiom window", window_id)
        xdotool("windowmove", self.window, 0, 0)
        xdotool("windowsize", self.window, *size)
        xdotool("windowfocus", self.window)
        self.document()

    def document(self):
        def find():
            desk = Atspi.get_desktop(0)
            for index in range(desk.get_child_count()):
                app = desk.get_child_at_index(index)
                if app is None or app.get_process_id() != self.process.pid:
                    continue
                return next(
                    (node for node in descendants(app) if node.get_role() == Atspi.Role.DOCUMENT_WEB),
                    None,
                )
        return wait_for("the WebKit accessibility document", find)

    def nodes(self, predicate):
        return [node for node in descendants(self.document()) if predicate(node)]

    def find(self, description, predicate):
        return wait_for(description, lambda: next(iter(self.nodes(predicate)), None))

    def text(self, value):
        return self.find(value, lambda node: value in name(node))

    def button(self, pattern):
        return self.find(
            f"button matching {pattern!r}",
            lambda node: node.get_role() in (Atspi.Role.PUSH_BUTTON, Atspi.Role.TOGGLE_BUTTON)
            and re.search(pattern, name(node), flags=re.IGNORECASE),
        )

    def key(self, key):
        xdotool("key", "--clearmodifiers", key)

    def focus(self, button):
        assert button.get_component_iface().grab_focus(), f"Could not focus {name(button)}"
        wait_for(f"focus on {name(button)}", lambda: state(button, Atspi.StateType.FOCUSED))

    def activate(self, pattern):
        self.focus(self.button(pattern))
        self.key("Return")

    def tab_to(self, pattern):
        for _ in range(65):
            focused, = wait_for(
                "a fresh accessibility tree after window or view changes",
                lambda: (self.nodes(lambda node: state(node, Atspi.StateType.FOCUSED)),),
            )
            if any(re.search(pattern, name(node), flags=re.IGNORECASE) for node in focused):
                return
            self.key("Tab")
            time.sleep(0.04)
        raise AssertionError(f"Tab could not reach {pattern!r}")

    def pressed(self, pattern):
        return self.find(
            f"pressed button matching {pattern!r}",
            lambda node: re.search(pattern, name(node), flags=re.IGNORECASE)
            and state(node, Atspi.StateType.PRESSED),
        )

    def dump(self):
        for node in descendants(self.document()):
            value = name(node)
            if value:
                print(node.get_role_name(), value)

    def screenshot(self, image):
        if self.images is None:
            return
        # The accessibility tree can update before the next compositor frame.
        time.sleep(0.12)
        geometry = xdotool("getwindowgeometry", "--shell", self.window)
        width, height = self.size
        assert f"WIDTH={width}\nHEIGHT={height}\n" in geometry, geometry
        assert "X=0\nY=0\n" in geometry, geometry
        self.images.mkdir(parents=True, exist_ok=True)
        surface = Gdk.get_default_root_window()
        pixels = Gdk.pixbuf_get_from_window(surface, 0, 0, width, height)
        assert pixels is not None
        pixels.savev(str(self.images / f"{image}.png"), "png", [], [])

    def cancel_keyboard_close(self):
        close = self.button(r"^Close window$")
        self.focus(close)
        xdotool("keydown", "Return")
        try:
            # Even if focus returns to Close, leaving it must cancel the press.
            self.focus(self.button(r"^Italiano$"))
            self.focus(close)
        finally:
            xdotool("keyup", "Return")
        self.focus(self.button(r"^Italiano$"))

    def close(self):
        self.activate(r"^(Close window|Chiudi finestra)$")
        status = self.process.wait(timeout=10)
        assert status == 0, f"Desktop exited with status {status} on close"
        self.process = None

    def engine_pid(self):
        lock = self.profile / "engine.lock"
        if not lock.is_file():
            return None
        info = lock.stat()
        key = (os.major(info.st_dev), os.minor(info.st_dev), info.st_ino)
        for record in Path("/proc/locks").read_text().splitlines():
            fields = record.split()
            if len(fields) < 6 or fields[1:4] != ["FLOCK", "ADVISORY", "WRITE"]:
                continue
            major, minor, inode = fields[5].split(":")
            if (int(major, 16), int(minor, 16), int(inode)) == key:
                return int(fields[4])
        return None

    def stop_engine(self):
        result = subprocess.run(
            [self.binary, "--quit-engine"],
            env=self.environment(),
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            timeout=10,
        )
        assert result.returncode == 0, result.stdout

    def cleanup(self):
        if self.process is not None and self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()


QUESTION = "How should the date fields be arranged?"
TASKS = (
    "Define the filter contract",
    "Implement date range queries",
    "Build the date range controls",
    "Verify the complete filter",
)
PIPELINE = r"^Pipeline$"
REVIEW_DECISION = r"Review decision|Esamina decisione"
REFRESH = r"^(Refresh|Aggiorna)$"


def rectangle(node):
    return node.get_component_iface().get_extents(Atspi.CoordType.SCREEN)


def assert_fork(app, compact):
    # AT-SPI reads one node at a time. The status strip can appear midway
    # through a read and move the entire canvas. Check a consistent layout.
    previous = None

    def settled():
        nonlocal previous
        boxes = [rectangle(app.button(title)) for title in TASKS]
        geometry = [(r.x, r.y, r.width, r.height) for r in boxes]
        if geometry == previous:
            return boxes
        previous = geometry

    boxes = wait_for("stable task positions", settled)
    assert all(rect.width > 0 and rect.height > 0 for rect in boxes), boxes
    root, left, right, join = boxes
    if compact:
        assert root.y < left.y < right.y < join.y, [(r.x, r.y) for r in boxes]
        assert len({rect.x for rect in boxes}) == 1
        assert all(rect.x + rect.width <= app.size[0] for rect in boxes)
        inspector = app.find(
            "selected task heading",
            lambda node: node.get_role() == Atspi.Role.HEADING and name(node) == TASKS[2],
        )
        assert rectangle(inspector).y >= join.y + join.height
    else:
        assert root.y < left.y == right.y < join.y, [(r.x, r.y) for r in boxes]
        assert left.x + left.width <= right.x
        assert right.x + right.width <= app.size[0]


def check_join(app):
    join = app.button(TASKS[3])
    details = " ".join(name(node) for node in descendants(join))
    assert re.search(r"backend.*ui|ui.*backend", details, flags=re.IGNORECASE), details


def open_waiting_run(app):
    app.text("Example")
    app.tab_to(PIPELINE)
    app.key("Return")
    app.button(TASKS[0])


def assert_inbox(app):
    app.find(
        "Inbox with one waiting question and one worker recovery",
        lambda node: node.get_role() == Atspi.Role.HEADING
        and re.fullmatch(r"(Inbox|Posta in arrivo)\s*·\s*2", name(node)),
    )
    check = r"^(Check original status|Controlla lo stato originale)$"
    app.button(check)
    app.find("offline recovery guidance", lambda node: re.search(
        r"Reconnect the original T3 profile|Riconnetti il profilo T3 originale", name(node)))
    assert len(app.nodes(lambda node: node.get_role() == Atspi.Role.PUSH_BUTTON
                         and re.fullmatch(check, name(node)))) == 1
    app.text(QUESTION)
    app.text("Side by side")
    app.text("Stacked")
    rows = app.nodes(
        lambda node: node.get_role() in (Atspi.Role.PUSH_BUTTON, Atspi.Role.TOGGLE_BUTTON)
        and QUESTION in name(node)
    )
    assert len(rows) == 1, [name(node) for node in rows]


def check_scheduled_run(app):
    picker = app.find("run picker", lambda node: name(node) == "Select run")
    app.focus(picker)
    app.key("End")
    app.pressed(r"^contract · contract · Verified")
    app.button(r"^backend · backend · Outcome unknown")
    app.button(r"^integration · integration · Waiting for dependencies")
    for section in ("Recorded evidence · Checks", "Agent, usage and dependencies"):
        app.focus(app.text(section))
        app.key("Return")
    for label in ("gpt-6.2-sol · Medium", "Observed cost", "Exit code 0"):
        app.text(label)
    app.button(r"^Pause new starts$")
    app.button(r"^Request cancellation$")
    reconcile = app.button(r"^Reconcile and continue$")
    assert not state(reconcile, Atspi.StateType.SENSITIVE)
    app.screenshot("evidence-en-1440x900")
    app.focus(picker)
    app.key("Home")
    app.pressed(TASKS[2])


def check_desktop(app):
    app.start((1920, 1080))
    open_waiting_run(app)
    assert_fork(app, compact=False)
    app.focus(app.button(TASKS[0]))
    app.key("Home")
    app.pressed(TASKS[0])
    app.key("Right")
    app.pressed(TASKS[1])
    app.key("End")
    app.pressed(TASKS[3])
    app.key("Left")
    app.pressed(TASKS[2])
    app.button(REVIEW_DECISION)
    app.screenshot("pipeline-en-1920x1080")
    app.focus(app.text("Agent, usage and dependencies"))
    app.key("Return")
    for label in ("Machine", "Local", "Model", "Observed cost", "Unknown"):
        app.text(label)

    before = rectangle(app.button(TASKS[2])).width
    app.activate(r"Zoom in")
    zoomed = wait_for(
        "greater node width after zoom",
        lambda: width if (width := rectangle(app.button(TASKS[2])).width) > before else None,
    )
    app.activate(REFRESH)
    app.pressed(TASKS[2])
    wait_for("the existing graph zoom", lambda: rectangle(app.button(TASKS[2])).width == zoomed)
    app.activate(r"^Fit$")
    app.activate(r"^Task list$")
    app.pressed(TASKS[2])
    check_join(app)
    app.activate(r"^Graph$")
    app.pressed(TASKS[2])

    app.activate(REVIEW_DECISION)
    assert_inbox(app)
    app.screenshot("inbox-en-1920x1080")
    app.activate("^Check original status$")
    app.text("Status check finished.")
    assert_inbox(app)
    # Keep a local draft through an engine outage. Never submit the decision.
    def choice():
        return app.find("stacked option", lambda node: node.get_role() == Atspi.Role.RADIO_BUTTON
                        and "Stacked" in name(node))

    app.focus(choice())
    app.key("space")
    wait_for("the selected answer", lambda: state(choice(), Atspi.StateType.CHECKED))
    wait_for("Save while connected", lambda: state(app.button("^Save answer$"), Atspi.StateType.SENSITIVE))

    def answer_field():
        return app.find("free text draft", lambda node: node.get_role() == Atspi.Role.ENTRY
                        and "Your answer" in name(node))

    def answer_value():
        return Atspi.Text.get_text(answer_field(), 0, -1)

    app.focus(answer_field())
    xdotool("type", "--clearmodifiers", "--delay", "20", "Year first")
    wait_for("Free text before outage", lambda: answer_value() == "Year first")
    app.stop_engine()
    app.button(r"^Engine disconnected · Reconnect$")
    assert not state(app.button("^Save answer$"), Atspi.StateType.SENSITIVE)
    assert state(choice(), Atspi.StateType.CHECKED)
    app.activate(r"^Engine disconnected · Reconnect$")
    wait_for("Save after reconnect", lambda: state(app.button("^Save answer$"), Atspi.StateType.SENSITIVE))
    assert state(choice(), Atspi.StateType.CHECKED)
    assert answer_value() == "Year first", answer_value()
    print("PASS selected option and typed draft survived disconnection")
    app.activate(REFRESH)
    assert_inbox(app)
    app.activate(r"^Open task in Pipeline")
    app.pressed(TASKS[2])

    original_engine = wait_for("the original engine lock", app.engine_pid)
    app.stop_engine()
    assert app.engine_pid() is None
    app.activate(r"^Engine disconnected · Reconnect$")
    recovered_engine = wait_for("the replacement engine lock", app.engine_pid)
    assert recovered_engine != original_engine
    app.pressed(TASKS[2])
    app.button(REVIEW_DECISION)
    app.activate(REVIEW_DECISION)
    assert_inbox(app)
    app.activate(r"^Open task in Pipeline")
    app.pressed(TASKS[2])
    app.cancel_keyboard_close()
    app.close()
    app.start((1440, 900))
    assert app.engine_pid() == recovered_engine
    app.tab_to(PIPELINE)
    app.key("Return")
    app.pressed(TASKS[2])
    app.button(REVIEW_DECISION)
    assert_fork(app, compact=False)
    app.screenshot("pipeline-en-1440x900")
    check_scheduled_run(app)
    app.activate(REVIEW_DECISION)
    assert_inbox(app)
    app.close()

    app.start((1280, 720))
    app.tab_to(PIPELINE)
    app.key("Return")
    app.pressed(TASKS[2])
    app.activate(r"^Italiano$")
    app.pressed(TASKS[2])
    app.button(REVIEW_DECISION)
    assert_fork(app, compact=False)
    app.screenshot("pipeline-it-1280x720")
    app.close()

    app.start((740, 900))
    app.tab_to(PIPELINE)
    app.key("Return")
    app.pressed(TASKS[2])
    assert_fork(app, compact=True)
    check_join(app)
    app.screenshot("pipeline-en-740x900")
    app.close()

    app.start((1440, 900), scale=2)
    app.tab_to(PIPELINE)
    app.key("Return")
    app.pressed(TASKS[2])
    app.activate(r"^Italiano$")
    assert_fork(app, compact=True)
    check_join(app)
    app.focus(app.button(TASKS[3]))
    app.screenshot("pipeline-it-200-percent")
    app.focus(app.button(REVIEW_DECISION))
    app.screenshot("inspector-it-200-percent")
    app.key("Return")
    assert_inbox(app)
    app.close()

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("profile", type=Path)
    parser.add_argument("--images", type=Path)
    parser.add_argument("--dump", action="store_true", help="Inspect the fixture accessibility tree")
    args = parser.parse_args()
    if not os.environ.get("DISPLAY") or not os.environ.get("DBUS_SESSION_BUS_ADDRESS"):
        parser.error("run under a private Xvfb and dbus-run-session")
    if not all(
        (args.profile / entry).is_file()
        for entry in ("clarifications.sqlite3", ".axiom-alpha-fixture")
    ):
        parser.error("profile must come from the seed_desktop_alpha fixture")
    if not args.binary.is_file() or not os.access(args.binary, os.X_OK):
        parser.error("binary must be a built axiom-desktop executable")
    Atspi.init()
    with tempfile.TemporaryDirectory(prefix="axiom-alpha-native-") as temp:
        config = Path(temp)
        gtk = config / "gtk-3.0"
        gtk.mkdir()
        (gtk / "settings.ini").write_text("[Settings]\ngtk-enable-animations=false\n")
        profile = config / "profile"
        shutil.copytree(args.profile, profile)
        app = Desktop(args.binary.resolve(), profile, config, args.images)
        try:
            if args.dump:
                app.start((1920, 1080))
                app.text("Example")
                app.dump()
                app.close()
            else:
                check_desktop(app)
        except Exception:
            if app.log.exists():
                print(app.log.read_text())
            if app.process is not None and app.process.poll() is None:
                with suppress(GLib.Error):
                    app.dump()
            raise
        finally:
            app.cleanup()
            if app.engine_pid() is not None:
                app.stop_engine()
        if not args.dump:
            print("PASS Linux GTK/WebKit alpha. Graph, list, keyboard, decision round trip, restart and scale.")


if __name__ == "__main__":
    main()
