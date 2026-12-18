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
