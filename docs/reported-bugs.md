# Reproduce a reported bug

A report binds an assertion to a local repository and a registered regression command. Reproduction works offline. A repair needs a separate decision and a local T3 project. See [ADR 023](adr/023-functional.md).

## Collect evidence

1. In **Projects**, register a trusted local Git checkout, the original branch, a foreground regression command and a distinct command for the wider suite. Use a committed regression or a stable external fixture. The command should print a specific assertion line and exit with code 1 only for that failure. Ensure it exits with code 0 when corrected. Use synthetic data. Commands inherit your local permissions. Disposable copies do not sandbox a process.
2. Open **Report a bug** for the selected project. Give the scenario a stable ID. Enter a title, description, steps and inputs, expected and observed behavior, impact, severity and environment. Include optional evidence without secrets. Select the regression and copy the exact diagnostic line, including spaces. If it is unavailable, obtain the failing input and assertion output first.
3. Choose **Run regression**. The engine pins the original commit and checks a clean detached copy. A matching failure triggers a second execution in another copy. Neither run includes uncommitted source edits. Inspect both exit codes, outputs and the original SHA in the saved results.
4. A pass, different line, changed checkout or inconsistent second result leaves the problem unconfirmed. Supply the precise test input, environment and failing assertion before another attempt. For interrupted or uncertain work inspect the original process and saved receipts first. Axiom never retries a lost check on restart.

## Approve a focused repair

Open **Prepare a repair** on a confirmed report. Choose one relative file or directory, for example `src/checkout.rs`. Read access covers the repository. Keep the regression outside the write scope. The scope constrains accepted changes and cannot sandbox the provider. The regression and the wider suite must be distinct commands. Verify that the second command really exercises broader behavior.

**Create scoped plan** freezes the project settings, consumes applicable next-run overrides and links the defect to one plan. A duplicate observation reopens that plan, even after restart. The fixed graph never launches a planning agent. Check the original report and scope before creating it. A declined plan keeps its link. A changed registration or base blocks execution. Independent review must be enabled.

In **Plan review**, approve the plan and authorize execution separately. The worker receives the reported behavior, environment, steps and impact through T3. The worker check uses the original regression. The dependent read-only task runs all registered commands on the integrated candidate. Inspect the final diff and check evidence, then authorize **Review only** or **Review and repair**. A stale or failing result cannot qualify the revision for delivery. Publication needs separate permission.

## Offline verification

Run `cargo test --locked -p axiom-infrastructure --test planning reported`. The [fixture](../crates/infrastructure/tests/review_tests/graph/inspection/reported.rs) compares a version file against an expected value with Git. It checks a dirty source, exact and mismatched failures, a pass, duplicate requests, restart, stale input, scope limits, failed integration and a reviewed correction. Git, subprocess checks and SQLite are real. Worker edits and independent review responses are scripted. This test makes no live interoperability claim.
