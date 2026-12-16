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

One repair cycle starts when a reviewed candidate is sent for changes and ends with verification of the resulting candidate. The initial review is free of repair cycles. Multiple findings handled together use one cycle. If one problem persists after two consecutive attempts, stop auto-repair for that problem even if a third overall cycle remains. An unresolved blocker produces one decision. Ignore cosmetic churn and avoid requiring multiple empty reviews.

## Delivery predicate

For the selected revision, verify every required criterion, passing mandatory checks, current independent review where required, resolved blocking findings, known operation outcomes and destination permission. Confirm the head just before publication or merge. Changes invalidate stale evidence. Respect repository checks and branch rules.

Full Autonomous plus a project opt-in may merge an eligible PR. Other modes require a human merge decision. Opening a PR, merging, publishing a release and deploying are distinct operations. A lost response must be reconciled against the original destination.
