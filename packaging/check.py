"""Install and exercise the packages only on a fresh hosted runner."""

from contextlib import closing
import json
import os
from pathlib import Path
import plistlib
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time

from build import DIST, ROOT, output, package, revision, run, sha256

BASE = "b0837a592b1f4d533714b138342c2171ea7b33d4"
SILENT = ("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART")


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def step(message):
    print(message, flush=True)
    with (DIST / "checks.txt").open("a", encoding="utf-8") as log:
        print(message, file=log)


class Ubuntu:
    binary = Path("/usr/bin/axiom-desktop")
    menu = Path("/usr/share/applications/axiom-desktop.desktop")

    @classmethod
    def install(cls, artifact, version, digest):
        run("sudo", "apt-get", "install", "--reinstall", "-y", artifact)
        require(output("dpkg-query", "-W", "-f=${Version}", "axiom-desktop") == version, "deb version")
        run("desktop-file-validate", cls.menu)
        require(sha256(cls.binary) == digest, "deb payload changed")

    @classmethod
    def remove(cls):
        run("sudo", "apt-get", "remove", "-y", "axiom-desktop")
        require(not cls.menu.exists(), "Desktop entry remains")


class Windows:
    @staticmethod
    def registration():
        import winreg
        key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\io.github.SteoXX.Axiom_is1"
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as handle:
                return winreg.QueryValueEx(handle, "DisplayVersion")[0]
        except FileNotFoundError:
            return None

    def __init__(self):
        self.binary = Path(os.environ["LOCALAPPDATA"]) / "Programs/Axiom/axiom-desktop.exe"
        self.menu = Path(os.environ["APPDATA"]) / "Microsoft/Windows/Start Menu/Programs/Axiom.lnk"
        require(not self.registration() and not self.menu.exists(), "Axiom already registered")

    def install(self, artifact, version, digest):
        run(artifact, *SILENT, timeout=120)
        require(self.registration() == version and self.menu.is_file(), "Missing Windows registration")
        require(sha256(self.binary) == digest, "Windows payload changed")

    def remove(self):
        run(self.binary.parent / "unins000.exe", *SILENT, timeout=120)
        require(not self.registration() and not self.menu.exists(), "Windows registration remains")


class Mac:
    app = Path.home() / "Applications/Axiom.app"
    binary = app / "Contents/MacOS/axiom-desktop"

    @classmethod
    def install(cls, artifact, version, digest):
        with tempfile.TemporaryDirectory() as folder:
            mount = Path(folder) / "volume"
            run("hdiutil", "attach", "-readonly", "-nobrowse", "-mountpoint", mount, artifact)
            try:
                cls.app.parent.mkdir(exist_ok=True)
                if cls.app.exists():
                    cls.remove()
                run("ditto", mount / "Axiom.app", cls.app)
            finally:
                run("hdiutil", "detach", mount)
        run("codesign", "--verify", "--strict", cls.app)
        require(sha256(cls.binary) == digest, "Signed Mac payload changed")
        info = plistlib.loads((cls.app / "Contents/Info.plist").read_bytes())
        require(info["CFBundleVersion"] == version, "App version")

    @classmethod
    def remove(cls):
        shutil.rmtree(cls.app)


def blocked_upgrade(binary, artifact):
    if sys.platform == "darwin":
        return  # Finder replacement requires an explicit quit by the user.
    digest = sha256(binary)
    args = ["sudo", "dpkg", "--install", artifact] if sys.platform == "linux" else [artifact, *SILENT]
    result = subprocess.run(args, timeout=120)
    require(result.returncode != 0 and sha256(binary) == digest, "Installer replaced a running engine")
    step("Passed refusal to upgrade while the previous engine was running")


def drain(binary, profile, incompatible=None, artifact=None):
    """Run a real engine, then drain it with its own installed client."""
    env = {**os.environ, "AXIOM_DATA_DIR": str(profile), "AXIOM_T3_PATH": str(profile / "absent"),
           "T3CODE_HOME": str(profile / "unconfigured")}
    options = dict(cwd=profile, env=env)
    with subprocess.Popen([binary, "--axiom-engine", profile], **options) as owner:
        try:
            deadline = time.monotonic() + 20
            db = profile / "clarifications.sqlite3"
            while not db.exists() and owner.poll() is None and time.monotonic() < deadline:
                time.sleep(0.1)
            time.sleep(2)  # Let startup finish before the single shutdown request.
            if incompatible:
                probe = subprocess.run([incompatible, "--quit-engine"], timeout=15, **options)
                require(probe.returncode != 0 and owner.poll() is None, "Incompatible client quit M11")
            if artifact:
                blocked_upgrade(binary, artifact)
            run(binary, "--quit-engine", timeout=20, **options)
            require(owner.wait(timeout=20) == 0, "Failed to drain the installed engine")
        finally:
            if owner.poll() is None:
                owner.kill()  # Only our disposable fixture child.
    with closing(sqlite3.connect(db.as_uri() + "?mode=ro", uri=True)) as connection:
        require(connection.execute("SELECT paused FROM engine_control").fetchone() == (1,), "Lost pause")
        return set(connection.execute("SELECT request_id FROM engine_requests"))


def main():
    os.chdir(ROOT)
    require(os.getenv("RUNNER_ENVIRONMENT") == "github-hosted", "Requires a disposable hosted runner")
    target = os.environ["AXIOM_EXPECTED_PLATFORM"]
    manifest = json.loads((DIST / "manifest.json").read_text())
    artifact = DIST / manifest["artifact"]
    require(revision() == manifest["commit"] and sha256(artifact) == manifest["sha256"], "Stale package")
    require(output("git", "-C", "target/previous", "rev-parse", "HEAD") == BASE, "Wrong M11 checkout")
    installer = {"linux/x86_64": Ubuntu, "windows/x86_64": Windows, "macos/aarch64": Mac}[target]()
    require(not installer.binary.exists() and not installer.binary.is_symlink(), "Existing install")
    if target == "macos/aarch64":
        require(not Mac.app.exists() and not Mac.app.is_symlink(), "Existing app")
    previous = ROOT / "target/debug" / installer.binary.name
    current = ROOT / "target/release" / installer.binary.name
    require(sha256(current) == manifest["cargo_binary_sha256"], "Stale build")

    def launch():
        run(sys.executable, "-B", ROOT / "scripts/smoke_desktop.py", installer.binary, target, timeout=60)

    def install():
        installer.install(artifact, manifest["version"], manifest["installed_binary_sha256"])

    with tempfile.TemporaryDirectory(prefix="Axiom checks ") as directory:
        work = Path(directory).resolve()
        profile = work / "profile è"
        profile.mkdir(mode=0o700)
        step(f"Starting {manifest['commit']} on {target}, M11 debug fixture {BASE}")
        install()
        launch()
        if target == "linux/x86_64":
            install()
            step("Passed same-version reinstall with matching payload")
        installer.remove()
        require(not installer.binary.exists(), "Candidate still installed")
        step("Passed clean install, installed WebView smoke and uninstall")

        baseline, installed_hash = package(previous, "0.1.0", work, target)
        installer.install(baseline, "0.1.0", installed_hash)
        receipts = drain(installer.binary, profile, incompatible=current, artifact=artifact)
        require(receipts, "Missing M11 shutdown receipt")
        step("Passed M11 install, incompatible quit refusal and original engine drain")

        install()
        reopened = drain(installer.binary, profile)
        require(receipts < reopened, "Previous receipts lost or new shutdown absent")
        snapshots = list((profile / "backups").glob("v23-*/clarifications.sqlite3"))
        require(len(snapshots) == 1, "Missing or duplicate M11 snapshot")
        for path, version in [(snapshots[0], 23), (profile / "clarifications.sqlite3", 29)]:
            with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as connection:
                require(connection.execute("PRAGMA quick_check").fetchone() == ("ok",), "Integrity error")
                require(connection.execute("PRAGMA user_version").fetchone() == (version,), "Schema drift")
                ids = set(connection.execute("SELECT request_id FROM engine_requests"))
                require(receipts <= ids, "Missing M11 receipt in snapshot or migrated profile")
                if version == 29:
                    grants = connection.execute("SELECT count(*) FROM verification_grants").fetchone()
                    require(grants == (0,), "Migration granted repair recovery without consent")
        launch()
        step("Passed upgrade to schema 29, no inherited recovery grants, profile reopen and installed WebView smoke")

        db = profile / "clarifications.sqlite3"
        digest = sha256(db)
        installer.remove()
        require(not installer.binary.exists() and digest == sha256(db), "Removal or retention failed")
        step("Passed removal and byte-for-byte journal retention")


if __name__ == "__main__":
    main()
