# M10 repair fixture

Run `cargo test --locked -p axiom-infrastructure --test planning reported::promotion` with Git and Python 3 on PATH. The [three offline tests](../crates/infrastructure/tests/review_tests/graph/inspection/reported/promotion.rs) create disposable projects, commit a shipping module and register foreground checks. They use the production SQLite journal, journey classifier, scheduler, Git checkouts, check processes and review gates. The worker edits and independent reviewer responses are scripted. No T3 session or publication is required.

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

The restart exercises a reopened journal with an in-memory provider double. It does not simulate an operating-system crash or establish live provider interoperability. See [the quality policy](QUALITY.md) and [ADR 023](adr/023-functional.md).
