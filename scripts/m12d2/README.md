# M12D.2 qualification

The [M12D.2 record](../../docs/m12d2.md) describes one separately authorized exercise. This is historical tooling. It grants no further live starts. Never reset a ledger or resume the previous trial.

- Run `python3 -B scripts/m12d2/test_qualify_t3.py` offline. The fake launcher charges a lost receipt. Eight competing writes get three more slots, the last slot permits review only and a sixth start fails. M12D and M12B headers are rejected. The [shared ledger](../m8/qualify_t3.py) checks room for the remaining mandatory roles while holding the same exclusive lock that protects the append and sync.
- The [guard](qualify_t3.py) uses the [M12D procedure](../m12d/README.md#guard-and-registered-check) with the distinct prefix `AXIOM_M12D2_` for HOME, CODEX, T3 and LEDGER. The header is `axiom-m12d2-v1`. The catalog, worker receipt, dedicated home, native CLI, login and private SQLite scratch checks precede dispatch. Keep the launcher and its policy outside writable source. Preserve receipts locally.
- The [registered check](verify.py) runs offline with private short paths for all temporary variables including SQLite. Use `python3 -B` with its absolute path. Time the entire suite from an empty target under the service restrictions before granting a request. Validate the package and filesystem separately. A version check alone cannot establish that tools execute.
- Use only the [frozen inputs and oracle](https://github.com/SteoXX/Axiom/tree/bf05290cfdd472047d212a7890909afcca544ca7/scripts/m12d) outside the target. Reproduce the [fixture](../m12d/README.md) with the installed baseline. Copy the stopped synthetic database and selection into a fresh offline profile for the candidate. Keep both displays separate from the factory.

## Desktop binding

On Linux stage [binding.py](binding.py), the [GTK driver](../m7/desktop_alpha.py) and the frozen [acceptance.py](../m12d/acceptance.py) together outside the worker repository. In an isolated HOME and XDG environment with an English startup locale, create `$CASE/config`, `$CASE/images` and `$CASE/profile`. Place the stopped synthetic database and selection in `$CASE/profile`. Point `$CANDIDATE` at the desktop built from the pinned candidate.

```sh
AXIOM_TEST_AUTOMATION=1 GDK_BACKEND=x11 NO_AT_BRIDGE=0 LANGUAGE=en \
  xvfb-run -a -s '-screen 0 1920x1080x24 -nolisten tcp' dbus-run-session -- \
  python3 -B "$DRIVER/binding.py" "$CASE" "$CANDIDATE"
```

The driver chooses the fixture project before the checks, sends exact text through keyboard paste, uses arrow keys for the status control and tests Tab, Shift+Tab and Enter. Inspect the focus and layout captures too. Keep all profiles disposable. The GTK driver directs the offline app to a missing T3 path. This check is separate from the repository's native WebView smoke and does not replace it.

For the separate input stress probe, use a fresh copy of the same fixture and substitute [keys_probe.py](keys_probe.py) as the entry point alongside the binding. Compare the search value with the unsaved project name at each synthetic key delay. Treat the results as timing-sensitive observations.
