# Automation and quality policy

Expose every setting below in **Settings → Automation & Quality**. Show inherited values, overrides, validation errors and a reset action. Support project and run overrides under [settings precedence](DOMAIN.md). Configuration is part of the product contract.

## Approved defaults

| Setting | Default | Enforcement |
| --- | --- | --- |
| Review and fix cycles | 3 | Per candidate lineage within a run |
| Concurrent agents per project | 3 | Shared by all runs of that project |
| Concurrent agents globally | 5 | Across all projects on the controlling engine |
| Consecutive attempts on the same problem | 2 | Per stable problem identity |
| Independent review of important changes | On | Separate session and scoped review context |
| Automatic cosmetic fixes | Off | Cosmetic suggestions do not block |
| Automatic merge | Configurable per project | Off on a new project until opted in |

## Initial secondary settings

Default delegation depth is two. Confirm complex plans in Autonomous mode. Allow PR creation only for authorized destinations. Paid fallback is off. Retain worktrees containing failed or uncertain work. Wait for a reported quota reset or ask when timing is unknown. A team may tighten any of these choices.

Validate positive concurrency values. A zero retry or repair budget means no automatic retry or repair. Never interpret zero as unlimited. The lower applicable limit wins. Persist counters across process restarts and agent changes.

## AI usage per run

Use the User, Project or Next run layer for [AI limits](adr/034-turn-usage.md). Empty fields inherit. A hard ceiling applies across projects. Optional numeric controls default to unset and accept 0 through 65,534. Storage reserves 65,535 for an unconfigured AI control. A lower start, size or time cap can prevent a new dispatch on a frozen run. Removing the cap later does not silently reopen that run. Existing attempts, cycles, per-agent budgets, grants and concurrency still apply.

| Control | Effect |
| --- | --- |
| AI starts | Count each original reservation, including ambiguous launches. An imported confirmed turn without a reservation uses one slot and remains marked as binding-only. Inspection and deterministic checks spend no additional slot. A confirmed turn is a separate observation. |
| Planning, implementation, correction, review, clarification | Each has its own cap. The second clarification on a thread spends another start. A promoted defect starts in the correction role. Subsequent corrections also obey the existing consecutive attempts and cycle stops. |
| Independent review | Leave at least one total slot and one review slot before admitting other work when review is required. Publication requires review if either frozen or current policy demands it. A Next run override alone cannot waive that gate. Once a voluntary review starts, a correction must leave room for a fresh review. |
| Start window | Whole minutes since run creation, including waiting and restart. Expiry prevents new dispatches. Running turns may continue. |
| Prompt size | KiB per complete Axiom message, including the envelope. Zero prevents dispatch. The exact check before sending remains necessary when checkout paths become known. Never shorten a mandatory criterion, diagnostic record or review diff to pass a limit. |
| Token alert | Thousands of input plus output tokens, checked after observation. A measured subtotal can trip the alert, even at zero. Missing coverage leaves the total unknown. The alert never authorizes or blocks work. |
| Require token accounting | Off by default. When enabled the qualified T3 CLI cannot satisfy the requirement and new AI starts are blocked. No strict token ceiling, counter-based cancellation or subscription balance is available. |

The [project report](BENCHMARKS.md#project-analytics) shows remaining reservations under each configured limit. A positive role balance alone does not grant another turn.

## Finding and repair semantics

| Severity | Default handling |
| --- | --- |
| Critical | Block delivery and surface impact immediately |
| High | Require verified resolution |
| Medium | Repair confirmed, in-scope defects. Explain disputed cases |
| Low | Report without blocking unless tied to an unmet criterion |
| Suggestion | Optional improvement |
| Cosmetic | Informational by default |

An unmet required criterion still blocks regardless of a finding label. Treat public contracts, stored data changes, cross-module behavior and changes to execution permissions as important by default. Allow projects to define additional paths and triggers.

A reviewer receives the brief, candidate diff and check results in a separate session. A finding records severity, affected behavior, evidence, stable identity, owner and disposition. Group repeats by behavior, affected area and reproduction rather than wording or line number. A new commit alone does not reset counters.

One repair cycle starts when a reviewed candidate or an eligible [failed integration](#recovery-after-failed-integrated-checks) is sent for changes and ends with verification of the resulting candidate. The initial review is free of repair cycles. Multiple findings handled together use one cycle. If one problem persists after two consecutive attempts, stop auto-repair for that problem even if a third overall cycle remains. An unresolved blocker produces one decision. Ignore cosmetic churn and avoid requiring multiple empty reviews.

## Delivery predicate

For the selected revision, verify every required criterion, passing mandatory checks, current independent review where required, resolved blocking findings, known operation outcomes and destination permission. Confirm the head just before publication or merge. Changes invalidate stale evidence. Respect repository checks and branch rules.

Full Autonomous plus a project opt-in may merge an eligible PR. Other modes require a human merge decision. Opening a PR, merging, publishing a release and deploying are distinct operations. A lost response must be reconciled against the original destination.

## Using and checking the policy

Select a project in Canvas and open **Settings**. **User** applies across this profile. **Project** changes one project. **Next run** applies once, at the first saved intent for a new run. Use **Hard ceilings** to cap numeric settings for the profile. Type a value or choose **On** or **Off**, check the preview and save. Blank values inherit. Each selector shows the inherited preference even when a next-run override wins. A warning identifies any cap on the edited layer separately from the next-run preview. To reset a layer select **Clear overrides**, then **Save**. This leaves the other layers and the settings recorded for earlier runs intact.

The [default view](images/m6-quality-en.png) and [Italian preview](images/m6-quality-it.png) show Linux WebKitGTK with a synthetic project and no provider. To reproduce the preview, tab to **Settings**, press Enter, switch the language and set project concurrency to eight with zero cycles and attempts. Expect five effective agents, an explanation of the global cap and two separate notices. Zero concurrency or a number above 65535 prevents saving. Enabling automatic merge for the user or next run alone leaves it off without project consent.

The offline [desktop smoke check](../apps/desktop/src/smoke.js) exercises all layers. Run `cargo test --locked -p axiom-infrastructure --lib quality` and `cargo test --locked -p axiom-infrastructure --test planning review_tests::quality` for migration, competing writers, grouped repairs, restart, live tightening and duplicate answers. A failed scheduled task consumes one attempt, including the first authorized launch. A zero attempt limit permits that launch and no retry. A reviewed repair starts its own count at zero. An unresolved problem keeps its count if another batch omits it. Only verified resolution ends a streak. An exhausted budget creates a durable stop in [Inbox](adr/015-quality.md). Use **View affected run** to inspect the original project and task, even from **All projects**. **Stop here** and **Handle manually** record the operator's choice. Neither grants another attempt or marks the work verified.

The pipeline shows the attempt limit instead of a retry action for an exhausted writer or standalone check. This read-only preview includes recorded stops even after an Inbox answer. The engine rechecks the budget when a retry is submitted.

## Independent review in Canvas

Open a completed local run and choose **Plan review**. **Review only** requests one independent assessment. **Review and repair** also authorizes scoped fixes and follow-up checks within the displayed limits. Changes to live limits, interruptions and polling deadlines end that automatic sequence. Use **Check original review** to reconcile an outstanding turn. Open **Review evidence** to compare commands, criteria, revision IDs and outcomes. Expand an individual finding for its impact, citation, owner and attempt count.

A new T3 Codex session with the run’s frozen reviewer selection receives the specification, approved plan, conventions, final patch, commit IDs, scoped test results and previous findings. The [review contract](adr/016-inspection.md) requires structured decisions backed by evidence. File, behavior category and acceptance scenario within a repository determine the repair unit. Wording, line numbers and commit IDs do not change it. Repeated confirmed observations retain the highest severity. Informational observations stay separate from confirmed defects even when they share a repair unit. A repeated cosmetic note cannot clear a blocker or invalidate a verified fix. When the related criterion is met, a cosmetic note enters the repair brief only with explicit opt-in. If it persists after the blocker is fixed, the shared attempt count still limits those optional repairs. A disputed observation shares the repair count but keeps its own decision. Dismissing it cannot clear a confirmed defect. This conservative grouping can combine independent defects with the same classification in one file.

Inspect disputed items in **Inbox**. Confirm a defect or dismiss an unsupported observation. A missing required outcome cannot be dismissed. Once decisions are complete, **Repair and recheck** authorizes one batch. The first review costs no repair cycle. One verified resolution suffices. A failed correction retains its branch and requires manual attention. Review and test results are separate from delivery authority.

When a problem reaches its attempt limit, the reviewer records its decision immediately. Other eligible findings can still share a remaining cycle. Each attempt decision groups keys with equal usage, so resolving part of a group preserves the remaining count. An unsuccessful final correction records the stop even when no further review can run. Raising a limit cannot revive a stopped key. If a stopped cosmetic observation later becomes a confirmed blocker, Inbox shows one decision at the original attempt count. An existing answer remains in effect. Older snapshots without a recorded cosmetic ceiling show the spent count as the effective stop. A temporary policy change also expires automatic consent, even if the previous values are restored. An outstanding turn can still be inspected.

## Publishing a reviewed run

In **Plan review**, choose **Preview locally**. Compare the verified commit and base with the last recorded delivery for each repository. Confirm the GitHub destination, title and the displayed authorization before selecting **Publish**. The first push can start CI. **Refresh from GitHub** reads the original destination and reconciles any pending action. If CI passes and the PR is still missing, authorize publication again. Axiom reuses the same branch and PR.

The default leaves the merge to a person. Review the reason shown next to the recorded delivery. An unresolved action, failed or unavailable checks, a draft, changed evidence or incompatible rules stop automatic progress. Each repository has its own outcome. See [the publication decision](adr/017-publication.md) for merge restrictions and recovery.

Choose **Run missing checks** before delivery to fill gaps in the integrated test results without launching a reviewer. The worker pool runs only the missing registered commands for this request. A new preview shows whether independent review is still required. Running checks cannot clear a previous failed or disputed review. If the branch and PR still show a prior head, refreshing the delivery keeps that evidence historical until an authorized update succeeds.

## Functional repair admission

[Defect promotion](journeys.md#repair-confirmed-defects) defaults to a one-shot grant on an explicit list of saved observations. Recheck both original receipts, stable identity, registration, base and evidence freshness before committing the plan and all its links together. Refuse superseded, duplicate, low-confidence or incompatible selections. A later unresolved check for the same journey or report blocks use of the older result. Protect registered commands and test scripts from the proposed write scope. Indirect test dependencies still require human inspection.

One scoped writer lets overlapping fixes share the same checkout and candidate. The existing scheduler serializes conflicting work across runs. Its read-only verifier checks every selected assertion and the complete registered suite. A positive command exit, incomplete assertion, changed copy or incorrect value stops the candidate. A reviewer must be independent of the worker. A profile change, invalid grant or incomplete result cannot grant a fallback.

Automatic repair requires at least Medium severity and an explicit impact declaration. Apply the [autonomy policy](PRODUCT.md#autonomy) to the declared impact. Assisted and Supervised projects require approval. Autonomous requires approval for consequential data and shared contracts. Full Autonomous remains subject to confirmation overrides, frozen profiles, budget ceilings and the same evidence checks. Capture the settings revision at authorization. A later applicable policy change expires a queued initial automatic grant and the outstanding automatic review permission, even if the old limits are restored. Inspection remains available. A failed, declined or interrupted repair stays linked. Further action requires inspection of the original run.

## Task retry display on Ubuntu

In the [M12D trial](https://github.com/SteoXX/Axiom/issues/91), one failed worker spent the only authorized attempt. The [original desktop](images/m12d/task-stop.png) offered Retry despite the recorded stop. Following Inbox → View affected run → Plan review by keyboard on an offline copy of that stopped profile now shows the limit in [English](images/m12d/after-stop-en.png) and [Italian](images/m12d/after-stop-it.png). The trial supplied no feature candidate. Reopening the copy for inspection also leaves starts paused.

## Recovery after failed integrated checks

[ADR 031](adr/031-verification-recovery.md) permits a separately authorized correction on a fixed local repair. The initial worker check, integrated checks and independent review are distinct gates. A task failure or lost result cannot start a corrective worker. For a settled verification failure, preserve the original run, revision, accepted scope, diagnostics, passing constraints and all checks. Recheck each candidate, including the complete registered suite. A narrower success cannot clear a wider failure.

For a reported failure line, initial reproduction requires two complete exit-1 receipts with the exact line. During integrated verification that same line in complete output on exit 0 or 1 still fails the assertion. A previous pass makes it a regression. Environmental, mixed transient, incomplete and ambiguous evidence still stops correction.

A valid journey failure, exact regression mismatch or recognizable build, lint or test failure can qualify for correction. A trusted check can signal a temporary failure with exit 75 or identify a code diagnostic with a nonzero exit and a line beginning with `AXIOM_BUILD_FAILURE ` followed by details. Treat environmental errors, ambiguous results and inconclusive assertions as stops. Never use a worker statement to override a check. The engine classifies locally without a provider turn.

The existing **Repair cycles** and **Attempts per problem** settings apply, with defaults of three and two. A batch charges one cycle and one attempt to each failing problem. Earlier verified passes remain mandatory. Applicable lower ceilings, frozen worker and reviewer profiles, the remaining worker budget, concurrent leases and the original scope still apply. The effective consent expires on restart or applicable settings changes. A clean independent review still requires separate permission for delivery.

## Local verification profiles

Follow [automatic verification](VERIFICATION.md) and [ADR 033](adr/033-verification-profiles.md). A proposal or heuristic cannot authorize execution or supply evidence. Missing required checks and stale approvals block delivery. Preserve the final suite, independent review and the limits of fixed repair recovery. Surface gaps in functional UI coverage separately from measured failures.
