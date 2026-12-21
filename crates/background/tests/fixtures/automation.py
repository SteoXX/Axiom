#!/usr/bin/env python3
"""A local CLI transcript for one feature, correction and re-review."""
import json
import sys
import uuid
from pathlib import Path

root = Path(__file__).parent
args = sys.argv[1:]
key = " ".join(args)
discovery = json.loads((root / "t3-0.1.16.json").read_text())
check = "git grep -F hello -- greeting.txt"


def plan(prompt):
    data = json.loads(prompt.split("\nInput:\n")[-1])
    repo = data["repositories"][0]["id"]
    task = dict(id="greet", title="Greeting", objective="Update greeting",
                outputs=["Greeting"], dependencies=[], project=data["project"],
                target="Local", role="Developer", capabilities=["Read", "Write", "Check"],
                scopes=[dict(repository=repo, read=["greeting.txt"], write=["greeting.txt"])],
                checks=[dict(criterion=1, repository=repo, command=check)])
    return dict(Assessed=dict(impacts=[], rationale="One file", tasks=[task]))


def review(prompt):
    data = json.loads(prompt.split("\nPacket:\n")[-1])
    vector = data["candidate"]["vector"]
    findings, resolutions = [], []
    if (root / "grouped").exists():
        criteria = [dict(criterion=i, met=True, evidence="python3 -B checks.py " + label.split(" · ")[0].split(".")[1])
                    for i, label in enumerate(data["candidate"]["criteria"], 1)]
        assert len(criteria) == 3
        return dict(vector=vector, criteria=criteria, findings=[], resolutions=[],
                    coverage=dict(files=[f["id"] for f in data["files"]],
                                  integration="Greeting includes all three words"))
    if not data["prior"]:
        findings.append(dict(severity="High", kind="Behavior", description="Missing name",
                             impact="Readers see no recipient", evidence="+hello",
                             repository=next(iter(vector)), path="greeting.txt",
                             criterion=1, disputed=False))
    else:
        resolutions.append(dict(key=data["prior"][0]["key"], evidence="+hello world"))
    return dict(vector=vector, criteria=[dict(criterion=1, met=True, evidence=check)],
                coverage=dict(files=[f["id"] for f in data["files"]],
                              integration="Greeting consumed by the reader"),
                findings=findings, resolutions=resolutions)


if key in discovery:
    value = discovery[key]
    if key == "thread show --help":
        value += "\n  --messages"
    if key == "thread start --help":
        value += "\n  --provider\n  --model\n  --option\n  --title"
    print(value if isinstance(value, str) else json.dumps(value))
elif key == "project add --help":
    print("USAGE\n  t3 project add [flags]\nFLAGS\n  --title")
elif key == "policy show":
    print((root / "axiom-worker-policy").read_text().splitlines()[-1])
elif args[:2] == ["project", "add"]:
    project = str(uuid.uuid4())
    (root / project).write_text(args[2])
    print(f"Added project {project} ({args[-1]}) at {args[2]}.")
elif args[:3] == ["thread", "list", "--project"]:
    if args[3].startswith("./"):
        sys.exit(f"No T3 Code project matches '{args[3]}'. Pass a project id or a path inside a project.")
    threads = [json.loads(p.read_text())["thread"] for p in root.glob("turn-*")]
    print(json.dumps([t for t in threads if t["projectId"] == args[3]]))
elif args[:2] == ["thread", "start"]:
    prompt = sys.stdin.read()
    title = args[args.index("--title") + 1]
    thread_id = str(uuid.uuid4())
    tid = str(uuid.uuid4())
    thread = dict(threadId=thread_id, latestRunId=tid, projectId=args[2], title=title,
                  model=args[args.index("--model") + 1], providerInstanceId="codex",
                  status="completed", activeRunId=None, pendingRequestCount=0, archived=False, runCount=1)
    correction = False
    if title.startswith("Axiom plan "):
        answer = plan(prompt)
    elif title.startswith("Axiom review "):
        answer = review(prompt)
    else:
        assert title.startswith("Axiom feature ")
        checkout = Path((root / args[2]).read_text())
        assert checkout.is_relative_to(root / "worktrees")
        target = checkout / "greeting.txt"
        correction = target.exists()
        if (root / "grouped").exists():
            acceptance = prompt.split("\nAcceptance criteria\n")[-1]
            for word in ("one", "two", "three"):
                assert "greeting." + word in acceptance
                assert "Expected: \"Contains " + word in acceptance
                assert "Missing " + word in acceptance
                assert "checks.py " + word in acceptance
                assert "Missing token " + word in prompt
            before = target.read_text().strip() if correction else ""
            if correction:
                assert "Preserve pass" in prompt
            target.write_text({"": "one three", "one three": "one two", "one two": "one two three"}[before] + "\n")
        else:
            target.write_text("hello world\n" if correction else "hello\n")
        thread.update(branch="axiom/" + checkout.name, worktreePath=None)
        answer = "done"
    messages = [dict(role="user", runId=tid, text=prompt),
                dict(role="assistant", runId=tid, text=json.dumps(answer))]
    (root / ("turn-" + thread_id)).write_text(json.dumps(dict(thread=thread, messages=messages)))
    with (root / "starts").open("a") as out:
        print(title.split()[1], file=out)
    if correction and (root / "lose-fix").exists():
        # The fixture applied the correction. Lose only its acknowledgement.
        (root / "fix-receipt").write_text(json.dumps([thread_id, tid]))
        sys.exit(1)
    if title.startswith("Axiom review ") and (root / "lose-review").exists():
        sys.exit(1)
    print(json.dumps(dict(projectId=args[2], threadId=thread_id, runId=tid)))
elif args[:2] == ["thread", "show"]:
    report = json.loads((root / ("turn-" + args[2])).read_text())
    if (root / "stale-model").exists():
        report["thread"]["model"] = "stale-fixture-model"
        (root / "refused-observation").write_text(args[2])
    print(json.dumps(report))
elif args[:2] == ["thread", "configure"]:
    thread = json.loads((root / ("turn-" + args[2])).read_text())["thread"]
    print(json.dumps(dict(instanceId="codex", model=thread["model"],
                          options=[dict(id="reasoningEffort", value="medium")])))
else:
    sys.exit(2)
