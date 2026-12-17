# M5 Catalog pilot · 17 December 2026

**Both candidates passed all four criteria.** Axiom reached acceptance first in this pair. Direct Codex took 124.405 s to emit its first agent message, including a reported optional MCP startup delay. This alone exceeds the 112.610 s elapsed difference. The order was fixed, the environments differed and neither run measured human labor. This pilot repeated M2's Axiom-first order, deviating from the [alternation rule](../../BENCHMARKS.md#paired-design). Start the next pair with direct Codex. **No parallel speedup or human-time reduction can be inferred.**

## Matched inputs

The [pre-registration](protocol.md) and [input manifest](freeze.json) preceded both runs. The [stock-filter brief](../../../scripts/m5/BRIEF.md) went to both workflow entry points. Axiom also received M4 graph constraints and derived task prompts from that brief. Codex received the file boundaries and commit instructions directly. The workspace contained matched v1 repositories without remotes. The first commit changed only the Backend contract, before either implementation. Both arms used Ubuntu x64, Git 2.53.0, .NET SDK 11.0.101, synthetic SQLite data, Codex CLI 0.178.0, gpt-6.2-sol medium and subscription access with no paid fallback. Provider-side billing was not independently attested.

The hard pool ceiling was two. Axiom used a dedicated T3 0.1.16 profile with internal delegation disabled. Two workers could run at once. Direct Codex used an ephemeral workspace-write session with one additional agent allowed (`agents.max_threads=1`), at the same model and effort. The control chose to edit both programs itself. The JSON event stream recorded one thread, one turn and no child launches. The direct harness ran an extra internal smoke check that encountered a socket permission error. A second internal check attempt lacks a confirmed exit code in the trace. External acceptance used the same unrestricted local loopback verifier for both candidates.

## Timings and outcomes

Elapsed seconds use a single host monotonic clock per arm. Independent review includes packet preparation, dispatch and observation lag. A driver controlled the real desktop in a virtual X display. See the [Axiom trace](axiom-times.jsonl), [control trace](direct-times.jsonl) and [trial rows](trials.csv).

| Measure | Axiom with T3 | Direct Codex |
| --- | ---: | ---: |
| Setup start to last mandatory check observed | 138.117 s | 246.914 s |
| Setup start to independent acceptance | 179.306 s | 291.916 s |
| Planning setup through observed proposal | 45.480 s | Unknown |
| Submission through observed proposal | 39.959 s | Unknown |
| Proposal to approval / approval to first observed lease | 6.891 / 4.872 s | Unknown |
| A · contract / B · API / C · CLI / D · integration | 22.509 / 41.523 / 52.030 / 5.003 s | Per-task duration unknown |
| Observed worker overlap | 24.365 s | No second worker observed |
| Independent checks A / B / C / D | 57 / 2,336 / 2,251 / 3,804 ms | 58 / 2,051 / 2,191 / 3,489 ms |
| Observed sessions | 1 planner, 3 writers | 1 primary |
| Plan and local command approvals | 2 | 0 |
| Extra operator decisions / manual repairs / extra coding turns | 0 / 0 / 0 | 0 / 0 / 0 |
| Mandatory check retries | 0 | 0 |
| Acceptance, independent source review | 4 of 4, accepted | 4 of 4, accepted |
| Active human time, human setup time and cost | Unknown | Unknown |
| Provider usage | Unknown | 277,870 input tokens including 255,437 cached, 4,686 output including 293 reasoning |

Axiom task intervals cover the first observed active lease through observed success, sampled every 500 ms. D includes preparing both detached copies and the integrated command. Direct check durations include launching the wrapper. Direct returned after 241.103 s. External verification then took about 5.8 s, with overlapping API and client checks. Axiom's independent checks ran as each worker finished and did not overlap in this run.

### Parallel execution and revision identity

The real desktop showed B and C running while D waited. The capture is retained locally with the candidate bundles. For each T3 project the observer verified a unique original thread, the same branch and one user message. [Ten paired active observations](observations.jsonl) span 14:40:00.170–14:40:24.535 UTC. Use the later end of the first pair and earlier beginning of the last pair that both report running with an active run. This samples reported activity. CPU utilization remains unknown. [Axiom's receipt](axiom.json) records each exact base, changed file and check. Both original checkouts stayed clean. All leases were released.

| Arm | Backend contract A | Backend candidate B | Client candidate C |
| --- | --- | --- | --- |
| [Axiom](axiom-checks.json) | `1f0ab2608004aaad6699f465358e680f33fa4ed9` | `f7ad84175f5acb60e2ca34839ff5bab448a42b74` | `29f5f4edfb9c4a2243706e6cbb319293740e9ae0` |
| [Direct](direct-checks.json) | `0e3ef3b09578628653fc996a6701b20c47f1992c` | `2e39f8edc0e9d4c870912b4af65fb3fa82d53650` | `dadb0eeb9ab44a2c3e943aa6aca205f974b9239a` |

For each arm the coordinator checked that A's parent was Backend v1, B's parent was A, and C's parent was Client v1. Axiom gave C a detached Backend copy pinned to A. Both clients stored their own producer's full A in `contract/source.txt`. The two sides and template matched SHA-256 `9fd7595ec88d9efedc86d8476d8107812f18826b780a006addbf15dba2559eef`. The integrated suite checked this source in B's history and exercised the real program pair. The API tests covered default, true, false and invalid values. The client tests checked both exact URLs and rejected a different digest in both modes.

Separate reviewers received the brief, sources, changes and check summaries without the arm label. They accepted both solutions and noted that summaries alone did not prove ancestry or individual runtime assertions. The driver verified ancestry separately. The [Axiom diff](axiom.diff) and [direct diff](direct.diff) apply to fresh [fixture roots](../../../scripts/m5/README.md) with `git apply --unidiff-zero`. They reproduce the changed files. Reproducing original commit identities requires the retained local Git bundles.

### Additional qualification outside the timed pair

The [frozen verifier](https://github.com/SteoXX/Axiom/blob/198c5b51a1c3e677d4b08745d80b6f3e9cc3db61/scripts/m5/fixture.py) matches the [manifest](freeze.json). It checked a v1-to-v2 transition and a nonzero exit with stderr. Ancestry and diagnostic text were also inspected separately. The [current verifier](../../../scripts/m5/fixture.py) rejects hidden index flags and ignored files, requires the original contract-only first child of the synthetic seed, and checks for the specific mismatch diagnostic. Replaying client and integrated checks against clean copies restored from all four Git bundles reproduced the same SHA, digest and pass receipts. Timing excludes this replay.

The [two-project trace](projects.json) uses the same Catalog candidate and the Unrelated v1 seed. Two new T3 planning turns produced read-only M4 plans. The desktop started the [registered commands](../../../scripts/m5/coexist.py) on detached copies. Neither verifier needed a coding agent.

1. With the original desktop on `198c5b5`, Catalog waited for its companion and failed after 37.046 s. Unrelated stayed ready until the entire batch returned, despite a spare slot. It then ran and exited 1. This attempt failed the concurrency criterion.
2. On `6617095`, reopen the same profile and explicitly retry both failed checks with a fresh empty coordination directory at the registered path. The driver now wakes the existing admission loop on a new command. SQLite remains the sole capacity authority. Five observations recorded two active leases, one per project. The APIs used separate SQLite files with distinct seeds and loopback ports 42931 and 35919. Unrelated reported the injected failure at 14:59:15.470 UTC (exit 1, 2,006 ms). Catalog continued and reported both successful journeys at 14:59:17.186 (exit 0, 8,580 ms). The final observation recorded zero leases. SQLite integrity passed and all original checkouts stayed clean. Both tasks ended at attempt two.

### Independent projects, failures and delivery

- The [scheduler regression](../../../crates/infrastructure/tests/review_tests/graph.rs) starts two approved runs with identical task IDs and relative paths in different projects. It injects a failing Git check, reopens SQLite and completes the other original worker. This uses a simulated T3 boundary. [Earlier real multi-project evidence](https://github.com/SteoXX/Axiom/pull/58#issuecomment-7807237413) used a separate fixture on `2454bb5`. There the failing check exited 23 while the second worker continued. [Live restart and same-repository join](https://github.com/SteoXX/Axiom/pull/60#issuecomment-7808944868) are separate from this timed pair.
- The [offline exercise](offline.json) ran real .NET programs with synthetic orchestration. Independent API and client checks overlapped for 2.105 s. Two APIs on distinct loopback ports with different SQLite seeds served concurrently for 56.957 ms. The intentional Unrelated failure preceded the successful Catalog journey. An obsolete source pin was rejected. In a separate fault injection both note commits survived a Git conflict and the new vector passed a fresh check. The limit replay rejected three violations. Exercise actual admission and recovery using the [scheduler tests](../../TESTING.md#scheduled-workers).
- **Backend** and **Client** each have a verified local candidate per arm. For both, publication was withheld and PR number and URL are absent. **Unrelated** had an intentional failing check and no PR. The offline partial-delivery scenario advanced a local Backend ref once, interrupted before acknowledgement and found exactly one effect after two recoveries. Client delivery remained withheld. No cross-repository atomic merge, GitHub delivery, remote execution or non-Linux .NET qualification was attempted.
