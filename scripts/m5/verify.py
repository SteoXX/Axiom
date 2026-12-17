#!/usr/bin/env python3
"""Check an M5 candidate from the root of its verification checkout."""

import argparse
import json
import os
from pathlib import Path
import re
import sys

from fixture import TEMPLATE, check_contract, check_sibling, checked, clean_revision, contract, git, require


REPO_BINDING = re.compile(
    r"AXIOM_REPO_[0-9a-f]{8}_[0-9a-f]{4}_[0-9a-f]{4}_[0-9a-f]{4}_[0-9a-f]{12}",
    re.IGNORECASE | re.ASCII,
)


def validate_root(path):
    resolved = path.resolve(strict=True)
    require(resolved.is_dir(), "A verification checkout must be a directory")
    result = git(resolved, "rev-parse", "--show-toplevel", check=False)
    require(result.returncode == 0 and Path(os.fsdecode(result.stdout.rstrip(b"\n"))) == resolved,
            "A verification checkout must be a Git root")
    return resolved


def select_client(backend, environment):
    clients = []
    for key, value in environment.items():
        if not key.startswith("AXIOM_REPO_"):
            continue
        require(REPO_BINDING.fullmatch(key), "An invalid verification repository binding was supplied")
        path = Path(value)
        require(path.is_absolute(), "A verification repository binding must be absolute")
        repo = validate_root(path)
        tracked = git(repo, "cat-file", "-t", "HEAD:Client.csproj", check=False)
        if tracked.returncode == 0 and tracked.stdout == b"blob\n":
            require(repo != backend, "The client must be in a separate verification checkout")
            clients.append(repo)
    require(len(clients) == 1, "Integrated verification requires exactly one registered client checkout")
    return clients[0]


def check_contract_candidate(repo):
    head = clean_revision(repo)
    digest = check_contract(repo, 2)
    require(git(repo, "show", f"HEAD:{TEMPLATE}").stdout == contract(2),
            "The committed v2 template has changed")
    require(clean_revision(repo) == head, "The contract candidate changed while checking")
    return {"check": "contract", "candidate": {"backend": head},
            "contract_sha256": {"backend": digest}, "result": "pass"}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("check", choices=("contract", "backend", "client", "integrated", "sibling"))
    kind = parser.parse_args().check
    try:
        repo = validate_root(Path.cwd())
        if kind == "contract":
            receipt = check_contract_candidate(repo)
        elif kind == "sibling":
            receipt = check_sibling(repo)
        elif kind == "client":
            receipt = checked(kind, {"client": repo})
        elif kind == "integrated":
            receipt = checked(kind, {"backend": repo, "client": select_client(repo, os.environ)})
        else:
            receipt = checked(kind, {"backend": repo})
    except (OSError, RuntimeError) as error:
        print(str(error), file=sys.stderr)
        return 2
    print(json.dumps(receipt, indent=2))
    return 1 if kind == "sibling" else 0


if __name__ == "__main__":
    sys.exit(main())
