# M10 repair fixture

Run `cargo test --locked -p axiom-infrastructure --test planning reported::promotion` with Git and Python 3 on PATH. The [offline promotion tests](../crates/infrastructure/tests/review_tests/graph/inspection/reported/promotion.rs) create disposable projects, commit a shipping module and register foreground checks. They use the production SQLite journal, journey classifier, scheduler, Git checkouts, check processes and review gates. The worker edits and independent reviewer responses are scripted. No T3 session or publication is required.

## Observed coverage

Standard delivery costs 5 credits below 50 and is free from 50 onward. Premium members and pickup orders qualify for free delivery. The initial implementation charges 5 unless the total exceeds 50.

| Case | Expected | Original | Observation |
| --- | --- | --- | --- |
| Standard, 50 credits | 0 | 5 | Confirmed twice, then confirmed again on rescan |
| Premium, 20 credits | 0 | 5 | Confirmed twice, then confirmed again after restart |
| Standard, 49 credits | 5 | 5 | Passing control |
| Malformed report for 50 credits | Complete failure evidence | Empty JSON object | Inconclusive, no defect or write permission |
| Pickup, 10 credits | 0 | 5 | Missed by design. A separate reference check demonstrates the defect outside the scan |

The recovery test found **2 of 3 seeded defects**. Six saved observations contain ten check receipts. Four confirmed observations represent two distinct defects, one observation passed and one was invalid. The two rescans add no new defect. These counts describe the synthetic cases only. Pickup remains a known gap after the scoped repair.

## Repair evidence

- **Automatic approval and recovery.** Both current observations share one plan with write access to `src/shipping.py`. The test closes SQLite after the worker starts, reopens it and inspects the original operation. A rescan and a duplicate selection cannot launch a second repair. One worker and one independent reviewer start. All five registered checks pass on the same candidate SHA, including the 51-credit suite case. The review cites passing checks for both criteria and the diff contains only the shipping module.
- **Selected repair and failed integration.** Supervised mode requires approval. Selecting only the threshold leaves the premium defect unlinked. The candidate grants free shipping at exactly 50 but starts charging standard orders at 51. The original regression passes. The wider suite fails and blocks review and delivery.
- **Scope and policy.** A worker that also removes the check script receives no verification evidence. The source script survives. Automatic promotion rejects zero attempts, zero repair cycles, disabled independent review, unsafe paths and an unconfirmed observation. A stale selection rolls back the entire batch.

A queued worker also loses its automatic grant when project repair cycles drop to zero, even if the previous value is restored.

The restart exercises a reopened journal with an in-memory provider double. It does not simulate an operating-system crash or establish live provider interoperability. See [the quality policy](QUALITY.md) and [ADR 023](adr/023-functional.md).

## Integrated Linux qualification

On 2026-12-19 the planner used the Axiom schedule harness at `aabd6e65dc0e4a968b3850b152f35886351779a9`. The desktop background engine used the reviewed fixes at `82db4d93db288af66fcf2df3e61799b35b7c93a9`. This was a separate synthetic shipping checkout with just the inclusive 50-credit boundary defect. The read-only planning request described the agreed journeys without a list of defects or a solution. It produced one task. The deterministic analysis and promotion used the desktop engine's typed local commands. Fixed repairs require no extra planning turn.

On original commit `17517f9c628819758bd97f186b42f0f2e6664a17`, the boundary and saved-basket journeys each reproduced the same error twice. The 49-credit control passed. One of one seeded defects was confirmed, with one duplicate, zero missed and zero false positives. Automated discovery here measures the coverage of registered checks. It does not measure a model's ability to invent new journeys.

The worker changed one line in `src/shipping.py`. The saved-basket regression passed on the worker commit. All four integrated commands (boundary, saved basket, smaller basket and full suite) exited 0 on `8f63c3ee37ad259dcb05bb11fbbaae379849eb12`. An independent review of that exact candidate reported zero findings. One repair succeeded. The original checkout remained clean at its initial revision. SQLite integrity passed. Reopening the profile with T3 offline displayed the verified revision. No delivery operation was performed.

| T3 Code 0.1.16 role | Requested and observed model | Requested and observed reasoning | Completed turns | Token usage |
| --- | --- | --- | ---: | --- |
| Planning | gpt-6.2-sol | medium | 1 | Unknown |
| Implementation of the fix | gpt-6.1-terra | high | 1 | Unknown |
| Independent review | gpt-6.1-terra | high | 1 | Unknown |
| Discovery, retries and continuations | No model launched | N/A | 0 | N/A |

The [M10 guard](TESTING.md#live-qualification-budget) reserved 3 of 5 turns. Each thread reported one completed run. Selection was checked with the read-only T3 configuration and thread receipt. The account used a ChatGPT subscription. No paid API was authorized. The T3 receipts did not report token counts or a monetary amount. No private chat, account, profile or machine path is included.
