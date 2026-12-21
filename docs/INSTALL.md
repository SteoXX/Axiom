# Install an Axiom desktop candidate

Axiom 0.2.0 is an internal test build. Use a disposable native account and synthetic projects. No Rust toolchain, source checkout, WSL or VM is needed to run it. The desktop executable also hosts the local engine.

Obtain the artifact from a trusted, successful **Native installation candidates** run. Extract it into an empty directory. Match the full commit and CPU in `manifest.json` against the intended run, check `result.txt` and `checks.txt`, then verify the package against `SHA256SUMS`. A checksum detects corruption. It cannot authenticate an unsigned download. Do not disable OS security protections to install an untrusted build. Failed jobs can include partial packages for diagnosis only.

## Ubuntu x64

Use the Ubuntu 24.04 x64 build on a graphical desktop. APT resolves the package's GTK 3, WebKitGTK 4.1, OpenSSL and X11 library requirements. Locally built packages can require newer libraries. This unsigned deb targets Ubuntu. Other distributions and AppImage are unqualified.

```sh
sha256sum -c SHA256SUMS
sudo apt install ./axiom-desktop_0.2.0_amd64.deb
axiom-desktop
```

The **Axiom** application menu entry also starts the desktop. To update after shutdown, install the new deb with the same APT command. If both builds are version 0.2.0, use `sudo apt install --reinstall ./axiom-desktop_0.2.0_amd64.deb` and compare `sha256sum /usr/bin/axiom-desktop` with `installed_binary_sha256` in the new manifest. To remove, run `sudo apt remove axiom-desktop`. For rollback, remove the candidate and install the saved, verified earlier deb before restoring its matching profile.

## Windows 11 x64

Install the x64 Microsoft Visual C++ runtime and [Microsoft Edge WebView2 Evergreen Runtime](https://developer.microsoft.com/microsoft-edge/webview2/). Setup checks the [runtime registration](https://learn.microsoft.com/microsoft-edge/webview2/concepts/distribution#detect-if-a-webview2-runtime-is-already-installed) and stops if missing. It does not install a browser or download a runtime.

```powershell
Get-FileHash .\Axiom-0.2.0-windows-x64.exe -Algorithm SHA256
Get-Content .\SHA256SUMS
```

Compare all 64 hexadecimal digits. Run the installer as the intended user. It is unsigned and SmartScreen or organizational policy may block it. Launch **Start → Axiom**. Files live under `%LOCALAPPDATA%\Programs\Axiom`. To update, quit and run the next installer from the same account. Remove through **Settings → Apps → Installed apps → Axiom → Uninstall**. To roll back, uninstall the candidate and reinstall the previous verified installer with the matching profile.

## macOS 15 arm64

Use Apple silicon with the system WebKit. Run `shasum -a 256 -c SHA256SUMS` in Terminal. Open `Axiom-0.2.0-macos-arm64.dmg`, drag **Axiom.app** into Applications or your own `~/Applications`, eject the disk image, then launch the installed copy from Finder. The app has an ad hoc signature only. The image is unsigned and the app is neither Developer ID signed nor notarized. Gatekeeper can block launch. Record a blocked launch and use an approved distribution if required.

To update, quit all windows and engines before replacing the entire installed app from the new disk image. Finder does not enforce the engine check. Move the app to Trash to remove it. To roll back, copy back the previous verified app and restore its matching profile before launch.

**Intel Mac** requires a separate x86_64 build and native installation, migration and WebKit checks. No Intel or universal package is qualified by the arm64 results.

## First launch and optional tools

Without T3 Code, expect setup guidance in Overview and Settings. Drafting, inspection and local tools remain available. Install Git for local repository operations. AI turns require T3 Code. A linked target requires its T3 connection. There is no direct provider fallback. The optional dedicated Linux worker service additionally requires Python 3.10+, Bubblewrap with temporary overlay support, T3 0.1.16, Codex CLI 0.178.0 with an existing ChatGPT login and a private, separate worker directory. Windows and Apple Silicon use [separate native prerequisites](m12e-native.md#native-prerequisites), including an existing administrator policy. The installer does not configure these tools or start a service.

On Ubuntu open **Axiom** from the application menu. Go to **Setup and diagnostics → Connect T3 Code**, review the detected versions, choose the proposed private location or another unused folder and select **Create private profile and save paths**. You can enter absolute executable paths here. **Start dedicated T3 service** is a separate action. The [desktop setup guide](m12b-setup.md) explains the optional environment overrides. Normal setup needs no shell variables. Save a backup of the stopped Axiom profile and its separate worker directory before updating.

## Protect state before updating or removing

1. Reconcile outstanding work. Choose **Quit Axiom**, close other windows and wait for every engine to finish. Closing a window alone leaves the engine running. For a windowless engine, run the installed executable with `--quit-engine` in its original environment. If shutdown is uncertain, stop here.
2. Keep the previous installer and a private, consistent copy of the complete stopped profile. Its default location is `$XDG_DATA_HOME/Axiom` (normally `~/.local/share/Axiom`), `%LOCALAPPDATA%\Axiom` or `~/Library/Application Support/Axiom`. An absolute `AXIOM_DATA_DIR` selects a separate profile. Keep data and repositories outside the installation directory. Removal preserves these files.
3. Launch the new build and check recorded projects, decisions and pending work before resuming. Migration snapshots are under `backups/v<schema>-<id>/clarifications.sqlite3` in the profile. If migration fails, preserve the original and the failure state. See [operations and recovery](OPERATIONS.md).
4. **Before rollback**, reconcile any external effects since the backup. Stop every engine. Keep the current profile intact and restore the complete pre-update copy separately for the matching older build. Never point an older executable at newer state, combine database files with stale WAL files or retry uncertain work blindly. Without a verified older build and matching state, pause for recovery.

## Reproduce the checks

From a clean source revision with native build prerequisites, Python 3.9+ and an empty `dist/`, run `python3 -B packaging/test_build.py` and `python3 -B packaging/build.py` (use `python` on Windows). Packaging needs dpkg-dev and desktop-file-utils on Ubuntu, Inno Setup 6.3+ on Windows, or the Apple command line tools on macOS. The build uses locked release dependencies. The manual workflow retains results for 14 days. It does not publish releases.

The workflow installs the candidate, launches the installed WebView with isolated offline fixtures, removes it, then upgrades a newly packaged **debug** build of M11 commit `b0837a5` (no previous release installer exists). It checks engine ownership, persisted request IDs, migration of a separate schema 5 fixture, and retention after removal. Linux uses Xvfb. Windows Server 2025 uses software rendering. A hosted check cannot qualify a clean physical Windows 11 installation, actual display scaling or downloaded app trust prompts.

For each required native desktop, record the commit, package hash, OS version, architecture, toolchain, signing result and redacted screenshots. Launch from the menu or Finder in a fresh account with T3 absent. Test English and Italian, Tab and Shift+Tab focus order, Ctrl+K or Command+K, arrow keys, Enter and Escape at 100% and 200% display scaling. Check the compact layout, visible focus, readable labels and missing-tool guidance. Upgrade a stopped synthetic profile, reopen its history, uninstall and verify the profile and checkout remain intact. Record blocked and untested steps separately.
