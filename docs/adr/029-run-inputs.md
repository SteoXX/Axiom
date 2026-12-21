# 029 · Attribute run controls at acceptance

**Proposed** · Extends [ADR 022](022-analytics.md) for [#86](https://github.com/SteoXX/Axiom/issues/86). No prior decision is superseded.

## Context

[M12B](../m12b.md) recorded one approval, zero interventions and a fix. Those counts described plan steering and granted work. A person or a desktop script still had to authorize execution and repair. Neither a worker receipt nor a check tells us who made that decision.

## Decision

[Schema 26](../../crates/infrastructure/migrations/0026_interactions.sql) associates a command ID with one run, action and source. An accepted mutation records this inside the same transaction. Reads and failed writes add nothing. Appending several observations for one command cannot add actions or rebind it to another run. A separate engine receipt counts each automatic repair batch when charged. Count distinct automatically accepted plan revisions. Never infer a retry from the fact that a repair occurred.

[Schema 27](../../crates/infrastructure/migrations/0027_review_retries.sql) distinguishes explicit review retries on the same candidate after a proven unsent start. Earlier prototype profiles with no retry marker retain their original receipts and unknown attribution. Profiles that already have the marker keep its values.

Version 2 of the local export adds a nullable [inputs object](../../crates/engine/src/analytics/inputs.rs). Count operator actions once even when they cover several permissions. Interventions count steering, separately from required plan approvals. A manual retry request and a granted retry can occur at different times. No engine path currently issues a new automatic retry on an uncertain start. Automatic review after a fix belongs to the repair sequence. The automatic decision count here covers plan approvals only.

Start a separate disposable engine with `AXIOM_TEST_AUTOMATION=1` for scripted use. The WebView smoke marker also selects test attribution. Attribution is fixed by the engine environment. Never share that profile with interactive sessions. An unmarked script cannot be distinguished from an operator. This marker grants no permissions and the table contains no prompts, links, commands, account information or keystrokes.

## Consequences

The [projection](../../crates/infrastructure/src/analytics/inputs.rs) requires an original request or repair-plan receipt. An older run with a new action still lacks full coverage. Its new fields and any incomplete selection total stay unknown. Existing top-level intervention and approval fields retain the historical transition counts for uncovered rows. For covered rows they exclude test and engine activity. Use the nested fields for comparisons. This is run-level coverage of catalog features and defect repairs. Setup, drafts, local journey probes, separate product roadmap decisions, legacy tools and answers entered directly into T3 are outside this measure.

Optional timing was evaluated. A focused window can contain several simultaneous runs and can stay open while a person is away. Adding those intervals to measured time would give misleading results. Retain explicit timed or estimated seconds and missing values. A future opt-in timer should require a selected run, pause on blur or inactivity, keep only elapsed intervals and avoid collecting text, key values or activity outside Axiom. No background tracking is enabled.

## Verification

Run the engine analytics tests, the [SQLite attribution tests](../../crates/infrastructure/tests/review_tests/analytics.rs) and the [detached process fixture](../../crates/background/tests/reattach/automation.rs). Check stale writes, mixed history, redaction and a single test action spanning five simulated starts and one automatic repair.
