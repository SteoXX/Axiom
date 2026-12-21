"""Hosted discovery and private T3 service with synthetic Codex. No account or turn."""
import hashlib
import os
from pathlib import Path
import platform
import subprocess
import tempfile


def unpack(root, project, version, name, digest, binary):
    bundle = root / name
    url = f"https://github.com/{project}/releases/download/{version}/{name}"
    subprocess.run(["curl", "--fail", "--location", "--silent", "--show-error",
                    "--max-time", "180", "--output", str(bundle), url], check=True)
    checksum = hashlib.sha256()
    with bundle.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            checksum.update(chunk)
    if checksum.hexdigest() != digest:
        raise SystemExit("Unexpected upstream archive digest")
    dest = root / project.split("/")[0]
    dest.mkdir()
    subprocess.run(["tar", "-xf", str(bundle), "-C", str(dest)], check=True)
    paths = [path for path in dest.rglob(binary) if path.is_file()]
    if len(paths) != 1:
        raise SystemExit("Ambiguous native executable")
    return paths[0]


def check(root):
    if os.name == "nt" and platform.machine().lower() in ("amd64", "x86_64"):
        t3 = ("t3-0.1.16-win32-x64.zip",
              "44af39d648fccec3ae5a5c9163d527432052812bd8025c774202f0db70012219", "t3.exe")
        codex = ("codex-x86_64-pc-windows-msvc.exe.tar.gz",
                 "52cc3086f23ad3e4fa07caf1cd7a2611f1909989c98aa2a98196e8d7c88d7b66",
                 "codex-x86_64-pc-windows-msvc.exe")
    elif platform.system() == "Darwin" and platform.machine() == "arm64":
        t3 = ("t3-0.1.16-darwin-arm64.tar.gz",
              "a9cb55a39c98e7d135e966edccc222a08c7ddba23c950e6730a3e045efd714b1", "t3")
        codex = ("codex-aarch64-apple-darwin.tar.gz",
                 "a28d9ea62b56fd3a14769f045f433020f654ebc72255cb998d82b59ae0bcbbf7",
                 "codex-aarch64-apple-darwin")
    else:
        raise SystemExit("Expected a native Windows x64 or macOS arm64 host")
    tools = {
        "AXIOM_FIXTURE_T3": str(unpack(root, "pingdotgg/t3code", "v0.1.16", *t3)),
        "AXIOM_FIXTURE_CODEX": str(unpack(root, "openai/codex", "rust-v0.178.0", *codex)),
    }
    subprocess.run(["cargo", "test", "--locked", "-p", "axiom-providers", "--lib",
                    "cli::native::policy::tests::pinned_discovery", "--", "--ignored", "--exact"],
                   env={**os.environ, **tools}, check=True, timeout=360)
    subprocess.run(["cargo", "test", "--locked", "-p", "axiom-background",
                    "--test", "native_setup", "pinned_service_without_account",
                    "--", "--ignored", "--exact"],
                   env={**os.environ, "AXIOM_FIXTURE_T3": tools["AXIOM_FIXTURE_T3"]},
                   check=True, timeout=600)


if __name__ == "__main__":
    if os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        raise SystemExit("Use the manual native checks on a disposable hosted runner")
    with tempfile.TemporaryDirectory() as work:
        check(Path(work))
