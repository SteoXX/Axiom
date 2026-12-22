# 033 · Freeze local verification choices with the reviewed plan

**Proposed** · Extends [ADR 015](015-quality.md), [ADR 029](029-run-inputs.md) and [ADR 031](031-verification-recovery.md) for [#107](https://github.com/SteoXX/Axiom/issues/107) and [#108](https://github.com/SteoXX/Axiom/issues/108). Supersedes no earlier decision.

## Context

The scheduler, functional repairs, review and delivery already agree on command text, repository identity and candidate revisions. Inferring commands from mutable checkout contents at execution time could invalidate approvals, lose mandatory regressions or attribute a result to the wrong working directory.

## Decision

Store the optional local profile alongside the existing registration. Its selected commands must match the registration in order. Catalog revision, inputs and definitions travel in existing frozen snapshots. Schema 29 prevents an older reader from erasing these fields when writing catalog JSON. IPC 12 requires both ends to understand the new registration. No grants are inferred for earlier rows.

A static scan collects proposals. The operator reviews all selected commands and their working directories before saving. Bind recognized configuration and script inputs by digest. Recheck the checkout and detached verification copy before effects. Refuse an incomplete input inventory, changed configuration or unmet dependency. Syntax operands are candidate files, so editing the JavaScript being checked does not invalidate permission to inspect its syntax.

Attach read-only checks to local feature plans before approval. Only these supplemental checks can be prioritized on actual changes. Keep the approved set intact, run prerequisites first in the same suite, preserve original criterion bindings and require fresh evidence on the integrated revision vector. Extra checks have no authority to satisfy acceptance criteria. Fixed repairs keep the full existing verifier and the same recovery limits. Existing review and delivery gates retain ownership.

## Consequences and verification

Static analysis cannot model arbitrary code loaded transitively by a command. Approval is still a trust decision. A changed bound input can require a new profile and run. The same parsed command in two directories needs distinct journal keys. Registration rejects duplicate invocations within one directory. The inventory and profile have explicit size limits.

Run the [catalog tests](../../crates/infrastructure/tests/catalog.rs), [selection tests](../../crates/engine/src/checks/selection.rs), [end-to-end fixtures](../../crates/infrastructure/tests/review_tests/graph/inspection/profiles.rs) and [native smoke](../TESTING.md). Check that a stale profile cannot deliver and an extra check cannot invent criterion evidence.
