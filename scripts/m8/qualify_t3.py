#!/usr/bin/env python3
"""Shared Linux T3 qualification checks. M8 stays on its original ledger."""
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

PLANNING = ("gpt-6.2-sol", "medium")
WORK = ("gpt-6.1-terra", "high")
ROUTES = {"plan": PLANNING, "feature": WORK, "review": WORK, "fix": WORK}
LIMIT = 5

UUID = r"[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}"


def require(ok):
    if not ok:
        sys.exit("T3 qualification refused. Check route, worker profile and turn ledger.")


def route(title):
    match = re.fullmatch(rf"Axiom (plan|feature|review|fix) {UUID}( v[1-9][0-9]*)?", title)
    require(match and (not match[2] or match[1] == "plan"))
    return match[1]


def ledger(path, milestone, *, init=False, title=None):
    """Append and sync intent before exec. A lost receipt never refunds a turn."""
    header = f"axiom-{milestone.lower()}-v1\n"
    require(path.is_absolute() and not path.parent.stat().st_mode & 0o077
            and path.parent.stat().st_uid == os.getuid())
    flags = os.O_RDWR | os.O_APPEND | os.O_NOFOLLOW
    if init:
        flags |= os.O_CREAT | os.O_EXCL
    with os.fdopen(os.open(path, flags, 0o600), "r+", encoding="ascii") as file:
        meta = os.fstat(file.fileno())
        require(stat.S_ISREG(meta.st_mode) and meta.st_uid == os.getuid()
                and not meta.st_mode & 0o077 and meta.st_nlink == 1)
        fcntl.flock(file, fcntl.LOCK_EX)
        if init:
            file.write(header)
        else:
            require(title is not None)
            data = file.read(1025)
            require(len(data) <= 1024 and data.startswith(header) and data.endswith("\n"))
            seen = set()
            for index, row in enumerate(data.splitlines()[1:], 1):
                number, role, model, effort, key = row.split(" ")
                require(number == str(index) and ROUTES.get(role) == (model, effort)
                        and re.fullmatch("[0-9a-f]{64}", key) and key not in seen)
                seen.add(key)
            key = hashlib.sha256(title.encode()).hexdigest()
            require(len(seen) < (6 if milestone == "M12B" else LIMIT) and key not in seen)
            role = route(title)
            if milestone in ("M12D2", "M12D3"):
                # Preserve room for implementation after planning and review after any write.
                needed = {"plan": 3, "feature": 2, "fix": 2, "review": 1}
                require(len(seen) + needed[role] <= (4 if milestone == "M12D3" else LIMIT))
            model, effort = ROUTES[role]
            file.write(f"{len(seen) + 1} {role} {model} {effort} {key}\n")
        file.flush()
        os.fsync(file.fileno())
    if init:
        directory = os.open(path.parent, os.O_DIRECTORY)
        try:
            os.fsync(directory)
        finally:
            os.close(directory)


def read(t3, args, limit=65536):
    # Bound private output. The calling adapter owns the process group and timeout.
    with subprocess.Popen([t3, *args], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE) as child:
        output = child.stdout.read(limit + 1)
        if len(output) > limit:
            child.kill()
        require(len(output) <= limit and child.wait() == 0)
        return output


def controls(help_text, command):
    lines = help_text.splitlines()
    usage = f"t3 thread {command} [flags]".encode()
    require(any(line.strip() == usage or line.lstrip().startswith(usage + b" ") for line in lines))
    names = set()
    for line in lines[lines.index(b"FLAGS") + 1:]:
        if not line.startswith(b" "):
            break
        if line.startswith(b"  --"):
            names.add(line.split()[0])
    return names


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result)
        result[key] = value
    return result


def supported(model, effort, *, recent=False):
    # Read the active Codex catalogue. Never start a turn to probe support.
    home = Path(os.environ.get("CODEX_HOME", Path.home() / ".codex"))
    catalogue = home / "models_cache.json"
    require(home.is_absolute())
    flags = os.O_RDONLY | os.O_NONBLOCK | (os.O_NOFOLLOW if recent else 0)
    with os.fdopen(os.open(catalogue, flags), "rb") as file:
        meta = os.fstat(file.fileno())
        require(stat.S_ISREG(meta.st_mode) and meta.st_size <= 8_388_608)
        if recent:
            require(0 <= time.time_ns() - meta.st_mtime_ns <= 86_400_000_000_000)
        data = file.read(8_388_609)
        require(len(data) == meta.st_size)
    items = json.loads(data, object_pairs_hook=unique_object)["models"]
    matches = [item for item in items if item["slug"] == model]
    require(len(matches) == 1 and matches[0]["visibility"] == "list"
            and any(level["effort"] == effort for level in matches[0]["supported_reasoning_levels"]))


def selection(t3, thread):
    data = read(t3, ["thread", "configure", thread, "--json"])
    selected = json.loads(data, object_pairs_hook=unique_object)
    efforts = [o["value"] for o in selected["options"] if o["id"] == "reasoningEffort"]
    require(selected["instanceId"] == "codex" and len(efforts) == 1)
    pair = selected["model"], efforts[0]
    require(pair in ROUTES.values())
    return data, pair


def worker(t3):
    home = Path(os.environ["T3CODE_HOME"])
    require(home.is_absolute() and not home.is_symlink() and not home.stat().st_mode & 0o077)
    settings = home / "userdata/settings.json"
    if os.path.lexists(settings):
        migration = (Path(__file__).resolve().parents[2] /
                     "crates/providers/tests/fixtures/t3-worker-0.1.16.json").read_bytes()
        require(not settings.parent.is_symlink() and not settings.is_symlink()
                and settings.is_file() and settings.stat().st_size == len(migration)
                and settings.read_bytes() == migration)
    receipt = home / "axiom-worker-policy"
    require(receipt.is_file() and not receipt.is_symlink() and receipt.stat().st_size <= 1024)
    header, slots, saved = receipt.read_bytes().split(b"\n", 2)
    require(header == b"axiom-single-worker-v2" and 1 <= int(slots) <= 65535)
    require(read(t3, ["--version"]).strip() == b"t3 v0.1.16")
    # Every role needs observable effort and exactly the supported controls.
    # Do this before reserving quota, even if an earlier discovery succeeded.
    for command, flags in {
        "start": {b"--provider", b"--model", b"--option", b"--title", b"--json"},
        "configure": {b"--json"},
        "show": {b"--json", b"--messages"},
        "list": {b"--project", b"--json"},
    }.items():
        help_text = read(t3, ["thread", command, "--help"])
        require(flags <= controls(help_text, command))
    require(b"The running server (pid " in saved and b", started " in saved
            and read(t3, ["policy", "show"]).strip() == saved.strip())


def show(t3, args):
    data = read(t3, args, 512 * 1024)
    thread = json.loads(data, object_pairs_hook=unique_object)["thread"]
    expected = ROUTES[route(thread["title"])]
    require(thread["threadId"] == args[2] and thread["providerInstanceId"] == "codex"
            and thread["model"] == expected[0])
    # No model flags. This reads the selection without changing the thread.
    _, pair = selection(t3, args[2])
    require(pair == expected)
    sys.stdout.buffer.write(data)


def main(args, *, milestone="M8", launcher=__file__):
    require(milestone in ("M8", "M10", "M11", "M12B", "M12D", "M12D2", "M12D3"))
    os.environ.pop("OPENAI_API_KEY", None)
    os.environ.pop("CODEX_API_KEY", None)
    if milestone in ("M10", "M11", "M12B", "M12D", "M12D2", "M12D3"):
        require(not os.environ.get("OPENAI_BASE_URL"))
        if args == ["catalog", "finding"]:
            return supported(*WORK, recent=milestone in ("M12B", "M12D", "M12D2", "M12D3"))
    if len(args) == 2 and args[0] == "catalog":
        return supported(*ROUTES[args[1]], recent=milestone in ("M12B", "M12D", "M12D2", "M12D3"))
    path = Path(os.environ[f"AXIOM_{milestone}_LEDGER"])
    if args == ["init"]:
        ledger(path, milestone, init=True)
        return
    t3 = Path(os.environ[f"AXIOM_{milestone}_T3"])
    require(t3.is_absolute() and t3.is_file() and not t3.samefile(__file__) and not t3.samefile(launcher))
    match args:
        case ["thread", "start", project, "-", "--provider", "codex", "--model", model, \
              "--option", option, "--title", title, "--json"]:
            expected, effort = ROUTES[route(title)]
            require(re.fullmatch(UUID, project) and int(project.replace("-", ""), 16) != 0
                    and model == expected and option == f"reasoningEffort={effort}")
            supported(model, effort, recent=milestone in ("M12B", "M12D", "M12D2", "M12D3"))
            worker(t3)
            ledger(path, milestone, title=title)
        case ["thread", "show", thread, "--messages", "100", "--json"] | ["thread", "show", thread, "--json"]:
            require(re.fullmatch(rf"(mcp:)?{UUID}", thread))
            return show(t3, args)
        case ["thread", "configure", thread, "--json"]:
            require(re.fullmatch(rf"(mcp:)?{UUID}", thread))
            data, _ = selection(t3, thread)
            return sys.stdout.buffer.write(data)
        case ["thread", "list", "--project", project, "--json"]:
            require(re.fullmatch(rf"(\./)?{UUID}", project))
        case ["project", "add", checkout, "--title", title]:
            require(Path(checkout).is_absolute() and re.fullmatch(rf"Axiom-{UUID}", title))
        case ["--version" | "--help"] | ["status", "--help" | "--json"] | ["policy", "show"]:
            pass
        case ["thread", "--help"] | ["project", "add", "--help"]:
            pass
        case ["thread", "start" | "list" | "send" | "show" | "configure", "--help"]:
            pass
        case _:
            require(False)
    os.execv(t3, [str(t3), *args])


if __name__ == "__main__":
    try:
        main(sys.argv[1:])
    except (OSError, KeyError, ValueError, TypeError, RecursionError):
        sys.exit("M8 qualification unavailable. Check the original operation before continuing.")
