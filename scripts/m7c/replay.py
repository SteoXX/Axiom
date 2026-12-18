"""Rebuild both pairs from frozen diffs and verify them offline."""
from pathlib import Path
import json
import subprocess
import sys
import tempfile

here = Path(__file__).resolve().parent
results = here.parents[1] / 'docs/benchmarks/m7c'


def replay(case, record):
    with tempfile.TemporaryDirectory() as scratch:
        subprocess.run([sys.executable, '-B', here / 'seed.py', scratch],
                       check=True, stdout=subprocess.DEVNULL)
        root = Path(scratch) / record['arm'] / record['project']

        def git(*args):
            return subprocess.check_output(['git', *args], cwd=root, text=True).strip()

        if git('rev-parse', 'HEAD') != record['base']:
            raise ValueError(f'{case} base mismatch')
        git('apply', '--unidiff-zero', '--index', results / 'patches' / f'{case}.patch')
        if git('write-tree') != record['tree']:
            raise ValueError(f'{case} tree mismatch')
        print(case, record['tree'], flush=True)
        if record['project'] == 'expenses':
            subprocess.run([sys.executable, '-B', here / 'verify.py', 'expenses'], cwd=root, check=True)
            return
        for mode in ('backend', 'frontend', 'joined'):
            subprocess.run([sys.executable, '-B', here / 'verify.py', mode], cwd=root, check=True)
        result = subprocess.run([sys.executable, '-B', here / 'regression.py'], cwd=root,
                                capture_output=True, text=True)
        if case == 'inventory-first':
            if result.returncode != 1 or 'AssertionError: <p>Invalid filters</p>' not in result.stderr:
                raise ValueError('Expected the original rejected zero-padded filter')
            print('Reproduced original review finding')
        else:
            result.check_returncode()
            print(result.stdout.strip())


if __name__ == '__main__':
    for name, candidate in json.loads((results / 'candidates.json').read_text()).items():
        replay(name, candidate)
