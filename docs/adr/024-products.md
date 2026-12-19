# 024 · Review product intent before granting repository access

**Proposed** · Extends [009](009-planning.md), [012](012-plan-review.md), [014](014-integration.md), [016](016-inspection.md), [018](018-background.md), [019](019-interruption-recovery.md) and [023](023-functional.md). Amends the [inspection limit](016-inspection.md) for new products.

## Context

A new product can require decisions and revisions before a checkout exists. A planner must not grant itself commands, create a repository or certify a working release. A stopped desktop can lose the response to a turn, an initialization or a local delivery.

## Decision

Use one [versioned product](../../crates/engine/src/product.rs) per catalog project. [Schema 23](../../crates/infrastructure/migrations/0023_products.sql) appends immutable snapshots under the private profile lock. A command names the project and displayed sequence. A successful conditional write is the only permission to act on a new intent. The desktop reads projections and submits versioned local commands.

Product planning extends the original one-turn protocol. One explicit request reserves a run before registering an empty planning directory if necessary. The existing planning journal records the actual launch, frozen profiles, routing, provider selection, shared capacity and original thread. A suggestion carries no repository grant. Only a valid terminal reply can produce a decision or proposal. Check the original run after an interruption. A missing launch row means no planner dispatch was possible. An unconfirmed registration can leave an unused T3 project. Never resend a turn to discover its result.

An approved roadmap identifies stable increments with requirement fields, earlier prerequisites, observable criteria, write prefixes and exact foreground commands. Changing a field invalidates its consumers and their transitive dependents. Technical changes to the common stack or architecture affect all increments. Local visual alternatives contain structured layout and color data. Store a bounded, decoded raster reference privately. Pass the approved, versioned design description to both implementation and review.

A batch of disjoint ready writers within one milestone compiles into the existing scoped task graph. Commit the product link, planning generation, pinned base and schedule together. Freeze the project policy and check the current grant again before advancing. Preserve all prior checks on the integrated revision. A new-product inspection can carry up to 32 KiB of UTF-8 input because a small standalone application replacement includes both the old and new files, plus design, checks and review instructions. Reject larger packets before launch. Never truncate a diff. The 16 KiB bound for other reviews and desktop planning is unchanged.

Record the exact reviewed candidate and schedule before a local fast-forward. Recover only against the original owner receipt, clean main and expected commit. A completed move can be acknowledged without another launch. The unchanged old base requires a new grant and candidate verification. Reserve a private destination before exporting the exact Git tree to ZIP. Reinspect existing bytes before recording completion. Never overwrite another output.

## Consequences

The journal stores private requirements, human decisions and local evidence. Protect the entire profile and back it up while closed before upgrading. An approved document alone cannot create a destination. The operator separately authorizes execution on a trusted local system. Commands and T3 workers inherit local permissions. Isolation by Git protects revisions and does not sandbox code. Publication remains a separate operation.

## Verification

Run the [workspace checks](../TESTING.md#workspace-checks) and the [new product workflow](../WORKFLOWS.md#new-software--m11). Exercise a competing editor, invalid proposals, grouped questions, rejected alternatives, nonempty destinations, changed revisions and reopening between verified increments. Count original provider starts separately from local checks.
