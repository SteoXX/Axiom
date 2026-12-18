#!/usr/bin/env python3
"""Archived M7C counter. No live launches."""
import fcntl
import hashlib
import os
from pathlib import Path
import re
import stat
import sys
import time

# Retained solely for offline validation of the historical reservation format.
ROLES = {"plan": "high", "feature": "medium", "review": "medium",
         "inventory": "medium", "expenses": "medium", "baseline-review": "medium"}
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


if __name__ == '__main__':
    sys.exit('M7C is closed. Use the current qualification procedure in docs/TESTING.md.')
