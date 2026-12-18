"""Seed both arms from the same deterministic local Git trees."""
import os
from pathlib import Path
import shutil
import subprocess
import sys

here = Path(__file__).resolve().parent
root = Path(sys.argv[1]).resolve()
os.environ.update(GIT_AUTHOR_DATE='2026-12-18T00:00:00Z', GIT_COMMITTER_DATE='2026-12-18T00:00:00Z')
for name in ('inventory', 'expenses'):
    for arm in ('direct', 'axiom'):
        target = root / arm / name
        shutil.copytree(here / name, target, ignore=shutil.ignore_patterns('__pycache__'))
        for command in (['init', '-q', '-b', 'main'], ['add', '.'], ['commit', '-qm', name]):
            subprocess.run(['git', '-c', 'user.name=Fixture', '-c', 'user.email=test@example.invalid',
                            '-c', 'commit.gpgsign=false', *command], cwd=target, check=True)
        print(arm, name, subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=target, text=True).strip())
