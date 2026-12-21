# Reproduce a reported bug

A report records a scenario on the original revision of a local repository. Reproduction works offline. A repair needs a separate decision and a local T3 project. See [ADR 023](adr/023-functional.md).

## Collect evidence

1. In **Projects**, register a trusted local Git checkout, the original branch, a foreground regression command and a distinct command for the wider suite. Use a committed regression or a stable external fixture. The command should print a specific assertion line and exit with code 1 only for that failure. Ensure it exits with code 0 when corrected. Use synthetic data. Commands inherit your local permissions. Disposable copies do not sandbox a process.
2. Open **Report a bug** for the selected project. Give the scenario a stable ID. Enter a title, description, steps and inputs, expected and observed behavior, impact, severity and environment. Include optional evidence without secrets. Choose **Save without a test** to record an unconfirmed report without running a command, or select a registered command and choose an assertion below.
3. Choose **Run regression**. The engine pins the original commit and checks a clean detached copy. A matching failure triggers a second execution in another copy. Neither run includes uncommitted source edits. Inspect both exit codes, outputs and the original SHA in the saved results.
4. A missing failure, unexpected output, changed checkout or inconsistent second result leaves the problem unconfirmed. Supply the precise test input, environment and failing assertion before another attempt. For interrupted or uncertain work inspect the original process and saved receipts first. Axiom never retries a lost check on restart.

## Choose the assertion

- For an existing regression test, enter its exact diagnostic line including spaces. After repair the command must exit 0 without that diagnostic.
- To generate a regression test, leave the failure line blank. Choose a command that exits 0 and prints a value. Axiom compares its captured output against the expected result, ignoring one final line ending. The test must fail with exactly the reported observed value twice. The immutable assertion in the plan then requires the expected value on the candidate. A different wrong answer fails even when the command exits 0.

A missing or inconsistent result never creates repair authority. Saved reports stay in the local journal. To add evidence, submit a new observation using the same scenario ID. Only confirmed observations are grouped.

## Approve a focused repair

Open **Prepare a repair** on a confirmed report. Choose one relative file or directory, for example `src/checkout.rs`. Read access covers the repository. Keep the regression outside the write scope. Axiom rejects scopes covering the check executable or explicit script arguments. Verify any indirect inputs such as imported modules or build rules separately. The scope constrains accepted changes and cannot sandbox the provider. The regression and the wider suite must be distinct commands. Verify that the second command really exercises broader behavior.

**Create scoped plan** freezes the project settings, consumes applicable next-run overrides and links the defect to one plan. A duplicate observation reopens that plan, even after restart. The fixed graph never launches a planning agent. Check the original report and scope before creating it. A declined plan keeps its link. A changed registration or base blocks execution. Independent review must be enabled.

In **Plan review**, approve the plan and authorize execution separately. The T3 worker receives the stable defect ID, the original observation and commit, expected and observed behavior, evidence, and regression pass condition. It reports whether each criterion was addressed, unresolved or unverified. The worker check uses the original regression. Worker statements carry no verification authority. The dependent read-only task runs all registered commands on the integrated candidate. Inspect the final diff and check evidence, then authorize **Review only** or **Review and repair**. A stale or failing result cannot qualify the revision for delivery. Publication needs separate permission. See [ADR 030](adr/030-repair-criteria.md) for the frozen criterion and compatibility rules.

## Offline verification

Run `cargo test --locked -p axiom-infrastructure --test planning reported`. The [fixture](../crates/infrastructure/tests/review_tests/graph/inspection/reported.rs) compares a version file against a known good commit with Git. A two-path comparison such as `git diff --no-index` protects both operands because either could be the expected result. It checks a dirty source, exact and mismatched failures, a pass, duplicate requests, restart, stale input, scope limits, failed integration and a reviewed correction. Git, subprocess checks and SQLite are real. Worker edits and independent review responses are scripted. This test makes no live interoperability claim.

## Continue a failed repair

When a fixed local repair passes its worker check but fails integrated verification, inspect the candidate and independent results in Pipeline. [Recovery](journeys.md#inspect-a-failed-integration) can reuse an eligible revision with one explicit decision. Earlier authorizations keep their original one-shot scope. The recovery feature never changes the registered checks or makes an interrupted check count as evidence.
