#!/usr/bin/env python3
"""Run the qualified local T3 CLI with Codex delegation disabled on Linux.

Use a separate, private T3CODE_HOME for trusted synthetic projects. No
settings or policy on the host are changed. This does not sandbox commands.
"""
import os
from pathlib import Path
import shutil
import select
import re
import signal
import subprocess
import sys
import time
import tempfile

POLICY = b"[mcp_servers]\n[features]\nmulti_agent=false\nmulti_agent_v2=false\n"
ARGS = "-c agents.enabled=false -c features.multi_agent=false -c features.multi_agent_v2=false"


# In the installed app the engine passes this script and the exact migration
# bytes via python3 -I -c. Never resolve files relative to the installed binary.
EMBEDDED = "__file__" not in globals()


def check_dedicated(home):
    # The ordinary CLI can create databases in a previously empty home.
    # Only reuse an explicitly initialized home or an earlier launcher receipt.
    receipt = home / "axiom-worker-policy"
    marker = home / ".axiom-worker-home"
    if os.path.lexists(receipt):
        if (receipt.is_symlink() or not receipt.is_file() or receipt.stat().st_size > 1024
                or not re.fullmatch(
                    rb"axiom-single-worker-v2\n[1-9][0-9]{0,4}\nNo managed policy on this machine\. "
                    rb"Every setting belongs to the user\.\s+The running server \(pid [1-9][0-9]*, started "
                    rb"[^\n]+\) runs without a policy, as installed\.\n", receipt.read_bytes())):
            sys.exit("Unrecognized policy receipt")
    elif os.path.lexists(marker):
        if (marker.is_symlink() or not marker.is_file() or marker.stat().st_size != len(MARKER)
                or marker.read_bytes() != MARKER):
            sys.exit("Unrecognized worker home")
    elif any(home.iterdir()):
        sys.exit("Choose an empty, dedicated worker home")


MARKER = b"Axiom dedicated worker home v1\n"


def serve(home, t3):
    import fcntl

    # Serialize independent engines that were given the same dedicated home.
    # This descriptor stays open until the supervising process exits.
    directory = os.open(home, os.O_DIRECTORY | os.O_RDONLY | os.O_NOFOLLOW)
    fcntl.flock(directory, fcntl.LOCK_EX | fcntl.LOCK_NB)
    if Path("/etc/codex/requirements.toml").read_bytes() != POLICY:
        sys.exit("Missing worker restrictions")
    if os.environ.get("T3CODE_CODEX_LAUNCH_ARGS") != ARGS:
        sys.exit("Unexpected launch arguments")
    status = subprocess.run(["codex", "login", "status"], stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, timeout=10)
    if status.returncode or status.stdout.splitlines()[-1:] != [b"Logged in using ChatGPT"]:
        sys.exit(81 if EMBEDDED else "Use an existing Codex ChatGPT login")
    slots = os.environ.get("AXIOM_T3_WORKER_SLOTS", "5")
    if not slots.isdecimal() or not 1 <= int(slots) <= 65535:
        sys.exit("Set AXIOM_T3_WORKER_SLOTS to a positive 16-bit count")
    receipt = home / "axiom-worker-policy"
    check_dedicated(home)
    marker = home / ".axiom-worker-home"
    if not receipt.exists() and not marker.exists():
        with marker.open("xb") as file:
            file.write(MARKER)
    # This profile is exclusive. Never adopt an existing server or its receipt.
    if "No T3 Code server is running" not in subprocess.check_output([t3, "policy", "show"], text=True):
        sys.exit(83 if EMBEDDED else "A T3 server is already running in this profile")
    with subprocess.Popen([t3, "serve", "--host", "127.0.0.1"],
                          stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as child:
        signal.signal(signal.SIGTERM, lambda *_: child.terminate())
        try:
            for _ in range(60):
                if child.poll() is not None:
                    sys.exit("T3 exited during startup")
                policy = subprocess.check_output([t3, "policy", "show"], text=True, timeout=5)
                if (policy.startswith("No managed policy on this machine.")
                        and f"The running server (pid {child.pid}, started " in policy
                        and policy.strip().endswith("runs without a policy, as installed.")):
                    with tempfile.NamedTemporaryFile("w", dir=home, delete=False) as record:
                        record.write(f"axiom-single-worker-v2\n{int(slots)}\n" + policy.strip() + "\n")
                    os.replace(record.name, receipt)
                    print("Local T3 worker profile ready", flush=True)
                    if EMBEDDED:
                        # Only the owning engine holds the write end. Closing
                        # its last desktop window does not close this pipe.
                        while child.poll() is None:
                            if select.select([sys.stdin], [], [], 0.5)[0]:
                                return
                    sys.exit(child.wait())
                time.sleep(0.5)
            sys.exit("Unable to confirm the new T3 server")
        finally:
            if child.poll() is None:
                child.terminate()
                try:
                    child.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    child.kill()


def main():
    os.umask(0o077)
    for name in ("OPENAI_API_KEY", "CODEX_API_KEY", "OPENAI_BASE_URL", "OPENAI_API_BASE",
                 "OPENAI_ACCESS_TOKEN", "CODEX_ACCESS_TOKEN"):
        os.environ.pop(name, None)
    home = Path(os.environ.get("T3CODE_HOME", ""))
    t3 = os.environ["AXIOM_T3_PATH"] if EMBEDDED else shutil.which("t3")
    if not home.is_absolute() or home.resolve() == (Path.home() / ".t3").resolve():
        sys.exit("Set T3CODE_HOME to a dedicated absolute path")
    root = home.resolve()
    protected = [(Path.home() / ".t3").resolve(), (Path.home() / ".codex").resolve(),
                 Path(os.environ.get("CODEX_HOME", Path.home() / ".codex")).resolve()]
    if EMBEDDED:
        protected.append(Path.cwd().resolve())
    if any(root.is_relative_to(other) or other.is_relative_to(root) for other in protected):
        sys.exit("Use a separate profile outside Axiom and T3 Code data")
    if any(os.path.lexists(folder / ".git") for folder in (root, *root.parents)):
        sys.exit("Choose a dedicated home outside Git checkouts")
    home.mkdir(exist_ok=True, mode=0o700)
    if (home.is_symlink() or home.stat().st_mode & 0o077
            or home.stat().st_uid != os.getuid() or (home / "userdata").is_symlink()
            or (home / "axiom-worker-policy").is_symlink()):
        sys.exit("Use a private, uncustomized profile")
    check_dedicated(home)
    settings = home / "userdata/settings.json"
    migration = MIGRATION if EMBEDDED else (Path(__file__).resolve().parents[1] / 'crates/providers/tests/fixtures/t3-worker-0.1.16.json').read_bytes()
    if os.path.lexists(settings) and (
            not (home / "axiom-worker-policy").is_file() or settings.is_symlink()
            or not settings.is_file() or settings.stat().st_size != len(migration)
            or settings.read_bytes() != migration):
        sys.exit("Use a private, uncustomized profile")
    if not t3 or subprocess.check_output([t3, "--version"], text=True).strip() != "t3 v0.1.16":
        sys.exit("Requires T3 Code 0.1.16")
    if EMBEDDED and shutil.which("codex") != os.environ.get("AXIOM_CODEX_PATH"):
        sys.exit(82)
    if subprocess.check_output(["codex", "--version"], text=True).strip() != "codex-cli 0.178.0":
        sys.exit("Requires Codex CLI 0.178.0")
    if sys.argv[1:] == ["--inside"]:
        return serve(home, t3)
    if sys.platform != "linux" or os.path.lexists("/etc/codex"):
        sys.exit("Requires Linux without a pre-existing system Codex policy")
    # Apply the empty MCP allowlist to this server and its descendants only.
    # An ordinary config override is insufficient. T3 injects its own servers
    # at thread creation, after the provider's command-line options.
    os.environ["T3CODE_CODEX_LAUNCH_ARGS"] = ARGS
    os.environ["DO_NOT_TRACK"] = "1"
    command = [
        "/usr/bin/bwrap" if EMBEDDED else "bwrap", "--die-with-parent", "--bind", "/", "/", "--dev", "/dev", "--proc", "/proc", "--overlay-src", "/etc",
        "--tmp-overlay", "/etc",
    ]
    # A disposable Codex home can reference an existing login. Never let a
    # refresh or overwrite through that link modify the external credential.
    auth = Path(os.environ.get("CODEX_HOME", Path.home() / ".codex")) / "auth.json"
    if auth.is_symlink():
        try:
            target = auth.resolve(strict=True)
            if not target.is_file():
                raise ValueError()
        except (OSError, RuntimeError, ValueError):
            sys.exit(81 if EMBEDDED else "Check the existing sign-in link")
        command += ["--ro-bind", str(target), str(target)]
    if EMBEDDED:
        # Keep stdin for lifetime control. Replace the wrapper so that
        # --die-with-parent is bound directly to the engine.
        with tempfile.TemporaryFile() as policy:
            policy.write(POLICY)
            policy.seek(0)
            os.set_inheritable(policy.fileno(), True)
            command += [
                "--ro-bind-data", str(policy.fileno()), "/etc/codex/requirements.toml",
                "--", sys.executable, *sys.orig_argv[1:], "--inside",
            ]
            os.execvp(command[0], command)
    result = subprocess.run(command + [
        "--ro-bind-data", "0", "/etc/codex/requirements.toml",
        "--", sys.executable, str(Path(__file__).resolve()), "--inside",
    ], input=POLICY)
    sys.exit(result.returncode)


if __name__ == "__main__":
    main()
