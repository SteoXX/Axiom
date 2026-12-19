"""Drive a fresh Linux WebKit view against the actual synthetic application."""
from pathlib import Path
import sys

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("WebKit2", "4.1")
from gi.repository import GLib, Gtk, WebKit2

window = Gtk.Window()
view = WebKit2.WebView.new_with_context(WebKit2.WebContext.new_ephemeral())
window.add(view)
window.show_all()
success = False


def poll(_view, result):
    global success
    try:
        answer = view.evaluate_javascript_finish(result).to_string()
    except GLib.Error as error:
        print(error, file=sys.stderr)
        Gtk.main_quit()
        return
    if answer == "waiting":
        GLib.timeout_add(100, check)
    else:
        print(answer)
        success = answer == "PASS browser"
        Gtk.main_quit()


def check():
    view.evaluate_javascript("window.testResult || 'waiting'", -1, None, None, None, poll)
    return False


def loaded(_view, event):
    if event == WebKit2.LoadEvent.FINISHED:
        view.evaluate_javascript(Path(__file__).with_name("web.js").read_text(), -1, None, None, None, None)
        check()


view.connect("load-changed", loaded)
view.load_uri(sys.argv[1])
GLib.timeout_add_seconds(20, Gtk.main_quit)
Gtk.main()
sys.exit(0 if success else 1)
