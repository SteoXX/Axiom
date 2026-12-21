"""Keyboard binding for the frozen M12D oracle on the Linux GTK desktop."""
import re
import subprocess
import sys
import time
from pathlib import Path

import gi
gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, GLib, Gtk

from desktop_alpha import Atspi, Desktop, name, state, wait_for, xdotool
import acceptance


class Projects:
    def __init__(self, desktop):
        self.app = desktop
        self.language = "en"
        self.last = None

    def text(self, en, it):
        return en if self.language == "en" else it

    def control(self, role, label):
        return self.app.find(label, lambda n: n.get_role_name() == role and name(n) == label)

    def search(self):
        return self.control("entry", self.text("Search projects and repositories", "Cerca progetti e repository"))

    def status(self):
        return self.control("combo box", self.text("Project status", "Stato progetto"))

    def clear(self):
        return self.control("button", self.text("Reset filters", "Reimposta filtri"))

    def draft(self):
        return self.control("entry", self.text("Project name", "Nome progetto"))

    def key(self, key):
        self.app.key(key)
        time.sleep(0.10)

    def replace(self, n, value):
        self.app.focus(n)
        self.key("ctrl+a")
        if value:
            # Deliver the exact Unicode string. The X11 keymap maps À to à.
            clip = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
            clip.set_text(value, -1)
            GLib.timeout_add(45, lambda: (subprocess.Popen(["xdotool", "key", "--clearmodifiers", "ctrl+v"]), False)[1])
            GLib.timeout_add(350, lambda: (Gtk.main_quit(), False)[1])
            Gtk.main()
        else:
            self.key("BackSpace")
        assert Atspi.Text.get_text(n, 0, -1) == value

    def prepare(self, language, size, selected, draft):
        if language != self.language:
            self.app.activate("^" + self.text("Italiano", "English") + "$")
            self.language = language
            time.sleep(0.35)
        self.app.size = size
        xdotool("windowsize", self.app.window, *size)
        time.sleep(0.35)
        self.prefix = f"{language}-{size[0]}"
        self.app.pressed("^" + selected + "$")
        self.replace(self.draft(), draft)
        self.app.focus(self.search())
        self.app.screenshot("after-" + self.prefix)

    def visible(self):
        controls = self.app.nodes(lambda n: n.get_role_name() in ("button", "toggle button"))
        labels = [name(n) for n in controls]
        first = labels.index(name(self.clear())) + 1
        end = labels.index(self.text("Refresh", "Aggiorna"), first)
        rows = [re.sub(" (Active work|Archived|Lavoro in corso|Archiviato)$", "", label)
                for label in labels[first:end]]
        assert len(rows) == len(set(rows))
        return set(rows)

    def query(self):
        return Atspi.Text.get_text(self.search(), 0, -1)

    def filter(self, query, status):
        if self.query() != query:
            self.replace(self.search(), query)
        self.app.focus(self.status())
        self.key("Home")
        for _ in range(["all", "active", "archived", "running"].index(status)):
            self.key("Down")
        self.key("Return")
        self.key("Escape")
        self.app.focus(self.search())
        assert self.query() == query
        self.last = (query, status)
        if self.last == ("aTLAs", "running"):
            self.app.screenshot("running-" + self.prefix)
        print(self.prefix, self.last, sorted(self.visible()), flush=True)

    def assert_local_empty_state(self, language):
        expected = self.text("No projects match. Try another search or reset filters.",
                             "Nessun progetto corrispondente. Prova un'altra ricerca o reimposta i filtri.")
        self.app.find(expected, lambda n: n.get_role_name() == "status bar"
                      and Atspi.Text.get_text(n, 0, -1) == expected)
        if self.last[0] == "unlisted-027":
            self.app.screenshot("empty-" + self.prefix)

    def editor(self):
        selected = self.control("heading", acceptance.PLUS)
        if acceptance.PLUS in self.visible():
            self.app.pressed("^" + acceptance.PLUS + "$")
        return name(selected), Atspi.Text.get_text(self.draft(), 0, -1)

    def reset(self):
        self.app.focus(self.clear())
        self.key("Return")

    def check_tab_order_and_bounds(self, language, size):
        self.app.focus(self.control("toggle button", self.text("New project", "Nuovo progetto")))
        controls = [self.search, self.status, self.clear]
        boxes = []
        for i, control in enumerate(controls):
            self.key("Tab")
            n = control()
            assert state(n, Atspi.StateType.FOCUSED), name(n)
            rect = n.get_component_iface().get_extents(Atspi.CoordType.SCREEN)
            x, y, w, h = rect.x, rect.y, rect.width, rect.height
            assert 0 <= x < x+w <= size[0] and 0 <= y < y+h <= size[1], (x, y, w, h)
            for a, b, c, d in boxes:
                assert x+w <= a or x >= a+c or y+h <= b or y >= b+d
            boxes.append((x, y, w, h))
            self.app.screenshot(f"focus-{self.prefix}-{i}")
        self.key("Tab")
        for control in reversed(controls):
            self.key("shift+Tab")
            assert state(control(), Atspi.StateType.FOCUSED), name(control())
        print(self.prefix, boxes, flush=True)

if __name__ == "__main__":
    base = Path(sys.argv[1]).resolve()
    app = Desktop(Path(sys.argv[2]).resolve(), base / "profile", base / "config", base / "images")
    try:
        app.start((1440, 900))
        time.sleep(1)
        app.activate("^Projects$")
        wait_for("project loaded", lambda: state(app.button("^Atlas Plus$"), Atspi.StateType.SENSITIVE))
        time.sleep(0.5)
        app.activate("^Atlas Plus$")
        time.sleep(0.5)
        acceptance.check(Projects(app), app.profile)
    finally:
        try:
            if app.process and app.process.poll() is None:
                app.stop_engine()
        finally:
            app.cleanup()
