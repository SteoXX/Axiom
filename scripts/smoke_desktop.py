"""Launch the built desktop and require both a WebView layout result and a clean exit."""

import argparse
from contextlib import closing
import json
import os
import platform
import re
from pathlib import Path
import sqlite3
import subprocess
import tempfile


TIMEOUT_SECONDS = 30


def redact_paths(output, workdir):
    paths = (
        (Path(workdir), "<smoke-dir>"),
        (Path(__file__).absolute().parent.parent, "<checkout>"),
        (Path.home(), "<home>"),
    )
    flags = re.IGNORECASE if os.name == "nt" else 0
    for path, replacement in paths:
        for location in {path, path.resolve()}:
            native = str(location)
            spellings = {native, location.as_posix(), native.replace("\\", "\\\\")}
            pattern = "|".join(re.escape(spelling) for spelling in spellings)
            output = re.sub(pattern, replacement, output, flags=flags)
    return output


def seed_inbox(directory):
    """Two v5 planning questions. Neither record can launch a provider."""
    root = Path(__file__).resolve().parents[1] / "crates" / "infrastructure"
    with closing(sqlite3.connect(Path(directory) / "clarifications.sqlite3")) as db:
        for name in ["0001_clarifications", "0002_features", "0005_planning"]:
            db.executescript((root / "migrations" / f"{name}.sql").read_text(encoding="utf-8"))
        for index, name in enumerate(["simple", "complex"], 1):
            source = root / "examples" / "planning" / f"{name}.json"
            request = json.loads(source.read_text(encoding="utf-8"))
            plan = {
                "id": f"45000000-0000-4000-8000-{index:012d}",
                "input": request, "sequence": 1, "revision": 1,
                "t3_project": request["project"], "binding": None,
                "model": "local/t3@0.1.16/codex/gpt-6.2-sol/medium",
                "state": {"NeedsInput": {"question": f"Question {index}?", "reason": "Fixture"}},
            }
            db.execute(
                "INSERT INTO planning(project_id, run_id, sequence, plan_id, state) VALUES(?,?,1,?,?)",
                (request["project"], request["run"], plan["id"], json.dumps(plan)),
            )
        db.commit()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("platform", help="expected Rust OS/architecture, e.g. linux/x86_64")
    args = parser.parse_args()

    print(
        f"Desktop smoke on {platform.system()} {platform.release()} {platform.machine()}",
        flush=True,
    )
    with tempfile.TemporaryDirectory() as workdir, tempfile.TemporaryFile() as logs:
        seed_inbox(workdir)
        try:
            result = subprocess.run(
                [args.executable.resolve()],
                cwd=workdir,
                env={
                    **os.environ,
                    "AXIOM_DESKTOP_SMOKE": "1",
                    "AXIOM_DATA_DIR": str(Path(workdir).resolve()),
                    # Never probe a runner's installed CLI or real T3 profile.
                    "AXIOM_T3_PATH": str(Path(workdir).resolve() / "missing-t3"),
                },
                stdin=subprocess.DEVNULL,
                stdout=logs,
                stderr=subprocess.STDOUT,
                timeout=TIMEOUT_SECONDS,
            )
        except subprocess.TimeoutExpired:
            raise SystemExit(f"Desktop did not exit within {TIMEOUT_SECONDS} seconds") from None
        except OSError as error:
            raise SystemExit(f"Could not launch the desktop: {error.strerror}") from None
        finally:
            logs.seek(0)
            output = logs.read().decode("utf-8", errors="replace")
            print(redact_paths(output, workdir), end="", flush=True)
        if result.returncode != 0:
            raise SystemExit(f"Desktop exited with status {result.returncode}")
        marker = f"AXIOM_SMOKE_RENDERED {args.platform} "
        if not any(line.startswith(marker) for line in output.splitlines()):
            raise SystemExit(f"Desktop produced no WebView layout result for {args.platform}")

    print("Desktop rendered the workspace heading and exited with status 0")


if __name__ == "__main__":
    main()
