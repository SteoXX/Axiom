# Axiom desktop alpha

The Linux acceptance fixture builds a real SQLite journal and creates temporary Git worktrees. It seeds a date filter plan with two parallel branches and one join, a waiting question about field layout, and a separate scheduled run with check evidence and an interrupted worker. Provider observations and project content are synthetic. The scenario runs with the T3 executable absent.

## Reproduce

On Linux, build Axiom using the [desktop prerequisites](../../TESTING.md#prerequisites). The native walkthrough uses Xvfb, xauth, xdotool, D-Bus, the AT-SPI registry and Python 3 with PyGObject, GTK 3 and AT-SPI introspection. Ubuntu packages include `xvfb`, `xauth`, `xdotool`, `dbus-daemon`, `at-spi2-core`, `python3-gi`, `gir1.2-gtk-3.0` and `gir1.2-atspi-2.0`.

Run from the repository root. Keep the fixture directory available throughout the walkthrough because its repository and verification paths are absolute.

```sh
cargo build --locked -p axiom-desktop
scratch="$(mktemp -d)"
mkdir -m 700 "$scratch/runtime" "$scratch/profile"
AXIOM_ALPHA_FIXTURE="$scratch/profile" \
  cargo test --locked -p axiom-infrastructure --test planning \
  seed_desktop_alpha -- --ignored --nocapture
XDG_RUNTIME_DIR="$scratch/runtime" GDK_BACKEND=x11 NO_AT_BRIDGE=0 \
  xvfb-run -a -s '-screen 0 2560x1600x24 -nolisten tcp' \
  dbus-run-session -- /usr/bin/python3 scripts/m7/desktop_alpha.py \
  "${CARGO_TARGET_DIR:-target}/debug/axiom-desktop" "$scratch/profile"
```

Append `--images "$scratch/images"` to save PNGs of the native WebView at the verified window sizes. The test copies the fixture profile before launching Axiom. It uses AT-SPI to inspect the rendered controls and xdotool for native Tab, arrow and activation keys. It requests reduced motion from GTK for every window and opens the high-scale example at `GDK_SCALE=2`.
