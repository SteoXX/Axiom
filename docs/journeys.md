# Analyze user journeys

Use **Defects → Analyze user journeys** to exercise agreed behavior in a trusted local project. No provider, account or network is needed. Axiom collects evidence and stops at the report. It never starts repairs or opens public issues from an analysis.

## Run an analysis

1. Commit a foreground check for each journey. Have it exercise the real feature with synthetic inputs and compare the result against the intended behavior. Register the commands under **Projects** for a local repository and base branch. Linked repositories cannot run them.
2. In **Defects**, choose the repository and one or more registered checks. Select **Analyze selected**. The background engine runs the checks sequentially, even if the window closes. Pause the engine to block further attempts.
3. Open an observation in **Results**. Compare its steps, impact, severity, expected and observed behavior, environment and evidence. Expand each attempt for the exit status, duration and output. Confirmed observations with the same project, repository and scenario share one defect. Earlier observations retain their own commands, full commit IDs and evidence. Passing controls and unconfirmed observations stay separate.
4. After an interruption, refresh or reopen the project. An absent result can mean a check is still running. Inspect the original process and retained paths before starting another analysis. After an engine restart acknowledge an interrupted attempt only when its child has stopped. Acknowledgment preserves its files and releases the catalog guard. Axiom does not replay a lost check. Admission or infrastructure errors stop the remaining selection.

Each attempt gets a new detached copy of the committed base, a fresh path in `AXIOM_TEST_DB`, its own temporary directory and a separate Cargo target. Uncommitted edits stay in the original checkout. Checks have the user's local permissions. This is **not a sandbox**. Use trusted offline commands only, with no external services, secrets, shared data or background daemons. Store private output only in the profile. A check has a five-minute deadline and a 32 KiB capture limit per output stream.

## Journey contract

Exit **0** with no marker when the assertions pass. For one observed discrepancy, exit **1** and emit one UTF-8 line beginning with `AXIOM_JOURNEY ` followed by a JSON [report](../crates/engine/src/defects.rs). For example:

```text
AXIOM_JOURNEY {"scenario":"cart.multi-unit","title":"Cart total ignores quantity","description":"The saved total differs from the subtotal.","severity":"High","impact":"Incorrect amount due","steps":"Add two units at 125 cents each. Reopen the cart.","expected":"250 cents","observed":"125 cents","environment":"Synthetic SQLite cart","evidence":"units=2, cents=125, total=125"}
```

All ten fields are required nonempty strings. Use `Low`, `Medium`, `High` or `Critical` for severity. Keep the title within 240 UTF-8 bytes and the other prose fields within 4,096 bytes each. Use a stable scenario key of up to 128 ASCII letters, digits, dots, underscores, slashes or hyphens. Keys group case-insensitively. Vary inputs without changing the key for equivalent scenarios. Keep unrelated failures under separate keys.

The [classifier](../crates/engine/src/journeys.rs) requires the same marker line twice at the same revision, including identical synthetic evidence. Leave timestamps and temporary paths out of the marker. Malformed or multiple markers, mismatched attempts, contradictory status, truncated output, timeouts and changes to the checked copy cannot confirm a defect.

## Reproduce the offline example

The [integration test](../crates/background/tests/journeys.rs) creates a Git project with a broken cart calculation. The [journey](../crates/background/tests/fixtures/journey.py) writes fresh SQLite data and derives the expected total from quantity and unit price. One unit passes. Two and three units reveal one defect with different evidence. Another check edits the disposable copy and remains inconclusive. The test reopens the profile and compares the original staged and unstaged changes, untracked data, references and worktrees.

With Git and Python 3 on PATH, run `cargo test --locked -p axiom-background --test journeys`. Run `cargo test --locked -p axiom-engine journeys` for ambiguous and transient evidence. See [ADR 023](adr/023-functional.md) for admission and recovery guarantees.
