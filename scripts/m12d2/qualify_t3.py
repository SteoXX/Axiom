#!/usr/bin/python3 -I
"""M12D2 only. The installed engine must use this launcher for every T3 command."""
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile
import sys

sys.dont_write_bytecode = True
SCRIPTS = Path(__file__).resolve().parents[1]
sys.path[:0] = [str(SCRIPTS / "m8"), str(SCRIPTS)]
import qualify_t3 as guard
from qualify_t3 import require
import serve_workers as supervisor


def private_home():
    home = Path(os.environ["T3CODE_HOME"])
    require(home == Path(os.environ["AXIOM_M12D2_HOME"]) and home.is_absolute()
            and home.resolve() == home and home.is_dir() and home.stat().st_uid == os.getuid()
            and not home.stat().st_mode & 0o077)
    marker = home / ".axiom-worker-home"
    require(not marker.is_symlink() and marker.is_file() and marker.stat().st_size == len(supervisor.MARKER)
            and marker.read_bytes() == supervisor.MARKER)
    return home


def check_runtime(cli):
    # This qualification uses the native Linux payload, not an npm shim.
    host = cli.resolve(strict=True).with_name("codex-code-mode-host")
    require(host.is_file() and os.access(host, os.X_OK))
    scratch = Path(os.environ["SQLITE_TMPDIR"])
    require(scratch.is_absolute() and scratch.resolve() == scratch and scratch.is_dir()
            and scratch.stat().st_uid == os.getuid() and not scratch.stat().st_mode & 0o077)
    # Check the inherited filesystem policy, never open a provider database.
    with tempfile.TemporaryFile(dir=scratch) as file:
        file.write(b"scratch")
    db = sqlite3.connect(":memory:")
    try:
        db.execute("PRAGMA temp_store=FILE")
        db.execute("PRAGMA temp.cache_size=8")
        db.execute("CREATE TEMP TABLE probe AS SELECT randomblob(1048576) AS payload")
        require(db.execute("SELECT length(payload) FROM probe").fetchone() == (1048576,))
    finally:
        db.close()


def subscription():
    cli = Path(os.environ["AXIOM_M12D2_CODEX"])
    require(cli.is_absolute() and cli.name == "codex" and cli.is_file())
    check_runtime(cli)
    for args, expected in [(["--version"], b"codex-cli 0.178.0"),
                           (["login", "status"], b"Logged in using ChatGPT")]:
        result = subprocess.run([cli, *args], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                stdin=subprocess.DEVNULL, timeout=10)
        require(result.returncode == 0 and result.stdout.splitlines()[-1:] == [expected])


def serve(t3):
    private_home()
    require(Path("/etc/codex/requirements.toml").read_bytes() == supervisor.POLICY
            and os.environ.get("T3CODE_CODEX_LAUNCH_ARGS") == supervisor.ARGS
            and os.environ["AXIOM_CODEX_PATH"] == os.environ["AXIOM_M12D2_CODEX"])
    require(t3.is_absolute() and t3.is_file() and not t3.samefile(__file__)
            and guard.read(t3, ["--version"]).strip() == b"t3 v0.1.16")
    subscription()
    # Keep the PID for the embedded supervisor's policy receipt. No model turn.
    os.execv(t3, [str(t3), "serve", "--host", "127.0.0.1"])


def run(args):
    require(not any(os.environ.get(key) for key in ("OPENAI_API_KEY", "CODEX_API_KEY", "OPENAI_BASE_URL")))
    if args == ["serve", "--host", "127.0.0.1"]:
        serve(Path(os.environ["AXIOM_M12D2_T3"]))
    if args[:2] == ["thread", "start"] and args != ["thread", "start", "--help"]:
        private_home()
        subscription()
    if args[:2] == ["project", "add"] and args != ["project", "add", "--help"]:
        private_home()
    guard.main(args, milestone="M12D2", launcher=__file__)


if __name__ == "__main__":
    try:
        run(sys.argv[1:])
    except (OSError, sqlite3.Error, KeyError, ValueError, TypeError, RecursionError, subprocess.SubprocessError):
        sys.exit("M12D2 qualification unavailable. Inspect the original operation before continuing.")
