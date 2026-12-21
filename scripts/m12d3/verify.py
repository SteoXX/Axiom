"""Registered foreground checks. Run outside the authorized source tree."""
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
SRC = Path("apps/desktop/src")
REPORTS = {
    "clarification": (
        "Waiting clarification shown as running", "Medium",
        "A project with only a standalone clarification waiting for the user remains in Running work. Independent review also found that failed or pending journal reads classify unknown work as running. The check for waiting plans tests unused code and strict Clippy fails on waiting_without_running.",
        "Filter a project bound to a synthetic clarification in Asking and then Waiting. Compare the settled rows. Run strict workspace Clippy.",
        "Include real execution and mixed work, exclude user-only waiting and do not infer running from unknown or failed reads. Preserve Catalog::busy, concurrent guards and persistence. Test the actual production classification, handle errors explicitly, no warning suppression. Also resolve the grouped typing regression, preserve visible reset and pass native smoke.",
        "Both Asking and Waiting appear in Running work.",
        "The filter wrongly indicates that work is still in progress.",
        "The waiting clarification remains visible after the positive control passed."),
    "reset": (
        "Reset leaves stale search text and breaks native smoke", "High",
        "Reset restores rows but leaves the typed query visible. Reproduced via the desktop keyboard and the WebView smoke. This second repair must complete BOTH reset and the separately confirmed Running defect. The previous grouped repair omitted Running.",
        "Select a project, edit its name, enter an unmatched query, choose Archived and reset. Also exercise the real status filter independently on a nonempty list.",
        "Clear the actual visible search text and status, restore results and preserve selection and draft. Keep rapid typing before AND after reset. Pass native smoke without weakening assertions or introducing sleeps to mask races. Also fix Running to exclude NeedsInput alone, include Running and mixed projects, preserve Catalog::busy, use the existing EN/IT message catalog, remove repeated status mappings and add meaningful status regressions. All grouped requirements are mandatory. No delegation, dependencies or external actions.",
        "Native smoke reports Reset did not preserve the editor or clear filters.",
        "The reset control misrepresents the visible results and the native suite stops.",
        "The Projects stage ran and the reset assertion failed."),
    "syntax": (
        "Projects smoke cannot parse", "High",
        "The new Projects regression redeclares statusFilter in smoke.js. Its status assertion also runs on an already empty list.",
        "Check smoke.js syntax, then run the native Linux smoke. Exercise status independently of search.",
        "JavaScript syntax and native WebView smoke pass. Preserve all prior assertions and add meaningful Projects regression coverage for status, reset, selection, drafts and localization. Keep tests offline, no automation-only production changes.",
        "Duplicate lexical declaration blocks the complete native suite.",
        "Every desktop smoke run loses coverage.",
        "Node reports duplicate statusFilter and the baseline GTK smoke fails before layout."),
    "running": (
        "Waiting work shown as running", "Medium",
        "Projects includes plans that are exclusively NeedsInput. The new status controls also duplicate mappings and use inline strings outside the required EN/IT message catalog.",
        "Recover synthetic projects with only questions, only Running, and both. Select Running work.",
        "Only real running work including mixed projects matches. Preserve Catalog::busy, concurrent edit protection, persistence, registration, permissions and execution. Keep controls keyboard accessible at compact and wide widths. Use the existing message catalog for all new bilingual strings and avoid duplicated status handling. Cover the regression.",
        "All three projects appear.",
        "Users cannot distinguish active work from blocked work.",
        "The waiting-only project appears alongside both positive controls."),
    "typing": (
        "Search drops fast keystrokes", "Medium",
        "The Projects search field loses real keyboard input while the draft control preserves it. Real X11 events expose stale whole-value replacements. The earlier repair fixed typing but broke visible reset. The next fixed reset but reintroduced lost keys. Native smoke alone has passed with this defect.",
        "Type Atlas Project Test via X11 at 18 and 12 ms delays. Compare search and project name after settling.",
        "BOTH grouped defects mandatory. Retain every real keystroke at 12 ms before and after reset. Clear the visible input, status and results restriction on reset. Preserve draft, selection, storage, Unicode and localization. Strengthen smoke to observe rendered draft and results dependent on final input, without arbitrary timing or duplicated checks. Preserve assertions. Exclude waiting-only clarifications and plans and do not assume unknown activity runs. Cover production logic. Fix strict Clippy dead_code on waiting_without_running, no suppressed warnings. No delegation, dependencies or external actions.",
        "At least one settled search string differs while identical control input succeeds.",
        "Results reflect a corrupted query.",
        "Search mismatch after keyboard input with matching draft controls."),
}


def failure(case):
    title, severity, description, steps, expected, observed, impact, evidence = REPORTS[case]
    print("AXIOM_JOURNEY " + json.dumps(dict(
        scenario="projects." + case, title=title, description=description, severity=severity,
        impact=impact, steps=steps, expected=expected, observed=observed,
        environment="Ubuntu GTK WebKit X11, offline synthetic profile", evidence=evidence)))
    raise SystemExit(1)


def check(case, scratch, target):
    env = {k: os.environ[k] for k in (
        "PATH", "LD_LIBRARY_PATH", "LIBRARY_PATH", "PKG_CONFIG_PATH", "CARGO_HOME",
        "CARGO_PROFILE_DEV_DEBUG", "CARGO_PROFILE_TEST_DEBUG", "CARGO_INCREMENTAL",
        "GIT_AUTHOR_NAME", "GIT_AUTHOR_EMAIL", "GIT_COMMITTER_NAME", "GIT_COMMITTER_EMAIL"
    ) if k in os.environ}
    env.update(HOME=scratch, TMPDIR=scratch, TMP=scratch, TEMP=scratch, SQLITE_TMPDIR=scratch,
               XDG_CONFIG_HOME=scratch+"/cfg", XDG_CACHE_HOME=scratch+"/cache",
               XDG_DATA_HOME=scratch+"/data", XDG_STATE_HOME=scratch+"/state", XDG_RUNTIME_DIR=scratch,
               CARGO_TARGET_DIR=target, CARGO_NET_OFFLINE="true", GIT_CONFIG_NOSYSTEM="1",
               GIT_TERMINAL_PROMPT="0", LANG="C.UTF-8", LANGUAGE="en", AXIOM_TEST_AUTOMATION="1",
               GDK_BACKEND="x11", NO_AT_BRIDGE="0", AXIOM_T3_PATH=scratch+"/absent-t3")

    def run(args, data=None):
        start = time.monotonic()
        result = subprocess.run(args, input=data, stdin=subprocess.DEVNULL if data is None else None,
                                env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        output = result.stdout.decode(errors="replace")
        print(args[0], args[1], result.returncode, round(time.monotonic()-start, 2), flush=True)
        if result.returncode:
            if case == "syntax" and args[0] == "node" and "Identifier 'statusFilter' has already been declared" in output:
                failure("syntax")
            if (case == "reset" and args[0] == "xvfb-run"
                    and "AXIOM_SMOKE_STAGE projects" in output.splitlines()
                    and "SMOKE_ERROR Reset did not preserve the editor or clear filters" in output.splitlines()):
                failure("reset")
            print(output[-6500:])
            raise SystemExit(2)
        if args[:2] == ["cargo", "test"]:
            print("Passed", sum(map(int, re.findall(r"test result: ok. (\d+) passed", output))))
        return output

    if case in ("syntax", "suite"):
        run(["node", "--input-type=module", "--check"], (SRC / "smoke.js").read_bytes())
        if case == "syntax":
            return
    seed = HERE / "dependencies"
    if seed.is_dir():
        shutil.copytree(seed, target, dirs_exist_ok=True, symlinks=True)
    desktop = str(Path(target) / "debug/axiom-desktop")
    display = ["xvfb-run", "-a", "-s", "-screen 0 1920x1080x24 -nolisten tcp", "dbus-run-session", "--", "python3", "-B"]
    if case == "suite":
        for args in ("cargo fmt --all -- --check", "cargo clippy --workspace --all-targets --locked -- -D warnings",
                     "cargo test --workspace --locked", "cargo build --workspace --locked", "python3 scripts/check_docs.py"):
            run(args.split())
        smoke = run(display + ["scripts/smoke_desktop.py", desktop, "linux/x86_64"])
        assert "AXIOM_SMOKE_RENDERED" in smoke
        print("Native WebView passed")
        return
    run(["cargo", "build", "--locked", "-p", "axiom-desktop"])
    if case == "reset":
        smoke = run(display + ["scripts/smoke_desktop.py", desktop, "linux/x86_64"])
        assert "AXIOM_SMOKE_RENDERED" in smoke
        print("Native WebView reset passed")
        return
    if case == "clarification":
        for phase in ("Asking", "Waiting"):
            folder = Path(scratch) / phase
            folder.mkdir()
            out = run(display + [str(HERE / "cases.py"), str(folder), desktop, phase])
            observations = re.findall(r"^OBSERVATION (\w+)$", out, re.M)
            if phase == "Waiting" and observations == ["waiting"]:
                failure(case)
            assert observations == ["pass"], observations
        print("clarification passed")
        return
    out = run(display + [str(HERE / "cases.py"), scratch, desktop, case])
    observations = re.findall(r"^OBSERVATION (\w+)$", out, re.M)
    if observations == [{"typing": "lost", "running": "waiting"}[case]]:
        failure(case)
    assert observations == ["pass"], observations
    print(case, "passed")


if __name__ == "__main__":
    assert sys.argv[1] in (*REPORTS, "suite")
    root = Path(os.environ["CARGO_TARGET_DIR"]).resolve()
    root.mkdir(exist_ok=True, parents=True)
    with tempfile.TemporaryDirectory(dir="/tmp", prefix="ax3-") as work, tempfile.TemporaryDirectory(dir=root) as build:
        check(sys.argv[1], work, build)
