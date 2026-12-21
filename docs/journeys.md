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

## Repair confirmed defects

Analysis stops at the report. To act, open **Select defects to repair** in Results. Pick up to eight confirmed observations on the current page with the same registration and base. Give the group one narrow, repository-relative write prefix. Choose the impact on shared contracts and stored data. If uncertain, keep manual approval. Axiom rejects changes outside that scope. T3 can have full checkout access and the checks inherit your permissions. Use a trusted project.

- **Prepare plan for approval** creates one linked plan for the selection. Inspect the graph, permissions and criteria before approving and starting it. Use [independent review](QUALITY.md#independent-review-in-canvas) once verification succeeds.
- **Repair and review** explicitly authorizes one worker, deterministic verification and a separate reviewer through T3. The engine requires subscription profiles, independent review, medium or higher severity, positive attempt and repair limits, a declared impact and automatic plan approval under [project policy](QUALITY.md#functional-repair-admission). A change to the selection or write scope clears automatic consent. Choose manual approval for low severity or uncertain impact. This default action grants no second repair. Publication and merge always need separate permission.
- **Repair with recovery** requires the additional checkbox, initially off. Check the original write prefix, repair cycles and attempt limit before selecting it. Change these limits in Settings. Axiom compares the displayed settings with the actual grant. Changing the selection, write scope or impact clears the choice. Use **Revoke** in Pipeline to stop future automatic work. An already admitted operation may finish.

A single worker addresses the group together. The final acceptance section of the worker prompt lists every selected defect by stable ID with its expected and observed behavior and original regression. The original observation, commit and evidence remain linked. Axiom rejects missing, duplicate or oversized criteria before a turn. Every selected assertion runs on the integrated candidate alongside all other registered checks. Axiom and the independent reviewer use those results to assess the candidate. The worker's reported dispositions describe its work. See [ADR 030](adr/030-repair-criteria.md). Include a distinct wider suite. Incompatible selections fail together without retaining a partial grant. Use separate plans for different repositories, revisions or write permissions. A published issue is always a separate user action.

Each defect retains one linked run across rescans and restart, including after a decline. **Open plan** shows the approval decision. **Open run** shows work in progress or the next action. Use Inbox to reconcile an interrupted operation. The verified label identifies the reviewed candidate commit. A later observation keeps the earlier link as history. It cannot inherit verification. Review findings, additional repairs and delivery continue through the existing controls.

See the [offline fixture and known gap](m10-fixture.md) and [desktop captures](DESIGN.md#functional-defects).

## Inspect a failed integration

Open **Inbox** and compare the retained revision, failed criteria, wider controls and remaining limits. In [English](images/m12f1/inbox-en.png) or [Italian](images/m12f1/inbox-it.png), tab to the check summary to expand it or to **View affected run** to inspect the failed task in Pipeline. A worker claim and an independent result can differ. The independent result determines eligibility. Recovery is disabled while offline. **Check worker availability** refreshes server and worker profile diagnostics. It does not submit a repair. Once the worker is eligible, authorize the displayed recovery explicitly. Inspect the original operation if its outcome is unknown. A failed criterion retains its previous attempts even when its latest check is inconclusive or blocked by the environment.

The captures show the native Linux WebView with a synthetic failed run and a simulated T3 service with no qualified worker. The display source is revision `b13736726f4c7d9fff933d9a218a156366c274c5` of Axiom. The capture build used a temporary smoke driver for keyboard and screenshot timing. Enter toggled the checks and diagnostic output in both languages. Tab reached the worker check and Enter refreshed availability. After a successful check, the fixture removed the worker receipt before submission. Opening the affected run in Pipeline and returning to Inbox preserved the rejection and kept authorization disabled. A second failed check retained the diagnostic. Restoring the receipt and checking again enabled authorization. Tab moved to the consent button and then away in both languages. No correction started.

If the original one-shot grant ended, **Authorize recovery** gives a single decision on the displayed run and scope. No new registration is needed. A correction starts from the retained candidate, repeats the original probe and checks every registered command on the new revision. A prior pass that now fails is identified as a regression. The final candidate requires independent review. An expired or revoked recovery, missing evidence or exhausted limit cannot silently continue. See [quality policy](QUALITY.md#recovery-after-failed-integrated-checks).

In **Analytics**, open the run to distinguish automatic repair batches from steering interventions. A contextual decision counts once as an intervention. Automatic corrections do not count as additional operator actions.
