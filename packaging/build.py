"""Build the current clean Git revision and package its native desktop."""

import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import subprocess
import tempfile
from urllib.parse import urljoin

ASSETS = Path(__file__).resolve().parent
ROOT = ASSETS.parent
DIST = ROOT / "dist"
TARGETS = {
    "x86_64-unknown-linux-gnu": ("linux/x86_64", "unsigned"),
    "x86_64-pc-windows-msvc": ("windows/x86_64", "unsigned"),
    "aarch64-apple-darwin": ("macos/aarch64", "ad hoc app, unsigned DMG, no notarization"),
}


def run(*args, **kwargs):
    subprocess.run(args, check=True, **kwargs)


def output(*args, **kwargs):
    return subprocess.check_output(args, text=True, **kwargs).strip()


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        while block := stream.read(1024 * 1024):
            digest.update(block)
    return digest.hexdigest()


def copy(source, destination, mode=0o644):
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, destination)
    destination.chmod(mode)


def deb(binary, version, destination, work):
    # Derive ABI floors from the actual executable and the build host.
    (work / "debian").mkdir()
    (work / "debian/control").write_text(
        "Source: axiom-desktop\n\nPackage: axiom-desktop\nArchitecture: amd64\n"
    )
    (work / "debian/shlibs.local").write_text("libxdo 3 libxdo3\n")
    root = work / "debian/axiom-desktop"
    copy(binary, root / "usr/bin/axiom-desktop", 0o755)
    copy(ASSETS / "prerm", root / "DEBIAN/prerm", 0o755)
    deps = output("dpkg-shlibdeps", "-O", "debian/axiom-desktop/usr/bin/axiom-desktop", cwd=work)
    if not deps.startswith("shlibs:Depends=") or "libwebkit2gtk-4.1-0" not in deps:
        raise ValueError("Missing WebKitGTK dependency")
    copy(ROOT / "LICENSE", root / "usr/share/doc/axiom-desktop/copyright")
    copy(ASSETS / "axiom.desktop", root / "usr/share/applications/axiom-desktop.desktop")
    copy(ASSETS / "axiom.svg", root / "usr/share/icons/hicolor/scalable/apps/axiom-desktop.svg")
    (root / "DEBIAN/control").write_text(f"""Package: axiom-desktop
Version: {version}
Architecture: amd64
Section: devel
Priority: optional
Maintainer: Axiom contributors <SteoXX@users.noreply.github.com>
Depends: {deps.split('=', 1)[1]}
Recommends: git
Description: Axiom desktop for software project planning and review
""")
    # Staging directories must be searchable even under a private umask.
    for folder in [root, *root.rglob("*")]:
        if folder.is_dir():
            folder.chmod(0o755)
    package = destination / f"axiom-desktop_{version}_amd64.deb"
    run("dpkg-deb", "--root-owner-group", "--build", root, package)
    return package


def app_bundle(binary, version, app):
    contents = app / "Contents"
    copy(binary, contents / "MacOS/axiom-desktop", 0o755)
    copy(ASSETS / "axiom.icns", contents / "Resources/axiom.icns")
    copy(ROOT / "LICENSE", contents / "Resources/LICENSE")
    (contents / "Info.plist").write_bytes(plistlib.dumps({
        "CFBundleIdentifier": "io.github.SteoXX.Axiom",
        "CFBundleExecutable": "axiom-desktop",
        "CFBundleIconFile": "axiom.icns",
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleName": "Axiom",
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version,
        "CFBundleVersion": version,
        "CFBundleDevelopmentRegion": "en",
        "CFBundleLocalizations": ["en", "it"],
        "LSMinimumSystemVersion": "15.0",
        "LSApplicationCategoryType": "public.app-category.developer-tools",
        "NSHighResolutionCapable": True,
    }))


def package(binary, version, destination, target):
    with tempfile.TemporaryDirectory() as folder:
        work = Path(folder)
        if target == "linux/x86_64":
            return deb(binary, version, destination, work), sha256(binary)
        if target == "windows/x86_64":
            compiler = shutil.which("iscc") or Path(os.environ["ProgramFiles(x86)"]) / "Inno Setup 6/ISCC.exe"
            run(compiler, f"/DVersion={version}", f"/DBinary={binary}",
                f"/O{destination}", ASSETS / "axiom.iss")
            return destination / f"Axiom-{version}-windows-x64.exe", sha256(binary)
        if target != "macos/aarch64":
            raise ValueError("Unsupported native target")
        run("lipo", binary, "-verify_arch", "arm64")
        app = work / "Axiom.app"
        app_bundle(binary, version, app)
        run("codesign", "--force", "--sign", "-", app)
        run("codesign", "--verify", "--strict", app)
        signed_payload = sha256(app / "Contents/MacOS/axiom-desktop")
        (work / "Applications").symlink_to("/Applications", target_is_directory=True)
        image = destination / f"Axiom-{version}-macos-arm64.dmg"
        run("hdiutil", "create", "-volname", "Axiom", "-srcfolder", work,
            "-format", "UDZO", image)
        run("hdiutil", "verify", image)
        return image, signed_payload


def build_release(expected):
    messages = output("cargo", "build", "--release", "--locked", "-p", "axiom-desktop",
                      "--message-format=json-render-diagnostics", encoding="utf-8")
    binaries = [Path(event["executable"]) for event in map(json.loads, messages.splitlines())
                if event["reason"] == "compiler-artifact" and event.get("executable")
                and event["target"]["name"] == "axiom-desktop" and "bin" in event["target"]["kind"]]
    if binaries != [expected]:
        raise ValueError("Unexpected Cargo output. Check build.target and the native host")


def revision():
    if output("git", "status", "--porcelain"):
        raise ValueError("Build from a clean checkout")
    return output("git", "rev-parse", "HEAD")


def profiled_starts(target):
    if target == "linux/x86_64":
        return ("Private worker home selected in Setup, Python 3.10+, Bubblewrap with temporary overlay, "
                "no system Codex policy, Codex CLI 0.178.0 with an existing ChatGPT login")
    policy = {
        "windows/x86_64": r"C:\ProgramData\OpenAI\Codex\requirements.toml",
        "macos/aarch64": "/etc/codex/requirements.toml",
    }[target]
    return (f"Conditional on an existing administrator policy at {policy}, "
            "a private T3 worker in Setup, Codex CLI 0.178.0 and a fresh T3 report of a "
            "personal ChatGPT login with available native quota. See m12e-native.md")


def stage_guides(destination, commit):
    guides = ("INSTALL.md", "OPERATIONS.md", "m12b-setup.md", "m12e-native.md")
    base = f"https://github.com/SteoXX/Axiom/blob/{commit}/docs/"

    def link(match):
        target = match[1]
        if target.startswith("#") or target.partition("#")[0] in guides:
            return match[0]
        return f"]({urljoin(base, target)})"

    for name in guides:
        text = (ROOT / "docs" / name).read_text(encoding="utf-8")
        # Keep the operating guides offline. Pin references outside the
        # download to the same revision as the installed binary.
        text = re.sub(r"\]\(([^)\s]+)\)", link, text)
        (destination / name).write_text(text, encoding="utf-8")


def main():
    os.chdir(ROOT)
    commit = revision()
    if DIST.exists() and any(DIST.iterdir()):
        raise ValueError("Archive the existing dist/ before building")
    toolchain = output("rustc", "-vV")
    host = next(line[6:] for line in toolchain.splitlines() if line.startswith("host: "))
    target, signing = TARGETS[host]
    if os.getenv("CARGO_BUILD_TARGET") or os.getenv("AXIOM_EXPECTED_PLATFORM", target) != target:
        raise ValueError("Build with the native Cargo host for this runner")
    metadata = json.loads(output("cargo", "metadata", "--locked", "--format-version=1", "--no-deps"))
    version = next(p["version"] for p in metadata["packages"] if p["name"] == "axiom-desktop")
    name = "axiom-desktop.exe" if os.name == "nt" else "axiom-desktop"
    binary = Path(metadata["target_directory"]) / "release" / name
    build_release(binary)
    DIST.mkdir(exist_ok=True)
    artifact, installed_hash = package(binary, version, DIST, target)
    if revision() != commit:
        raise ValueError("Source changed during build")
    system = platform.platform()
    if hasattr(platform, "freedesktop_os_release") and target == "linux/x86_64":
        system = platform.freedesktop_os_release()["PRETTY_NAME"] + " " + system
    runtime = {
        "windows/x86_64": "Windows 11 x64, Visual C++ x64 runtime, WebView2 Evergreen",
        "macos/aarch64": "macOS 15+ on Apple silicon, system WebKit",
    }.get(target)
    if target == "linux/x86_64":
        runtime = output("dpkg-deb", "-f", artifact, "Depends")
    manifest = {
        "installed_binary_sha256": installed_hash,
        "prerequisites": {
            "runtime": runtime,
            "repositories": "Git and project-specific check tools",
            "ai": "T3 Code 0.1.16 and an authorized provider",
            "profiled_starts": profiled_starts(target),
        },
        "commit": commit, "version": version, "target": host, "signing": signing,
        "os": system, "toolchain": toolchain, "artifact": artifact.name,
        "sha256": sha256(artifact), "cargo_binary_sha256": sha256(binary),
    }
    stage_guides(DIST, commit)
    (DIST / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    (DIST / "SHA256SUMS").write_text(f"{manifest['sha256']}  {artifact.name}\n", encoding="ascii")
    print(json.dumps(manifest, indent=2))


if __name__ == "__main__":
    main()
