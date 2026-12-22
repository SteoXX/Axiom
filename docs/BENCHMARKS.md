# Does Axiom reduce manual work?

**Primary outcome** · active human minutes for a correct result, including setup attributed to the task, prompts, approvals, debugging, review and manual repair. Measure elapsed time and provider cost separately. The [M2 Fieldwork pilot](benchmarks/m2/results.md) records one restricted pair. Both candidates passed. Active human time remains unknown.

## Scope of paired trials

Ordinary qualification uses the [current live test policy](TESTING.md#live-qualification-budget). Direct Codex is reserved for a specific diagnostic need explained in advance. Previous paired studies remain historical evidence. The research design below grants no permission to launch agents or repeat those studies.

## Paired design

At M2 collect one pilot pair. At M7 run a multi-module feature and a second independent project with an interruption. At M12 pre-register at least 30 real Axiom trials, each paired with a direct-harness baseline. A starting allocation is 12 scoped features, 6 reported bugs, 4 functional regression searches, 4 new small applications and 4 recovery or integration scenarios.

Use matched clean copies of the same starting revision and identical briefs, fixtures, model availability, budget ceilings, verification scripts and time limits. Alternate which arm goes first. Let the baseline use normal skilled configuration and subagents. Do not copy solutions between arms. Freeze required checks before either run. Keep rejected deliveries in the denominator.

## Recording

Start from [the CSV header](benchmarks/trials.csv). Use one row per arm. Record setup overhead separately, operator interventions, active seconds, elapsed seconds, result, independent acceptance, autonomy, retries, known usage and evidence. Use `unknown` when cost or usage is unavailable. Record a local run ID instead of private thread URLs.

Count an intervention when a person must supply a new decision or correction after the initial brief. A required policy approval counts as human time. Define an autonomous feature success as a correct candidate reached without manual implementation, repair or extra steering after the accepted brief. Report required policy approvals separately. A failed trial receives the predeclared human-time cap for the primary comparison. Publish the raw time too.

## Proposed v1.0 thresholds

| Metric | Target |
| --- | --- |
| Reduction in paired human time | At least 50% |
| Autonomous completion of well-specified features | At least 80% of all preclassified feature trials |
| Independent acceptance | No reduction versus baseline on the matched workload |
| Configured limits respected in the test suite | 100% |
| Duplicate external effects after recovery | 0 observed |
| Lost changes after interruption | 0 observed |
| Mandatory native platforms qualified | 3 |

Compute reduction as 1 minus total capped Axiom active time divided by total capped baseline active time for all matched pairs. If the denominator is zero, report the metric as undefined. Publish per-category counts, medians, outliers, exclusions, uncertainty and elapsed-time tradeoffs. These targets are planning criteria, not statistical guarantees.

Do not release on a failed or missing required gate. Explain failures, link repairs and repeat affected checks. Keep release publication separate from evaluation.

The [M5 Catalog pilot](benchmarks/m5/results.md) compares one cross-repository feature against direct Codex. The [pre-registration](benchmarks/m5/protocol.md) defines the timed pair. Active human time remains unknown.

The [M7C desktop trial](benchmarks/m7c/results.md) compares two projects, including a real engine interruption and a reviewed correction. Scripted delays provide an interaction estimate. Measured human time remains unknown.

## Project analytics

Select **Analytics** in a project. Filter by provider, then inspect one run, expand its usage and open the routing decisions for the original planning revision, task, fix or review. Expand any model for the [recorded inputs and fallback reasons](AGENTS.md#choosing-a-project-policy). The filter selects entire runs involving that provider. A run with no attributed provider is available under **Unattributed**. The report works offline and does not launch a comparison or change a model.

| Observation | Interpretation |
| --- | --- |
| Hands-on time | Enter whole seconds for one run and select Measured for timed work or Estimated for an approximation. Clear and save to restore unknown. Totals keep the two methods separate and count missing runs. |
| Elapsed time | Seconds from the recorded start to the latest observation, or the snapshot time for active work. Waiting is not hands-on time. |
| Operator actions | Distinct accepted run commands with operator attribution. Includes the initial request. An explicit test session has a separate count. Missing coverage makes the selected total unknown. |
| Interventions | Steering includes answering, editing, declining, asking, resolving, revoking, cancelling and requesting a retry. Count plan approvals separately. A zero here can coexist with several permissions. |
| Consents | Execution, review and correction scopes can overlap. A combined authorization counts once as an action. Automatic plan approval and automatic repair batches are separate engine observations. |
| Retries and fixes | Additional granted attempts or repeated review starts on the same schedule revision. Run-level fixes count the first grant of each added correction task. The AI usage table counts all correction starts, including an initial promoted defect and any corrective retries. A retry in that role also counts in the retry column. With partial coverage, a known positive retry count is a lower bound. Without a known retry the count stays unknown. A queued retry alone is not an attempt. |
| Provider usage | Reservations and confirmed turns are different counts. A binding can confirm a turn before the result arrives. Local check-only tasks do not spend a turn. |
| Delivery quality | Count each completed check receipt once. A timeout or signal without a numeric exit code counts as a failure. A pending command without a receipt contributes no result. An independent acceptance verdict remains unknown without separate evidence. |
| Tokens and billing | Current local T3 receipts omit token counts and measured charges. An available route estimate remains separate. Only complete coverage permits a total for a group. |

Under **AI usage**, group by phase, pinned agent revision, feature request or model and effort. Requested, read-back and executed pairs have separate groupings. Select a row to inspect the corresponding runs and expand a launch to check its operation, thread, turn, configuration read-back, execution evidence, bytes and token coverage. **Show all runs** clears the drill-down. When older imports reused a request ID for different intents, the conflicting entry is grouped by its labeled run ID. Its original request ID remains visible in detail. The provider filter determines totals and export. Simulations have separate rows. A journal entry can lack a binding. A recorded reply is the last terminal assistant message. Journal time measures local intent to terminal observation and can include polling delay. The [limits](QUALITY.md#ai-usage-per-run) describe Axiom admission, independent of subscription capacity.

**Export local JSON** saves the selected runs to a new file under the local Axiom data directory. The receipt shows the file location. Version 3 adds an allowlisted list of AI starts per run with UTF-8 bytes, journal seconds, optional provider milliseconds, simulation markers, route evidence and nullable counters. It retains nullable [input attribution](adr/029-run-inputs.md) and uses seconds, tokens, events and millionths of a US dollar. JSON null represents an unavailable quantity. The [export contract](adr/022-analytics.md) omits free text, identifiers, paths and conversations. It includes the provider, model and reasoning level when recorded. It contains no prompts, responses or changes to configuration.
