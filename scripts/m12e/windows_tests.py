"""Partition the locked infrastructure suite using complementary libtest filters."""

import argparse
from collections import Counter
import os
from pathlib import Path
import subprocess

CARGO = ["cargo", "test", "--locked", "-p", "axiom-infrastructure"]
# Pair two very long repair histories with shorter recovery and publication cases.
GROUPS = [
    f"review_tests::graph::inspection::{module}::"
    for module in ("failure", "reported", "publication")
]
SHARDS = {
    "recovery": GROUPS,
    "remaining": [arg for group in GROUPS for arg in ("--skip", group)],
}


def inventory(filters):
    output = subprocess.check_output([*CARGO, "--", "--list", *filters], encoding="utf-8")
    return Counter(line for line in output.splitlines() if line.endswith(": test"))


def verify():
    # Compare multisets because different Cargo targets can reuse a test name.
    full = inventory([])
    recovery = inventory(SHARDS["recovery"])
    remaining = inventory(SHARDS["remaining"])
    if not recovery or not remaining or recovery & remaining or recovery + remaining != full:
        raise SystemExit("Empty, overlapping or incomplete infrastructure test partition")
    print(f"Disjoint inventory: {recovery.total()} + {remaining.total()} = {full.total()}")


def prefer_native_git():
    # Avoid the Git for Windows cmd launcher for each fixture subprocess.
    # Limit the PATH change to this test process and its children.
    libexec = Path(subprocess.check_output(["git", "--exec-path"], text=True).strip())
    native = libexec.parent.parent / "bin" / "git.exe"
    if native.is_absolute() and native.is_file():
        version = subprocess.check_output(["git", "--version"])
        try:
            candidate = subprocess.check_output([native, "--version"])
        except (OSError, subprocess.CalledProcessError):
            print("Native Git probe failed, keeping the default Git launcher", flush=True)
            return
        if candidate == version:
            os.environ["PATH"] = str(native.parent) + os.pathsep + os.environ["PATH"]
            print("Using the matching native Git for Windows binary", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("shard", choices=["verify", *SHARDS])
    args = parser.parse_args()
    if args.shard == "verify":
        verify()
    else:
        if os.name == "nt":
            prefer_native_git()
        subprocess.run([*CARGO, "--", *SHARDS[args.shard]], check=True)
