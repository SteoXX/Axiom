#!/usr/bin/env python3
"""Run the qualified local T3 CLI with Codex delegation disabled on Linux.

Use a separate, private T3CODE_HOME for trusted synthetic projects. No
settings or policy on the host are changed. This does not sandbox commands.
"""
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import time
import tempfile

POLICY = b"[mcp_servers]\n[features]\nmulti_agent=false\nmulti_agent_v2=false\n"
ARGS = "-c agents.enabled=false -c features.multi_agent=false -c features.multi_agent_v2=false"


def serve(home, t3):
    if Path("/etc/codex/requirements.toml").read_bytes() != POLICY:
        sys.exit("Missing worker restrictions")
    if os.environ.get("T3CODE_CODEX_LAUNCH_ARGS") != ARGS:
        sys.exit("Unexpected launch arguments")
    if subprocess.check_output(["codex", "login", "status"], stderr=subprocess.STDOUT).splitlines()[-1] != b"Logged in using ChatGPT":
        sys.exit("Use an existing Codex ChatGPT login")
    slots = os.environ.get("AXIOM_T3_WORKER_SLOTS", "5")
    if not slots.isdecimal() or not 1 <= int(slots) <= 65535:
        sys.exit("Set AXIOM_T3_WORKER_SLOTS to a positive 16-bit count")
    receipt = home / "axiom-worker-policy"
    # This profile is exclusive. Never adopt an existing server or its receipt.
    if "No T3 Code server is running" not in subprocess.check_output([t3, "policy", "show"], text=True):
        sys.exit("A T3 server is already running in this profile")
    with subprocess.Popen([t3, "serve", "--host", "127.0.0.1"],
                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as child:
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
    home = Path(os.environ.get("T3CODE_HOME", ""))
    t3 = shutil.which("t3")
    if not home.is_absolute() or home.resolve() == (Path.home() / ".t3").resolve():
        sys.exit("Set T3CODE_HOME to a dedicated absolute path")
    home.mkdir(exist_ok=True, mode=0o700)
    if home.is_symlink() or home.stat().st_mode & 0o077:
        sys.exit("Use a private, uncustomized profile")
    settings = home / "userdata/settings.json"
    migration = b'{\n  "projectSettingsFolded": true,\n  "providerDisplayNamesMigrated": true,\n  "idleCompaction": "onReturn"\n}\n'
    if os.path.lexists(settings) and (
            not (home / "axiom-worker-policy").is_file() or settings.is_symlink()
            or not settings.is_file() or settings.stat().st_size != len(migration)
            or settings.read_bytes() != migration):
        sys.exit("Use a private, uncustomized profile")
    if not t3 or subprocess.check_output([t3, "--version"], text=True).strip() != "t3 v0.1.16":
        sys.exit("Requires T3 Code 0.1.16")
    if subprocess.check_output(["codex", "--version"], text=True).strip() != "codex-cli 0.178.0":
        sys.exit("Requires Codex CLI 0.178.0")
    if sys.argv[1:] == ["--inside"]:
        serve(home, t3)
    if sys.platform != "linux" or os.path.lexists("/etc/codex"):
        sys.exit("Requires Linux without a pre-existing system Codex policy")
    # Apply the empty MCP allowlist to this server and its descendants only.
    # An ordinary config override is insufficient. T3 injects its own servers
    # at thread creation, after the provider's command-line options.
    os.environ.pop("OPENAI_API_KEY", None)
    os.environ["T3CODE_CODEX_LAUNCH_ARGS"] = ARGS
    os.environ["DO_NOT_TRACK"] = "1"
    result = subprocess.run([
        "bwrap", "--die-with-parent", "--bind", "/", "/", "--dev", "/dev", "--proc", "/proc", "--overlay-src", "/etc",
        "--tmp-overlay", "/etc", "--ro-bind-data", "0", "/etc/codex/requirements.toml",
        "--", sys.executable, str(Path(__file__).resolve()), "--inside",
    ], input=POLICY)
    sys.exit(result.returncode)


if __name__ == "__main__":
    main()
