"""Create one independent synthetic Git checkout without a remote."""
from pathlib import Path
import os
import shutil
import subprocess
import sys


def seed(target):
    source = Path(__file__).resolve().with_name("expenses")
    shutil.copytree(source, target, ignore=shutil.ignore_patterns("bin", "obj", "__pycache__", "*.db*"))
    env = dict(os.environ, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1",
               GIT_AUTHOR_DATE="2026-12-19T00:00:00Z", GIT_COMMITTER_DATE="2026-12-19T00:00:00Z")
    for kind in ("AUTHOR", "COMMITTER"):
        env["GIT_" + kind + "_NAME"] = "Fixture"
        env["GIT_" + kind + "_EMAIL"] = "test@example.invalid"
    for args in (["init", "-q", "-b", "main"], ["add", "."], ["commit", "-qm", "Field notes baseline"],
                 ["rev-parse", "HEAD"]):
        subprocess.run(["git", *args], cwd=target, env=env, check=True)


if __name__ == "__main__":
    seed(Path(sys.argv[1]).resolve())
