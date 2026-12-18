# Axiom desktop alpha

The Linux acceptance fixture builds a real SQLite journal and creates temporary Git worktrees. It seeds a date filter plan with two parallel branches and one join, a waiting question about field layout, and a separate scheduled run with check evidence and an interrupted worker. Provider observations and project content are synthetic. The scenario runs with the T3 executable absent.


## Screenshots

Axiom `31c6aba8c1ccc34001300dd1e416515c872a7d5c` running on Ubuntu 26.04 x64 with GTK 3.24.52 and WebKitGTK 2.52.6. Images show the native window's client area under Xvfb.

![Pipeline with a vertical fork and join and the selected task inspector on the right](pipeline-en-1920x1080.png)

![Inbox with one waiting task and two date-field layout previews](inbox-en-1920x1080.png)

| Window | What to look for |
| --- | --- |
| [1440 × 900 · English](pipeline-en-1440x900.png) | The same selected task after reopening the window. |
| [1440 × 900 · Scheduled run](evidence-en-1440x900.png) | A verified predecessor, an unknown worker outcome and an unavailable worker profile. The inspector shows the requested model and unknown observed cost. |
| [1280 × 720 · Italian](pipeline-it-1280x720.png) | The fork and join remain visible with the inspector alongside. The app translates controls and status labels. Project text is saved in its supplied language. |
| [740 × 900 · English](pipeline-en-740x900.png) | The compact task list names both prerequisites of the final task. |
| [1440 × 900 · Italian at 200%](pipeline-it-200-percent.png) | Scroll to the bottom of the compact list to read the join. |
| [1440 × 900 · Inspector at 200%](inspector-it-200-percent.png) | The inspector follows the list and the waiting decision action shows keyboard focus. |

## Recover an interrupted worker

At `ef272e0352e1c30a207a4b980f48ccb243d0b8b7` the same fixture also surfaces the interrupted backend worker. The original task question and the unconfirmed worker appear once each. **Check original status** looks up the recorded operation. The missing provider leaves the worker unresolved and its lease occupied. This is the Inbox state to expect when reproducing the current walkthrough.

![Inbox showing the interrupted backend worker and the independent date field question](recovery-en-1920x1080.png)

## Results

| Check | Result |
| --- | --- |
| Fork and join | Pass. Native keyboard navigation reached all four tasks. The graph placed both branches on one row, and the compact list named both dependencies. |
| Task selection | Pass. The selected task showed its local target, model or requested profile, unknown observed cost and available controls. The scheduled fixture retained its passing check and disabled reconciliation while T3 was absent. |
| Reconnect and reopen | Pass. The test stopped the engine and verified a different process acquired the profile lock after keyboard reconnect. The selected task was retained and Inbox contained one matching question after refresh and reconnect. The selected option and typed draft survived the outage, with Save disabled until reconnection. Reopening the window preserved the task selection. |
| Recovery | Pass. After the original status check, refresh and engine restart, the unresolved worker and the question each appeared exactly once. |
| Locale and scale | Pass. English, Italian, compact widths and GTK 200% scale ran with reduced motion requested. WebKitGTK reported that preference in a separate probe. |

The run covers Linux and simulated provider observations. Windows, macOS, live T3 and screen-reader speech remain untested here.

## Reproduce

On Linux, build Axiom using the [desktop prerequisites](../../TESTING.md#prerequisites). The native walkthrough uses Xvfb, xauth, xdotool, D-Bus, the AT-SPI registry and Python 3 with PyGObject, GTK 3 and AT-SPI introspection. Ubuntu packages include `xvfb`, `xauth`, `xdotool`, `dbus-daemon`, `at-spi2-core`, `python3-gi`, `gir1.2-gtk-3.0` and `gir1.2-atspi-2.0`.

Run from the repository root. Keep the fixture directory available throughout the walkthrough because its repository and verification paths are absolute.

```sh
cargo build --locked -p axiom-desktop
scratch="$(mktemp -d)"
mkdir -m 700 "$scratch/runtime" "$scratch/profile" "$scratch/config" "$scratch/data"
AXIOM_ALPHA_FIXTURE="$scratch/profile" \
  cargo test --locked -p axiom-infrastructure --test planning \
  seed_desktop_alpha -- --ignored --nocapture
XDG_RUNTIME_DIR="$scratch/runtime" XDG_CONFIG_HOME="$scratch/config" \
  XDG_DATA_HOME="$scratch/data" GDK_BACKEND=x11 NO_AT_BRIDGE=0 \
  xvfb-run -a -s '-screen 0 2560x1600x24 -nolisten tcp' \
  dbus-run-session -- /usr/bin/python3 scripts/m7/desktop_alpha.py \
  "${CARGO_TARGET_DIR:-target}/debug/axiom-desktop" "$scratch/profile"
```

Append `--images "$scratch/images"` to save PNGs of the native WebView at the verified window sizes. The test copies the fixture profile before launching Axiom. It uses AT-SPI to inspect the rendered controls and xdotool for native Tab, arrow and activation keys. It requests reduced motion from GTK for every window and opens the high-scale example at `GDK_SCALE=2`.
