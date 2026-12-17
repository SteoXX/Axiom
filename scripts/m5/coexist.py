#!/usr/bin/env python3
"""Run the two registered read-only M5 checks with a fresh shared rendezvous."""

import argparse
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import tempfile
import time

from fixture import (
    OTHER_STOCK, STOCK, backend_service, build, check_backend, check_client, check_contract,
    check_source, clean_revision, require, sibling_failure,
)
from verify import select_client, validate_root


def observe(event, **details):
    print(json.dumps({"utc": datetime.now(timezone.utc).isoformat(timespec="milliseconds"),
                      "event": event, **details}), flush=True)


def await_marker(marker):
    deadline = time.monotonic() + 35
    while not marker.is_dir():
        require(time.monotonic() < deadline, "Missing companion check")
        time.sleep(0.2)


def exercise(role, shared, output):
    sibling = role == "sibling"
    repo = validate_root(Path.cwd())
    head = clean_revision(repo)
    digest = check_contract(repo, 1 if sibling else 2)
    if not sibling:
        client = select_client(repo, os.environ)
        client_head = clean_revision(client)
        source = check_source(client, repo, head)
        require(digest == check_contract(client, 2), "Different contract digests")
    (shared / (role + "-started")).mkdir()
    with backend_service(repo, output / "api", OTHER_STOCK if sibling else STOCK) as url:
        observe("serving", project=role, head=head, port=int(url.rsplit(":", 1)[1]))
        (shared / (role + "-ready")).mkdir()
        if sibling:
            await_marker(shared / "catalog-ready")
            reason = sibling_failure(url, digest)
        else:
            await_marker(shared / "sibling-failed")
            check_backend(url, digest, 2)
            check_client(build(client, "Client", output / "cli"), url, 2)
            require(clean_revision(client) == client_head, "The client changed")
            observe("journey-passed", source=source, client=client_head, contract_sha256=digest)
    require(clean_revision(repo) == head, "The API changed")
    if sibling:
        observe("expected-failure", reason=reason)
        (shared / "sibling-failed").mkdir()
        return 1
    return 0


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("role", choices=("catalog", "sibling"))
    parser.add_argument("shared", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="m5-project-") as directory:
        raise SystemExit(exercise(args.role, args.shared.resolve(strict=True), Path(directory)))
