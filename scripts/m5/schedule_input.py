#!/usr/bin/env python3
"""Write a private M4 planning input for the M5 schedule example."""

import argparse
import json
from pathlib import Path
import shlex
import uuid

from fixture import CATALOG, SOURCE, TEMPLATE
from verify import validate_root


CRITERIA = [
    f"From Backend v1 main, commit only {CATALOG}, with bytes identical to the frozen v2 {TEMPLATE}.",
    "Starting from the Backend contract commit, change only Backend Program.cs. GET /catalog and "
    "onlyInStock=false return every item in ID order, onlyInStock=true keeps only in-stock items, "
    "and an invalid Boolean returns HTTP 400. Preserve id, inStock and X-Catalog-Contract (SHA-256).",
    f"Change only Client Program.cs, {CATALOG} and {SOURCE} from Client v1 main. Use exact Backend v2 "
    f"contract bytes and record A's full 40-character Backend commit ID in {SOURCE}. The CLI requests "
    "/catalog by default and /catalog?onlyInStock=true with --only-in-stock. A different server "
    "contract digest fails with a nonzero exit and reports a different catalog contract in either mode.",
    "The Backend history contains the pinned v1-to-v2 contract commit. The exact integrated Backend "
    "and Client revisions pass the default and filtered journey. Record both revisions and the "
    "contract source and digest.",
]

CONVENTIONS = f"""M4 plan structure for the two local .NET 11 repositories based on main.
Use exactly four tasks, with IDs A, B, C and D. A has no dependencies, B and C each depend only on A, and D depends only on B and C. Use role Developer and capabilities Read, Write, Check for A, B and C. Use role Verifier and capabilities Read, Check for D. List each capability once.
Use exactly one check per task, with the specified criterion number, repository and exact registered command. Backend owns contract, backend and integrated. Client owns client. Keep each task objective limited to its assigned work. Workers leave only scoped edits in their task checkout. Axiom commits the edits and runs the registered checks independently. Avoid assigning extra checks or asking workers to commit or run checks.
A (criterion 1, Backend contract). Backend read paths are {TEMPLATE}, {CATALOG}. Backend write path is {CATALOG}. Scope only Backend. Assign the contract check.
B (criterion 2, Backend API). Backend read paths are Program.cs, Catalog.cs, CatalogContract.cs, Backend.csproj, {CATALOG}. Backend write path is Program.cs. Read these files in the Backend task checkout supplied by Axiom at A's commit. Scope only Backend. Assign the backend check.
C (criterion 3, Client CLI). Backend read path is {CATALOG} and Backend write paths are empty. Read the file and obtain the full commit ID from the Backend prerequisite checkout specified by Axiom in the worker prompt. Client read paths are Program.cs, CatalogContract.cs, Client.csproj, {CATALOG}, {SOURCE}. Client write paths are Program.cs, {CATALOG}, {SOURCE}. Assign the client check in Client.
D (criterion 4, integrated verification). Scope both Backend and Client with read path . and empty write paths. Assign the integrated check in Backend. Record both candidates and the contract source and digest from the receipt.
Use the exact task paths above. Match each scope and check to its registered repository ID."""


def command(wrapper, role):
    command_text = shlex.join(["python3", "-B", str(wrapper), role])
    if len(command_text.encode("utf-8")) > 4096 or any(char in command_text for char in "\0\n\r"):
        raise ValueError("The wrapper path cannot be registered as a schedule check")
    return command_text


def sample(root, wrapper, t3):
    return {
        "name": "M5 Catalog",
        "t3": str(t3),
        "brief": Path(__file__).with_name("BRIEF.md").read_bytes().decode("utf-8"),
        "conventions": CONVENTIONS,
        "criteria": CRITERIA,
        "repositories": [
            {
                "path": str(validate_root(root / "backend")),
                "checks": [command(wrapper, role) for role in ("contract", "backend", "integrated")],
                "write": [CATALOG, "Program.cs"],
            },
            {
                "path": str(validate_root(root / "client")),
                "checks": [command(wrapper, "client")],
                "write": ["Program.cs", CATALOG, SOURCE],
            },
        ],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repos", type=Path, help="directory seeded by fixture.py init")
    parser.add_argument("t3_project", type=uuid.UUID)
    args = parser.parse_args()
    if args.t3_project.int == 0:
        parser.error("t3_project must be a non-nil UUID")
    wrapper = Path(__file__).with_name("verify.py").resolve(strict=True)
    try:
        print(json.dumps(sample(args.repos, wrapper, args.t3_project), indent=2))
    except (OSError, RuntimeError, ValueError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
