# 028 · Authorize one local feature through independent review

**Proposed** · Implements [#86](https://github.com/SteoXX/Axiom/issues/86). Extends [ADR 012](012-plan-review.md), [ADR 016](016-inspection.md) and [ADR 018](018-background.md). Supersedes no earlier decision.

## Context

The [M12B trial](../m12b.md) needed separate execution and repair confirmations after the operator approved a shared-contract plan. There are two separate decisions. The policy determines whether the proposed graph needs human approval. The person operating the trusted checkout determines whether Axiom may run agents and checks there. A plan alone grants no permission to execute.

## Decision

Offer a single optional grant when starting a local feature. Bind it to the request, run, first planning operation, selected registrations, permitted paths, commands, profiles and settings. The permission covers ordinary scheduling with default resources, integrated checks, a fresh independent review, scoped corrections within the existing budgets, affected checks and fresh reviews. It grants no additional provider, paid route, repository, publication, merge or deployment permission.

[Schema 25](../../crates/infrastructure/migrations/0025_automation.sql) records the opt-in with the original planning intent before submitting the first turn. Local IPC version 10 distinguishes this command from plan-only and permits revocation by the unique run ID. The [journal](../../crates/infrastructure/src/automation.rs) compares the original command and active stage inside the transactions that enqueue work, add integration checks, reserve a review or charge a repair. The scheduler requires a live owner as well as a durable receipt. A second window can revoke the grant. Closing all windows leaves the engine in charge.

The [background observer](../../crates/background/src/workflows/standalone.rs) follows only the original operation. A validated, automatically approved first revision may advance. A question, required confirmation, replaced plan, failed check, ambiguous launch, disputed finding, exhausted limit or polling deadline returns control to the operator. Planning and each worker batch have at most 150 polling iterations each. Every review has at most 90. Polls are spaced two seconds apart, plus adapter time. The [review loop](../../crates/background/src/workflows/review.rs) permits at most one initial assessment and one new assessment per permitted repair cycle. The existing journal independently limits each problem and each profile. Zero repair cycles still allows the first independent review.

## Authority by workflow

| Workflow | Assisted | Supervised | Autonomous | Full Autonomous |
| --- | --- | --- | --- | --- |
| Local feature | Approve the plan and major stages | Approve the plan. Use explicit pipeline actions | Opt in for simple plans. Consequential plans stop for approval | Opt in for any policy-approved first plan |
| Reported bug | Reproduce and inspect the fixed plan | Same | Same | Same |
| Confirmed journey defect | Approve manually | Approve manually | An explicit eligible selection may advance through first review unless consequential | The same grant can cover declared consequential impact |
| New software | Approve the roadmap and confirm further batches | Approved roadmap and separate build grant may include automatic advance | Same as Supervised | Same as Supervised |

**Always confirm plans** disables the feature shortcut and prevents automatic defect approval. Reported bugs still require separate approval, execution and review after reproduction. Journey analysis alone never authorizes a repair. Its separate promotion grant ends after initial review. New software requires an explicit empty-directory grant and pauses on unresolved findings. These paths retain their existing permissions. The feature shortcut cannot continue after a question or approval, override missing tools or specify extra resource locks. Use the ordinary pipeline for those cases.

## Consequences and recovery

Revocation, a run or profile pause, an applicable settings, routing or profile edit, and engine restart end automatic progression. A next-run preference does not change existing permission. Unfinished queues pause. Already admitted work may finish. An uncertain outcome retains its original lease or operation. If recording the stop fails, loss of the in-memory owner prevents new automatic worker grants even when the previous receipt still appears active. Restore storage and inspect the original run. Startup expires outstanding grants before recovery or scheduling.

Inspect outstanding operations in Inbox or Pipeline. Reconcile the original thread, checkout and evidence before deciding whether to resume the paused schedule or grant another phase. Resume does not restore automatic review or reset an attempt. A clean review refers only to the assessed revision vector. [ADR 017](017-publication.md) still requires a separate exact destination and revision grant for GitHub publication. No existing permission binds a new feature brief to a future PR or merge.

## Verification

Run the following offline tests. The Linux process fixture uses a scripted local CLI with temporary Git repositories and SQLite. It exercises no account, live model or forge.

- `cargo test --locked -p axiom-engine --test decisions` covers the four modes, stricter confirmation and delivery gates.
- `cargo test --locked -p axiom-infrastructure --lib backup` checks migration and rollback.
- `cargo test --locked -p axiom-infrastructure --test planning automation` covers consequential approval, pause and policy expiry, a failed SQLite stop write, revocation during review and zero cycles.
- `cargo test --locked -p axiom-background --test reattach automation` checks a detached five-turn simulation with a correction and fresh review, a second-window revocation, restart during planning and recovery of lost review and corrective-worker receipts without another start.
