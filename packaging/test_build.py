"""Offline staging and failure checks. Never install to the host."""

import json
import os
from pathlib import Path
import plistlib
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import build


class PackagingTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="Axiom è ")
        self.addCleanup(directory.cleanup)
        self.work = Path(directory.name)

    @unittest.skipUnless(sys.platform == "win32", "Requires native Inno Setup")
    def test_windows_installer_compiles_before_workspace_build(self):
        # Exercise the real Pascal compiler without running the installer.
        payload = self.work / "axiom-desktop.exe"
        payload.write_bytes(b"fixture")
        artifact, digest = build.package(payload, "0.2.0", self.work, "windows/x86_64")
        self.assertTrue(artifact.is_file())
        self.assertEqual(digest, build.sha256(payload))

    def test_manifest_distinguishes_worker_prerequisites(self):
        self.assertIn("Bubblewrap", build.profiled_starts("linux/x86_64"))
        for target, path in [
            ("windows/x86_64", r"C:\ProgramData\OpenAI\Codex\requirements.toml"),
            ("macos/aarch64", "/etc/codex/requirements.toml"),
        ]:
            description = build.profiled_starts(target)
            self.assertIn(path, description)
            self.assertIn("administrator policy", description)
            self.assertIn("personal ChatGPT", description)
            self.assertNotIn("Bubblewrap", description)

    def test_worker_guides_keep_local_links_and_pin_external_references(self):
        commit = "a" * 40
        build.stage_guides(self.work, commit)
        guide = (self.work / "m12e-native.md").read_text(encoding="utf-8")
        self.assertIn("](OPERATIONS.md#capabilities)", guide)
        self.assertTrue((self.work / "OPERATIONS.md").is_file())
        self.assertIn(f"/blob/{commit}/docs/TESTING.md#native-worker-verification", guide)
        self.assertIn(f"/blob/{commit}/scripts/serve_workers.py", guide)
        self.assertIn("https://github.com/SteoXX/Axiom/issues/89", guide)

    def test_mac_layout(self):
        app = self.work / "Axiom.app"
        binary = self.work / "desktop"
        binary.write_bytes(b"fixture")
        build.app_bundle(binary, "0.2.0", app)
        contents = app / "Contents"
        info = plistlib.loads((contents / "Info.plist").read_bytes())
        self.assertEqual(info["CFBundleVersion"], "0.2.0")
        self.assertEqual(info["CFBundleLocalizations"], ["en", "it"])
        self.assertEqual((contents / "MacOS" / info["CFBundleExecutable"]).read_bytes(), b"fixture")
        self.assertTrue((contents / "Resources" / info["CFBundleIconFile"]).read_bytes().startswith(b"icns"))

    def test_reject_intel_mac(self):
        with self.assertRaisesRegex(ValueError, "Unsupported"):
            build.package(self.work / "unknown", "0.2.0", self.work, "macos/x86_64")

    def test_reject_stale_default_binary_on_configured_target(self):
        stale = self.work / "release/axiom-desktop"
        build.copy(Path(__file__), stale)
        message = json.dumps({"reason": "compiler-artifact", "executable": str(self.work / "other"),
                              "target": {"name": "axiom-desktop", "kind": ["bin"]}})
        with patch.object(build, "output", return_value=message):
            with self.assertRaisesRegex(ValueError, "build.target"):
                build.build_release(stale)

    def test_reject_dirty_sources(self):
        with patch.object(build, "output", return_value=" M Cargo.toml"):
            with self.assertRaisesRegex(ValueError, "clean"):
                build.revision()

    @unittest.skipUnless(sys.platform == "linux", "Requires native dpkg tools")
    def test_reject_missing_webkit(self):
        with self.assertRaisesRegex(ValueError, "WebKitGTK"):
            build.package(Path("/bin/true"), "0.2.0", self.work, "linux/x86_64")

    @unittest.skipUnless(sys.platform == "linux", "Requires native dpkg tools")
    def test_dpkg_respects_running_owner_on_both_upgrade_paths(self):
        # A nonzero old prerm alone cannot refuse the update. dpkg retries
        # with the incoming prerm and the special "failed-upgrade" action.
        root = self.work / "isolated"
        (root / "var/lib/dpkg").mkdir(parents=True)
        args = ["dpkg", f"--root={root}", f"--log={root}/dpkg.log", "--force-not-root", "--force-script-chrootless"]
        stage = self.work / "fixture"
        build.copy(Path("/bin/dash"), stage / "usr/bin/axiom-desktop", 0o755)
        build.copy(build.ASSETS / "prerm", stage / "DEBIAN/prerm", 0o755)
        for version in ("1", "2"):
            (stage / "DEBIAN/control").write_text(
                f"Package: axiom-desktop\nVersion: {version}\nArchitecture: amd64\n"
                "Maintainer: Test <test@example.invalid>\nDescription: Fixture\n"
            )
            build.run("dpkg-deb", "--root-owner-group", "--build", stage, self.work / f"{version}.deb")
        build.run(*args, "--install", self.work / "1.deb")
        binary = root / "usr/bin/axiom-desktop"
        with subprocess.Popen([binary, "-c", "read token"], stdin=subprocess.PIPE) as process:
            try:
                for command in (["--install", self.work / "2.deb"], ["--remove", "axiom-desktop"]):
                    result = subprocess.run([*args, *command], capture_output=True, timeout=10)
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn(b"Quit Axiom", result.stderr)
                    self.assertTrue(os.path.samefile(binary, f"/proc/{process.pid}/exe"))
            finally:
                process.terminate()
        build.run(*args, "--install", self.work / "2.deb")
        build.run(*args, "--remove", "axiom-desktop")
        self.assertFalse(binary.exists())


if __name__ == "__main__":
    unittest.main()
