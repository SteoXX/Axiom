"""Check relative inline Markdown links in tracked documentation without network I/O."""

from pathlib import Path
import re
import subprocess
import sys
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]
LINK = re.compile(r"\]\((?:<([^>]+)>|([^\s)]+))(?:\s+\"[^\"]*\")?\)")


def main() -> int:
    tracked = subprocess.check_output(["git", "ls-files", "-z"], cwd=ROOT)
    files = {ROOT / name for name in tracked.decode("utf-8").split("\0") if name}
    folders = {p for f in files for p in f.parents if p.is_relative_to(ROOT)}
    problems = []
    count = 0
    for doc in sorted(files):
        if doc.suffix.lower() != ".md" or doc.is_symlink():
            continue
        fence = None
        for number, line in enumerate(doc.read_text(encoding="utf-8").splitlines(), 1):
            marker = line.lstrip()[:3]
            if marker in {"~~~", "```"}:
                if fence is None:
                    fence = marker
                elif fence == marker:
                    fence = None
                continue
            if fence:
                continue
            for match in LINK.finditer(line):
                link = urlsplit(match[1] or match[2])
                if link.scheme or link.netloc or not link.path:
                    continue
                count += 1
                path = unquote(link.path)
                target = (doc.parent / path).resolve()
                if target not in files and target not in folders:
                    problems.append(f"{doc.relative_to(ROOT)}:{number} missing {path}")
    if problems:
        print("\n".join(problems), file=sys.stderr)
        return 1
    print(f"Checked {count} local Markdown links.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
