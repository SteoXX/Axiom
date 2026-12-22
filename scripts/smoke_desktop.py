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
    """Seed v5 questions, running turns and proposals for offline navigation."""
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
        # Two recoverable projects with separate active turns and recorded
        # task lists. Reuse task IDs deliberately to catch unscoped selection.
        for index in (3, 4):
            project_id = f"41000000-0000-4000-8000-{index:012d}"
            for active in (False, True):
                number = 10 * index + int(active)
                source = root / "examples" / "planning" / "simple.json"
                request = json.loads(source.read_text(encoding="utf-8"))
                request.update({
                    "project": project_id,
                    "request": f"42000000-0000-4000-8000-{number:012d}",
                    "run": f"43000000-0000-4000-8000-{number:012d}",
                    "brief": f"Project {index} " + ("running" if active else "proposal"),
                })
                # Exercise a pre-v7 reuse of one public request UUID for
                # two distinct intents within the same project.
                if index == 3:
                    request["request"] = "42000000-0000-4000-8000-000000000030"
                repo = request["repositories"][0]
                repo["project"] = project_id
                repo["id"] = f"44000000-0000-4000-8000-{index:012d}"
                tasks = [
                    {
                        "id": f"step-{n}", "title": f"Project {index} task {n}",
                        "objective": f"Check component {n}",
                        "dependencies": [] if n == 1 else ["step-1"],
                        "project": project_id, "target": "Local", "role": "Developer",
                        "scopes": [{"repository": repo["id"], "read": ["names"], "write": ["names"]}],
                        "capabilities": ["Read", "Write", "Check"], "outputs": [f"component-{n}"],
                        "checks": [{"criterion": 1, "repository": repo["id"], "command": repo["commands"][0]}],
                    }
                    for n in (1, 2)
                ]
                plan = {
                    "id": f"45000000-0000-4000-8000-{number:012d}",
                    "input": request, "sequence": 1, "revision": 1,
                    "t3_project": project_id, "binding": None,
                    "model": "local/t3@0.1.16/codex/gpt-6.2-sol/medium",
                    "state": "Running" if active else {"NonExecutable": {"rationale": "Fixture", "tasks": tasks}},
                }
                observation = {"simulated": True, "echoed": True, "prompt_bytes": 860}
                if not active:
                    observation.update(input=2430, cached=1920, output=408, reasoning=75,
                                       response_bytes=1235, observed=plan["model"])
                binding = {"thread": f"46000000-0000-4000-8000-{number:012d}",
                           "turn": f"fixture-turn-{number}", "measurement": observation}
                for snapshot in (dict(plan, state="Launching"), dict(plan, sequence=2, binding=binding)):
                    db.execute(
                        "INSERT INTO planning(project_id, run_id, sequence, plan_id, state) VALUES(?,?,?,?,?)",
                        (project_id, request["run"], snapshot["sequence"], plan["id"], json.dumps(snapshot)),
                    )
        # Keep the v5 migration fixture intact. The first planning answer is
        # written after upgrade, when the run index and budget tables exist.
        # At that point inject a synthetic stop for the Project 4 proposal.
        db.executescript("""
            CREATE TRIGGER smoke_stop AFTER INSERT ON planning WHEN NEW.sequence=2
            BEGIN
                INSERT OR IGNORE INTO budget_decisions(id,run_id,command_id,after_event,state)
                VALUES ('46000000-0000-4000-8000-000000000001',
                        '43000000-0000-4000-8000-000000000040',
                        '47000000-0000-4000-8000-000000000001',0,
                        json_object('id','46000000-0000-4000-8000-000000000001',
                                    'run','43000000-0000-4000-8000-000000000040',
                                    'limit','Attempts','maximum',2,'used',2,
                                    'problems',json_array(),'task','step-2'));
                -- A historical local check with a lost receipt. The project
                -- now has only a linked registration and must stay read-only.
                INSERT OR IGNORE INTO functional_probes(operation,project_id,repository_id,base,probe)
                VALUES ('48000000-0000-4000-8000-000000000001',
                        '41000000-0000-4000-8000-000000000003',
                        '49000000-0000-4000-8000-000000000001',
                        '1234567890123456789012345678901234567890',
                        json_object('project','41000000-0000-4000-8000-000000000003',
                                    'repository',json_object('id','49000000-0000-4000-8000-000000000001',
                                        'registration',json_object('base','main','target',json_object('Local','/fixture'),
                                            'checks',json_array('cart-check'))),
                                    'source','Journey','command','cart-check'));
                INSERT OR IGNORE INTO functional_checks(operation,attempt)
                VALUES ('48000000-0000-4000-8000-000000000001',1);
            END;
        """)
        db.commit()


def seed_checkout(root):
    """Provide discoverable commands and a marker if a Cargo build runs."""
    root.mkdir()
    (root / "src").mkdir()
    (root / "src" / "lib.rs").write_text("pub fn ready() {}\n", encoding="utf-8")
    (root / "Cargo.toml").write_text(
        '[package]\nname = "desktop-fixture"\nversion = "0.1.0"\nedition = "2024"\n',
        encoding="utf-8",
    )
    (root / "Cargo.lock").write_text(
        'version = 4\n\n[[package]]\nname = "desktop-fixture"\nversion = "0.1.0"\n',
        encoding="utf-8",
    )
    (root / "build.rs").write_text(
        'fn main() { std::fs::write("unexpected-build", "executed").unwrap(); }\n',
        encoding="utf-8",
    )
    env = {key: value for key, value in os.environ.items() if not key.startswith("GIT_CONFIG")}
    env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull)
    for args in (
        ["init", "--template=", "-b", "main"],
        ["add", "."],
        ["-c", "user.name=Desktop fixture", "-c", "user.email=fixture@example.invalid",
         "commit", "-m", "Register fixture"],
    ):
        subprocess.run(["git", *args], cwd=root, env=env, check=True, capture_output=True, timeout=10)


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
        checkout = Path(workdir).resolve() / "verification-demo"
        seed_checkout(checkout)
        env = os.environ.copy()
        if os.name == "nt" and env.get("GITHUB_ACTIONS") == "true":
            # Use software rendering for the hosted Windows VM's WebView2 only.
            key = "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"
            env[key] = f"{env.get(key, '')} --disable-gpu".strip()
            print("Requesting WebView2 software rendering on Windows CI", flush=True)
        try:
            result = subprocess.run(
                [args.executable.resolve()],
                cwd=workdir,
                env={
                    **env,
                    "AXIOM_DESKTOP_SMOKE": "1",
                    "AXIOM_DATA_DIR": str(Path(workdir).resolve()),
                    "AXIOM_SMOKE_REPOSITORY": str(checkout),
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

        if (checkout / "unexpected-build").exists():
            raise SystemExit("Discovery or approval executed the repository build")

        exports = list(Path(workdir).glob("analytics-*.json"))
        if len(exports) != 1:
            raise SystemExit("Expected one local analytics export")
        data = exports[0].read_text(encoding="utf-8")
        report = json.loads(data)
        receipts = [row["observations"] for run in report["runs"] for row in run["ai_starts"]]
        if (any(row["provider"] != "Simulation" for run in report["runs"] for row in run["providers"])
                or len(receipts) != 2 or not all(row["simulated"] for row in receipts)
                or {row["uncached_input_tokens"] for row in receipts} != {None, 510}
                or "fixture-turn-" in data or "46000000-" in data):
            raise SystemExit("Synthetic receipts lost provenance, unknown counters or privacy")
        if (report.get("schema_version") != 3
                or any(row["inputs"] is not None for row in report["runs"])
                or report.get("units", {}).get("time") != "seconds"
                or report["units"].get("money") != "millionths of USD"
                or len(report.get("runs", [])) != 2
                or [r["active"] for r in report["runs"] if r.get("active") is not None]
                != [{"seconds": 42, "method": "Measured"}]
                or any(value in data for value in ("Project 3", "Project 4", "43000000-", "Check component", workdir))):
            raise SystemExit("Analytics export lost its units or included private data")

    print("Desktop rendered the workspace heading and exited with status 0")


if __name__ == "__main__":
    main()
