#!/usr/bin/env python3
"""Opt-in Linux M7C launcher. One shared private counter for both arms."""
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import time

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'm6'))
import qualify_t3 as controls

MODEL = controls.MODEL
ROLES = {**controls.EFFORT, 'inventory': 'medium', 'expenses': 'medium', 'baseline-review': 'medium'}
MAX_TURNS = 14
HEADER = 'AXIOM-M7C-v1\n'


def require(value):
    if not value:
        raise ValueError('M7C gate refused the operation')


def reserve(path, role=None, label=None):
    require(path.is_absolute() and path.parent.stat().st_uid == os.getuid()
            and not path.parent.stat().st_mode & 0o077)
    flags = os.O_APPEND | os.O_RDWR | os.O_NOFOLLOW
    if role is None:
        flags |= os.O_CREAT | os.O_EXCL
    with os.fdopen(os.open(path, flags, 0o600), 'r+', encoding='ascii') as file:
        fcntl.flock(file, fcntl.LOCK_EX)
        meta = os.fstat(file.fileno())
        require(stat.S_ISREG(meta.st_mode) and meta.st_uid == os.getuid()
                and not meta.st_mode & 0o077 and meta.st_size <= 4096)
        if role is None:
            file.write(HEADER)
        else:
            data = file.read()
            require(data.startswith(HEADER) and data.endswith('\n'))
            seen = set()
            for n, line in enumerate(data.splitlines()[1:], 1):
                index, kind, effort, key, stamp = line.split()
                require(int(index) == n and ROLES[kind] == effort and stamp.isdecimal()
                        and re.fullmatch('[a-f0-9]{64}', key) and key not in seen)
                seen.add(key)
            key = hashlib.sha256(label.encode()).hexdigest()
            require(key not in seen and len(seen) < MAX_TURNS)
            permit = path.with_suffix('.permit')
            allowed = permit.read_text().split()
            require(allowed and int(allowed[0]) == len(seen) + 1 and role in allowed[1:])
            allowed.remove(role)
            file.write(f'{len(seen)+1} {role} {ROLES[role]} {key} {time.time_ns()}\n')
            file.flush()
            os.fsync(file.fileno())
            permit.write_text(' '.join([str(len(seen)+2), *allowed[1:]]) + '\n')
        file.flush()
        os.fsync(file.fileno())
    if role is None:
        fd = os.open(path.parent, os.O_DIRECTORY)
        try:
            os.fsync(fd)
        finally:
            os.close(fd)


def main(args):
    path = Path(os.environ['AXIOM_M7_LEDGER'])
    t3 = Path(os.environ['AXIOM_M7_T3'])
    if args == ['init']:
        return reserve(path)
    if args[:1] == ['direct']:
        _, role = args
        require(role in ('inventory', 'expenses', 'baseline-review'))
        codex = os.environ['AXIOM_M7_CODEX']
        require(Path(codex).is_absolute())
        require(subprocess.check_output([codex, '--version']).strip() == b'codex-cli 0.178.0')
        require(subprocess.check_output([codex, 'login', 'status'], stderr=subprocess.STDOUT)
                .splitlines()[-1] == b'Logged in using ChatGPT')
        reserve(path, role, 'direct-' + role)
        os.execv(codex, [codex, 'exec', '--ephemeral', '--ignore-user-config', '--json',
                         '--model', MODEL, '-c', 'model_reasoning_effort="medium"',
                         '-c', 'agents.enabled=false', '-c', 'features.multi_agent=false',
                         '-c', 'features.multi_agent_v2=false', '--sandbox',
                         'read-only' if role == 'baseline-review' else 'workspace-write', '-'])
    if args == ['preflight']:
        return controls.worker(t3)
    # Reuse M6's exact allowlist, T3 receipt and read-only effort checks.
    # Route all charges into the M7C file. Never open the prior milestone's ledger.
    os.environ['AXIOM_M6_LEDGER'] = str(path)
    os.environ['AXIOM_M6_T3'] = str(t3)
    controls.ledger = lambda p, title: reserve(path, controls.route(title), title)
    controls.main(args)


if __name__ == '__main__':
    os.environ.pop('OPENAI_API_KEY', None)
    try:
        main(sys.argv[1:])
    except (OSError, KeyError, ValueError, TypeError, RecursionError):
        sys.exit('M7C refused. Reconcile any reserved start before proceeding.')
