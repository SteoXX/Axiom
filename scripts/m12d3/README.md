# M12D.3 offline recovery fixtures

The historical qualification did not grant further starts. Do not initialize a replacement ledger. The [four-start gate](qualify_t3.py) follows the [earlier isolation procedure](../m12d2/README.md) with its own `AXIOM_M12D3_` variables and `axiom-m12d3-v1` header. The shared lock counts uncertain starts, reserves a review after each write and requires room for a worker and review before planning. Run `python3 -B scripts/m12d3/test_qualify_t3.py` offline.

## Registered foreground checks

Stage [verify.py](verify.py), [cases.py](cases.py), the [M12D.2 binding](../m12d2/binding.py), [acceptance.py](../m12d/acceptance.py) and [desktop_alpha.py](../m7/desktop_alpha.py) together outside the worker repository. Use a disposable Ubuntu profile with the [desktop prerequisites](../../docs/TESTING.md), Node.js, Python 3 with PyGObject, GTK 3 and AT-SPI, Xvfb, xauth, xdotool and dbus-run-session. Supply offline Cargo and a private absolute target directory. The optional sibling `dependencies` folder is a trusted dependency-only Cargo target. Remove all workspace packages from it first. Each invocation gets its own copy and rebuilds the application.

Register these commands with an absolute path to the driver in place of `DRIVER`.

```sh
python3 -B DRIVER/verify.py syntax
python3 -B DRIVER/verify.py running
python3 -B DRIVER/verify.py typing
python3 -B DRIVER/verify.py suite
```

Analyze the first three as [journeys](../../docs/journeys.md). The last command is a separate wider suite. Checks report an M10 failure only for the specific discrepancy they measure. A broken positive control, an unknown syntax error or a launcher failure cannot confirm the selected symptom. The running fixture recovers a waiting-only project, a running-only project and a mixed project. It changes one synthetic proposal into a pending question before the first application launch. It seeds no permissions, reviews or successful operations. The typing check sends real X11 keyboard events and uses the project name as a control.

Run the frozen [full matrix and key-delay probe](../m12d2/README.md#desktop-binding) separately on the exact candidate. Keep the fixture databases, provider material, working paths and local receipts private.

## Second registration

After the first repair, retain the original commands and add `python3 -B DRIVER/verify.py reset`. On the new revision analyze `running` and `reset`. The latter runs the native smoke separately and reports only the observed Projects reset failure. The first grant did not cover this new finding. The second selection needs its own confirmation, scope and authorization under the same ledger.

## Third registration

The second repair restored reset and passed the original activity fixture. Keyboard input regressed and review identified a distinct standalone clarification case. Preserve the earlier checks and add `python3 -B DRIVER/verify.py clarification`. Compare a provider turn in Asking with a clarification in Waiting, each in a separate synthetic desktop profile with a matching project binding and no service. The command confirms a defect only after the positive control passes. Analyze clarification and typing at this revision. The typing report also includes the independent review requirements and the strict Clippy failure. No check receives an AI credential.

Use [after_reset.py](after_reset.py) alongside the external binding on a fresh copy of the same five-project fixture. Pass the fixture directory and the candidate desktop binary, in that order. This adds three 12 ms keyboard trials after clearing an archived search. It compares actual rows, selection, draft, database dump and saved selection.
