#!/usr/bin/env python3
"""Replay public T3 fixtures. Use a file barrier to drop the IPC client mid-start."""
import json
from pathlib import Path
import sys
import time

root = Path(__file__).parent
args = sys.argv[1:]
discovery = json.loads((root / "t3-0.1.16.json").read_text())
report = json.loads((root / "clarification-0.1.16.json").read_text())
thread = report["thread"]
key = " ".join(args)
if args[:1] == ["fixture-confidence"]:
    import sqlite3
    with sqlite3.connect(root / "clarifications.sqlite3") as db:
        row = db.execute(
            "SELECT confirmed FROM turn_observations WHERE run_id=? ORDER BY id DESC LIMIT 1",
            (args[1],),
        ).fetchone()
    print(row[0] if row is not None else "unknown")
    sys.exit(0)
if key == "--version" and (root / "deny-discovery").is_file():
    sys.exit("Permission denied")
if key == "--version" and (root / "timeout-discovery").is_file():
    time.sleep(120)
if key in discovery:
    value = discovery[key]
    if key == "thread show --help":
        value += "\n  --messages"
    if key == "thread start --help":
        value += "\n  --provider\n  --model\n  --title\n  --option"
    print(value if isinstance(value, str) else json.dumps(value))
elif key == "project add --help":
    print("USAGE\n  t3 project add [flags]\nFLAGS\n  --title")
elif key == "policy show":
    print("No managed policy on this machine. Every setting belongs to the user. "
          "The running server (pid 1, started now) runs without a policy, as installed.")
elif args[:2] == ["project", "add"]:
    (root / "checkout").write_text(args[2])
    print(f"Added project {thread['projectId']} ({args[args.index('--title') + 1]}) at {args[2]}.")
elif args[:3] == ["thread", "list", "--project"]:
    if args[3].startswith("./"):
        sys.exit(f"No T3 Code project matches '{args[3]}'. Pass a project id or a path inside a project.")
    assert args[3] == thread["projectId"]
    if (root / "starts").is_file():
        original = dict(thread, title=(root / "starts").read_text().strip())
        entries = [original]
        if (root / "ambiguous-list").is_file():
            entries.append(dict(original, threadId="d11ec2f3-987d-4ed8-b71a-ce6fa3f20cab"))
        print(json.dumps(entries))
    else:
        print("[]")
elif args[:2] == ["thread", "start"]:
    title = args[args.index("--title") + 1]
    prompt = sys.stdin.read()
    assert prompt.startswith(title + "\n")
    if (root / "checkout").exists():
        checkout = Path((root / "checkout").read_text())
        (checkout / "candidate.txt").write_text("ok")
    (root / "prompt").write_text(prompt)
    with (root / "starts").open("a") as out:
        print(title, file=out)
    if (root / "lose-start-receipt").is_file():
        sys.exit(1)
    for _ in range(500):
        if (root / "release").is_file():
            break
        time.sleep(0.02)
    else:
        sys.exit(1)
    print(json.dumps(dict(threadId=thread["threadId"], projectId=thread["projectId"],
                          runId=thread["latestRunId"])))
elif args[:2] == ["thread", "send"]:
    assert args[2] == thread["threadId"]
    answer = sys.stdin.read()
    assert answer.endswith("\nThursday")
    (root / "answer").write_text(answer)
    with (root / "sends").open("a") as out:
        print("sent", file=out)
    sys.exit(1)
elif args[:2] == ["thread", "show"]:
    assert args[2] == thread["threadId"]
    if (root / "hold-inspection").is_file():
        (root / "inspecting").touch()
        for _ in range(500):
            if not (root / "hold-inspection").is_file():
                break
            time.sleep(0.02)
        else:
            sys.exit(1)
    if (root / "fail-inspection").is_file():
        sys.exit(1)
    thread["title"] = (root / "starts").read_text().strip()
    report["messages"][0]["text"] = thread["title"] + "\nfixture"
    if (root / "running-inspection").is_file():
        thread.update(status="running", activeRunId=thread["latestRunId"])
    if (root / "answer").exists():
        (root / "answer-inspected").touch()
        turn = thread["latestRunId"].removesuffix("1") + "2"
        thread.update(runCount=2, latestRunId=turn)
        report["messages"].extend([
            dict(role="user", runId=turn, text=(root / "answer").read_text()),
            dict(role="assistant", runId=turn, text='{"result":"Thursday"}'),
        ])
    if (root / "checkout").exists():
        thread["branch"] = "axiom/" + Path((root / "checkout").read_text()).name
        thread["worktreePath"] = None
    if (root / "prompt").is_file():
        report["messages"][0]["text"] = (root / "prompt").read_text()
    print(json.dumps(report))
else:
    sys.exit(2)
