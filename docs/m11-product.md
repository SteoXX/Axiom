# M11 product trial

## Scope and reproducibility

The Linux trial used the production desktop engine and its versioned local commands. The native WebKitGTK smoke probe exercised the desktop separately with T3 unavailable. No human wrote application code or edited an agent commit. The user journey ran against an isolated copy of the proposed second revision. **The final Axiom package remains blocked.**

Run the [workspace checks](TESTING.md#workspace-checks), `python3 -B scripts/m11/test_qualify_t3.py` and the [desktop smoke check](TESTING.md#native-ci). To reproduce specific cases offline, use the following commands.

```sh
cargo test --locked -p axiom-engine product
cargo test --locked -p axiom-infrastructure --lib product
cargo test --locked -p axiom-infrastructure --lib bootstrap
cargo test --locked -p axiom-infrastructure --test planning graph::inspection::product
```

| Acceptance | Evidence | Limit |
| --- | --- | --- |
| #36 · Editable scope, assumptions and tradeoffs | Saved brief and proposal, grouped questions, revision history and validation. Native smoke saves rapid changes, switches locale and reloads an older revision. | Live planner returned a proposal directly. Questions use fixtures. |
| #36 · Selective invalidation and recovery | Change one completed writer’s requirement and command. Preserve its independent sibling. Retire obsolete commands and rerun affected dependents. Restart the live engine after the first checkpoint. | Dependency mapping requires human review. |
| #37 · Visual decisions | Inbox compares three local layouts. Enlarge, annotate, vary and select. Reject a concept, refuse its selection, retain unrelated approvals. Test PNG bounds and a nonvisual brief. | The original raster stays private. Agents receive the accepted design description and notes. |
| #37 · Downstream reference | The approved Focus design and its revision appear in implementation and independent review context. Inspect [the resulting interface](design/m11/leaflist-candidate.png). | No external image service or automated pixel comparison. |
| #38 · Destination and increments | Verify explicit authorization, nonempty directories, parent repositories, symlinks, external changes, failed checks and mismatched evidence. Exercise scheduling and review against actual Git and SQLite. | Live trial ran sequentially. Parallel writers use scripted agents. |
| #38 · Checkpoints and packaging | Interrupt between the local fast-forward and acknowledgement. Reopen, seal the original receipt and schedule only the remaining increment. Export the reviewed tree and verify ZIP bytes. | Two-checkpoint ZIP success uses scripted replies. Live delivery stopped at the second review. |

## Live run on 19 December 2026

Use the [separate M11 ledger](TESTING.md#m11-product-trial) for any authorized live work. Five turns were reserved and all five completed. Each original T3 Code 0.1.16 thread reported one run. The guard verified the configured pair using the local catalog without probe turns and checked the thread receipt and read-only model configuration. The route used the ChatGPT subscription. There was no paid API or fallback. Tokens and monetary usage were unavailable.

| Order | Role | Requested and observed | Axiom revision | Outcome |
| --- | --- | --- | --- | --- |
| 1 | Planning | gpt-6.2-sol · medium | `ef872d511cd422162554feff3fd9a88c3921f1c5` | Two ordered increments, no checkout |
| 2 | Implementation | gpt-6.1-terra · high | `64e428c63fea36931c5a0c91773b4fdfcee17083` | Runnable local task list |
| 3 | Independent review | gpt-6.1-terra · high | `64e428c63fea36931c5a0c91773b4fdfcee17083` | Four criteria, no findings |
| 4 | Implementation | gpt-6.1-terra · high | `64e428c63fea36931c5a0c91773b4fdfcee17083` | Filters, persistence, expanded tests and launch instructions |
| 5 | Independent review | gpt-6.1-terra · high | `b075dffc933eb92d33df87c9fdbbb7a9f2140df9` | Five criteria, one confirmed Medium accessibility finding |

1. Request Leaflist for a single laptop user. Require a standalone HTML file with inline CSS and JavaScript, keyboard access, two sequential milestones, no network, local storage, dependency-free `node test.js` checks and a short README. The first increment must add and toggle tasks. The second filters and restores them after reload. Limit each increment to less than 6,500 bytes of changed files.
2. At `c619a82d79a78503dfeec2fde9c4d0557ba1ac48` compare local concepts, reject the sidebar, annotate Focus and select its centered layout and plum palette at revision 7. Approve revision 8. This required no agent turn.
3. Reject an empty directory inside another checkout. Confirm it remains empty. Authorize a separate temporary empty folder. Axiom created `f6527f624f990b0e421962cc585270066b91fad3` and recorded the first verified checkpoint on clean main at `6d3eebf37993d7ce60f347bad6c469a914861bb3`. The registered check passed.
4. Quit and restart the engine. SQLite integrity was OK. The product reopened paused at revision 14 with one checkpoint and the same three reservations. Resume once. Only the second schedule started. Its original check passed on `e5822bce767ead10b637da7408b5a7132ecbec79`.
5. The second review packet exceeded 16 KiB before reservation. Confirm zero review events for the second run, four total ledger entries and no additional T3 thread. Extend only the [new-product review bound](adr/024-products.md). Inspect the original operation and resume on the same candidate. The fifth turn received all 20,110 bytes. No implementation was repeated.
6. Reopen the [blocked result](design/m11/progress-it.png) offline. Main still contains just the first verified increment. No changes were made to the rejected candidate, earlier evidence or quality gate. The live trial spans the revisions above. Subsequent hardening is covered by offline tests.

## Clean-profile diagnostic

Extract a diagnostic Git archive of the unmodified second candidate to an empty folder without Git metadata. Use a disposable home, config, cache, data directory and WebKitGTK 2.52.6 profile. Run `node test.js` and open `index.html` directly. This checks the candidate independently of Axiom’s package gate.

- Submit only spaces, then add two distinct tasks with Enter. Expect exactly two rows. Focus the first checkbox and press Space. The completion state changed, but the focused element was removed and keyboard focus was lost.
- Switch between All, Active and Completed. Toggle while filtered and verify immediate removal. Reload with one task hidden. Both labels and completion states returned and All was selected.
- Check the plum background and reduce the viewport to 390 pixels. The controls remained within the viewport.

The [candidate screenshot](design/m11/leaflist-candidate.png) shows this diagnostic. The original reviewer’s finding was reproduced. The next steps require a scoped agent repair and a fresh independent review under additional authorization. Only then can Axiom checkpoint the second increment, verify its own ZIP and repeat the clean-profile journey. Native macOS and Windows journeys were not run locally.
