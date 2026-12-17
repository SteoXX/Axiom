#!/usr/bin/env python3
"""Exercise the M5 scenario with local Git and synthetic process orchestration."""

from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from itertools import combinations
import json
import os
from pathlib import Path
import sys
import tempfile
import threading
import time

sys.dont_write_bytecode = True

from fixture import (  # noqa: E402
    CATALOG, OTHER_STOCK, SOURCE, STOCK, TEMPLATE, backend_service, build, check_backend,
    check_client, check_contract, checked, clean_revision, command, commit, git,
    init, require, revision, sibling_failure,
)


def worktree(repo, path, branch, starting_point):
    git(repo, "worktree", "add", "-b", branch, path, starting_point)
    return path


def replace(path, before, after):
    source = path.read_text(encoding="utf-8")
    require(source.count(before) == 1, f"Unexpected v1 source in {path.name}")
    path.write_text(source.replace(before, after), encoding="utf-8")


def implement(root, bases):
    backend = root / "backend"
    client = root / "client"
    author = worktree(backend, root / "contract-writer", "contract-v2", bases["backend"])
    (author / CATALOG).write_bytes((author / TEMPLATE).read_bytes())
    source = commit(author, "A: freeze catalog v2")
    worker = worktree(backend, root / "backend-writer", "stock-api", source)
    consumer = worktree(client, root / "client-writer", "stock-client", bases["client"])
    (consumer / CATALOG).write_bytes(git(backend, "show", f"{source}:{CATALOG}").stdout)
    (consumer / SOURCE).write_text(source + "\n", encoding="utf-8")
    replace(worker / "Program.cs", "    var items = Catalog.Read(database);", """    var onlyInStock = false;
    if (contract.StockParameter is { } parameter
        && context.Request.Query.TryGetValue(parameter, out var value)
        && !bool.TryParse(value, out onlyInStock))
        return Results.BadRequest();

    var items = Catalog.Read(database);
    if (onlyInStock)
        items = items.Where(item => item.InStock).ToList();""")
    commit(worker, "B: filter the backend catalog")
    replace(consumer / "Program.cs", """if (args.Length != 1)
    throw new ArgumentException("Usage: Client <base-url>");""", """if (args.Length is < 1 or > 2 || (args.Length == 2 && args[1] != "--only-in-stock"))
    throw new ArgumentException("Usage: Client <base-url> [--only-in-stock]");

var route = contract.Route;
if (args.Length == 2)
    route += "?" + contract.StockParameter + "=true";""")
    replace(consumer / "Program.cs", "new Uri(args[0]), contract.Route", "new Uri(args[0]), route")
    commit(consumer, "C: request the optional stock filter")
    return source, worker, consumer


def parallel(*workers):
    ready = threading.Barrier(len(workers), timeout=120)

    def measured(project, task, action):
        ready.wait()
        started = time.monotonic_ns()
        result = action()
        return result, dict(project=project, task=task, problem=task, start_ns=started,
                            end_ns=time.monotonic_ns())

    with ThreadPoolExecutor(max_workers=len(workers)) as executor:
        futures = [executor.submit(measured, *worker) for worker in workers]
        results, intervals = zip(*(future.result() for future in futures))
    origin = min(interval["start_ns"] for interval in intervals)
    for interval in intervals:
        interval["start_ns"] -= origin
        interval["end_ns"] -= origin
    return results, intervals


def concurrent_failure(root, backend, client, sibling):
    started = threading.Barrier(2, timeout=120)
    failure_seen = threading.Event()
    addresses = {}
    services = {}
    sibling_sha = clean_revision(sibling)
    backend_sha = clean_revision(backend)
    client_sha = clean_revision(client)

    def fail_sibling():
        with backend_service(sibling, root / "sibling-output", OTHER_STOCK) as url:
            ready_ns = time.monotonic_ns()
            addresses["sibling"] = url
            started.wait()
            reason = sibling_failure(url, check_contract(sibling, 1))
            services["sibling"] = {"start_ns": ready_ns, "end_ns": time.monotonic_ns()}
        failure_seen.set()
        return {"result": "expected failure", "candidate": sibling_sha, "reason": reason}

    def continue_primary():
        with backend_service(backend, root / "primary-output", STOCK) as url:
            ready_ns = time.monotonic_ns()
            addresses["primary"] = url
            started.wait()
            require(addresses["sibling"] != url, "The projects share a port")
            require(failure_seen.wait(timeout=30), "Unrelated failure was not observed")
            check_backend(url, check_contract(backend, 2), 2)
            app = build(client, "Client", root / "journey-output")
            check_client(app, url, 2)
            services["primary"] = {"start_ns": ready_ns, "end_ns": time.monotonic_ns()}
        return {"result": "pass after unrelated failure",
                "candidate": {"backend": backend_sha, "client": client_sha}}

    results, intervals = parallel(("catalog", "journey", continue_primary),
                                  ("unrelated", "deliberate-failure", fail_sibling))
    require((backend_sha, client_sha, sibling_sha) ==
            (clean_revision(backend), clean_revision(client), clean_revision(sibling)),
            "A candidate changed during overlapping checks")
    service_origin = min(interval["start_ns"] for interval in services.values())
    for interval in services.values():
        interval["start_ns"] -= service_origin
        interval["end_ns"] -= service_origin
    return {"results": results, "intervals": intervals,
            "service_intervals": services, "service_overlap_ns": positive_overlap(services.values()),
            "distinct_loopback_ports": True}


def positive_overlap(intervals):
    overlap = max(
        (min(a["end_ns"], b["end_ns"]) - max(a["start_ns"], b["start_ns"])
         for a, b in combinations(intervals, 2)),
        default=0,
    )
    require(overlap > 0, "No actual overlap was measured")
    return overlap


def reject_stale_pin(root, backend, client, base):
    wrong = worktree(client, root / "stale-client", "stale-contract-pin", revision(client))
    (wrong / SOURCE).write_text(base + "\n", encoding="utf-8")
    head = commit(wrong, "Point the client at a v1 contract commit")
    try:
        checked("integrated", {"backend": backend, "client": wrong})
    except RuntimeError as error:
        require(str(error) == "The pinned commit does not contain the v2 contract",
                "Unexpected rejection of the stale contract pin")
        return {"candidate": head, "rejected_source": base}
    raise RuntimeError("The integrated check accepted a stale contract pin")


def integrate_conflict(root, backend, client, source, previous):
    author = worktree(backend, root / "note-writer", "compatibility-note", source)
    (author / "release-note.txt").write_text("Legacy requests remain valid\n", encoding="utf-8")
    note_head = commit(author, "Record legacy request compatibility")
    # Inject this conflict only after the scoped feature has passed.
    api = worktree(backend, root / "api-note", "api-note", previous["candidate"]["backend"])
    (api / "release-note.txt").write_text("Stock filtering\n", encoding="utf-8")
    api_head = commit(api, "Record the stock filtering change")
    integration = worktree(backend, root / "backend-integrated", "catalog-integrated", api_head)

    result = git(integration, "merge", "--no-edit", note_head, check=False)
    require(result.returncode == 1 and revision(integration, "MERGE_HEAD") == note_head,
            "The intended text conflict did not occur")
    require(git(integration, "diff", "--name-only", "--diff-filter=U").stdout == b"release-note.txt\n",
            "The conflict affected unexpected paths")
    unaffected = checked("client", {"client": client})
    require(unaffected["candidate"]["client"] == previous["candidate"]["client"],
            "The unaffected client candidate changed on backend conflict")

    (integration / "release-note.txt").write_text(
        "Stock filtering\nLegacy requests remain valid\n", encoding="utf-8"
    )
    resolved = commit(integration, "Retain both release notes")
    require(git(integration, "show", "-s", "--format=%P", resolved).stdout.decode().split()
            == [api_head, note_head], "The resolution did not retain both contributors")
    current = checked("integrated", {"backend": integration, "client": client})
    require(current["candidate"] != previous["candidate"], "Integrated checks reused the old vector")
    return integration, {"parents": [api_head, note_head], "unaffected": unaffected,
                         "stale_evidence": previous, "reverified": current}


def local_delivery(repo, directory, candidate, *, interrupt):
    intent_path = directory / "intent.json"
    receipt_path = directory / "receipt.json"
    ref = "refs/heads/simulated-delivery"
    intent = {"operation": "backend-delivery-1", "head": candidate, "ref": ref}
    if interrupt:
        with intent_path.open("x", encoding="utf-8") as file:
            json.dump(intent, file)
        git(repo, "update-ref", "--create-reflog", ref, candidate, "0" * len(candidate))
        os._exit(73)

    require(json.loads(intent_path.read_bytes()) == intent, "Original delivery intent changed")
    require(revision(repo, ref) == candidate, "The original ref did not resolve to the recorded head")
    if not receipt_path.exists():
        receipt_path.write_text(json.dumps(intent), encoding="utf-8")
    require(json.loads(receipt_path.read_bytes()) == intent, "Recovery received an unexpected receipt")
    return len(git(repo, "reflog", "show", "--format=%H", ref).stdout.splitlines())


def recover(root, backend, candidate):
    directory = root / "delivery"
    directory.mkdir()
    args = ["--effect", str(backend), str(directory), candidate]
    first = command([sys.executable, __file__, *args, "interrupt"], check=False)
    require(first.returncode == 73 and not (directory / "receipt.json").exists(),
            "Delivery did not stop after the external write and before acknowledgement")
    observed = len(git(backend, "reflog", "show", "--format=%H",
                       "refs/heads/simulated-delivery").stdout.splitlines())
    after = [int(command([sys.executable, __file__, *args, "reconcile"]).stdout) for _ in range(2)]
    require(observed == 1 and after == [1, 1], "Recovery repeated the external effect")
    return {
        "backend": {"head": candidate, "pr": None, "status": "local effect observed"},
        "client": {"pr": None, "status": "delivery withheld"},
        "effects_before_recovery": observed,
        "effects_after_two_reconciliations": after[-1],
    }


def enforce_limits(intervals, *, global_limit, project_limit, attempt_limit):
    active = Counter()
    attempts = Counter()
    events = []
    for item in intervals:
        project, problem = item["project"], item["problem"]
        require(item["start_ns"] < item["end_ns"], "Expected a positive active interval")
        attempts[project, problem] += 1
        require(attempts[project, problem] <= attempt_limit, "attempt limit exceeded")
        events.extend([(item["start_ns"], 1, project), (item["end_ns"], -1, project)])
    peak = 0
    for _, change, project in sorted(events):
        active[project] += change
        current = active.total()
        require(current <= global_limit, "global limit exceeded")
        require(active[project] <= project_limit, "project limit exceeded")
        peak = max(peak, current)
    return peak


def check_limits(workers, projects):
    limits = dict(global_limit=2, project_limit=2, attempt_limit=2)
    peak = enforce_limits(workers, **limits)
    require(peak == 2 and enforce_limits(projects, **limits) == 2, "Expected two active checks")

    def expect_denial(intervals, key, expected, limit):
        try:
            enforce_limits(intervals, **(limits | {key: limit}))
        except RuntimeError as error:
            require(str(error) == expected, "Unexpected limit failure")
        else:
            raise RuntimeError(f"Trace failed to detect a breach of {key}")

    retries = [dict(project="catalog", task=f"task-{attempt}", problem="original-problem",
                    start_ns=attempt * 10, end_ns=attempt * 10 + 5)
               for attempt in range(3)]
    enforce_limits(retries[:2], **limits)
    expect_denial(workers, "project_limit", "project limit exceeded", 1)
    expect_denial(projects, "global_limit", "global limit exceeded", 1)
    expect_denial(retries, "attempt_limit", "attempt limit exceeded", 2)
    return {"limits": limits, "observed_peak_active": peak,
            "rejected_mutations": ["project concurrency", "global concurrency", "third attempt"]}


def scenario(root):
    bases = init(root / "repos")
    repositories = root / "repos"
    v1 = checked("integrated", {name: repositories / name for name in ("backend", "client")}, 1)
    source, backend, client = implement(repositories, bases)
    repos = {"backend": backend, "client": client}
    results, intervals = parallel(
        ("catalog", "backend", lambda: checked("backend", {"backend": backend})),
        ("catalog", "client", lambda: checked("client", {"client": client})),
    )
    integrated = checked("integrated", repos)
    require(integrated["contract_source"] == source, "The integrated client pinned an unexpected revision")
    stale = reject_stale_pin(repositories, backend, client, bases["backend"])
    failing_sibling = concurrent_failure(root, backend, client, repositories / "sibling")
    resolved, conflict = integrate_conflict(repositories, backend, client, source, integrated)
    recovery = recover(root, resolved, conflict["reverified"]["candidate"]["backend"])
    recovery["client"]["head"] = conflict["reverified"]["candidate"]["client"]
    return {
        "evidence_class": "synthetic fixture only",
        "base": bases,
        "baseline": v1,
        "A": {"contract_commit": source, "worker_checks": results, "intervals": intervals,
              "overlap_ns": positive_overlap(intervals), "integrated": integrated, "stale_pin": stale},
        "B": failing_sibling,
        "C": conflict,
        "D": recovery,
        "E": check_limits(intervals, failing_sibling["intervals"]),
        "provider_usage": "unknown",
        "provider_cost": "unknown",
    }


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "--effect":
        _, _, repo, directory, candidate, phase = sys.argv
        print(local_delivery(Path(repo), Path(directory), candidate, interrupt=phase == "interrupt"))
    else:
        with tempfile.TemporaryDirectory(prefix="axiom-m5-scenarios-") as directory:
            print(json.dumps(scenario(Path(directory)), indent=2))
