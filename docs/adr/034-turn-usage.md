# 034 · Measure one original AI operation at a time

**Proposed** · Extends [010](010-project-history.md), [019](019-interruption-recovery.md), [021](021-routing.md), [022](022-analytics.md) and [029](029-run-inputs.md). Supersedes no earlier decision.

## Context

A small user message, a long provider session and repeated Axiom observations use different units. In [M12D.3](../m12d3.md) three reservations led to three confirmed worker turns. The historical qualification also had access to provider projections outside the public CLI.

## Decision

Bind optional [measurements](../../crates/engine/src/analytics/measurement.rs) to the original journal entries. A planning revision, task grant or review operation owns one reservation. Each clarification message owns its own turn, including a continuation on the same thread. Preserve missing acknowledgments. Reconcile only the original identity. Changing a measurement gives no authority to retry, authorize a check, resolve a defect or accept a review. Earlier entries can omit all new fields.

Count UTF-8 bytes at the Axiom boundary. Use the same versioned encoders for dispatch, sizing and echo comparison. Match an assistant response by turn and use its last message at a terminal observation. Keep a configuration read-back distinct from requested and executed models. Record elapsed journal time separately from provider duration. Never derive tokens from byte length.

Optional counters must describe a single turn. Accept only cumulative snapshots for that identity and scope. Enrich missing observations, preserve the high-water mark of monotone fields and never sum replayed observations. Reconcile late acknowledgments and measurements while the original operation is inspectable. Do not poll a closed plan or reopen settled decisions for telemetry. The CLI has no asynchronous usage callback. A future adapter must reject a counter reset or an unscoped thread lifetime total before submission. Input includes cached input. Output includes reasoning. Sum input and output once. Derive uncached input only when both operands are known and ordered. Keep simulation separate. Require complete coverage before reporting a total. Use a closed export vocabulary without IDs or free text.

Apply limits to the existing durable admissions under the same lock as reservation. Preserve at least one independent review slot when required. An elapsed-time window stops further starts and cannot cancel work already accepted by T3. The current CLI supplies no token budget control. A mandatory accounting requirement therefore blocks admission. Warnings have no authority over a provider already running. A smaller context cap rejects a complete request without dropping evidence. Before granting a worker, size the required packet using the minimum Git ID width and detached checkout filename. Before charging a correction cycle, use the canonical checkout root and maximum supported Git ID width. Check exact encoded bytes before dispatch. The final path or a wider Git ID can push a request over the cap after its reservation.

## Consequences and verification

[Schema 31](../../crates/infrastructure/migrations/0031_ai_reservations.sql) projects existing planning, scheduler, worker, standalone, clarification and review journals through one view. Opening a development v30 profile replaces only its old projection. IPC 13 requires peers that understand the new policy and blocked state. The [version 3 export](../BENCHMARKS.md#project-analytics) retains nullable historical fields and excludes local correlation keys. Snapshot an older closed profile before migration. Never restore an old snapshot to retry an unresolved launch.

Analytics remains an offline reader. The [provider contract](../PROVIDERS.md#usage-observations) limits what it can establish. No T3 database reads or second spending ledger. Exercise repeated and partial observations, Unicode, lost acknowledgments, missing effort, uncertain starts, hard denials, settings precedence, older profiles and private export canaries. Preserve the [complete review contract](026-review-context.md), [repair criteria](030-repair-criteria.md), [recovery rules](031-verification-recovery.md) and [final verification profile](033-verification-profiles.md).
