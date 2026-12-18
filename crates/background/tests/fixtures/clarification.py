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
if key in discovery:
    value = discovery[key]
    print(value if isinstance(value, str) else json.dumps(value))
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
    assert sys.stdin.read().startswith(title + "\n")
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
    print(json.dumps(report))
else:
    sys.exit(2)
