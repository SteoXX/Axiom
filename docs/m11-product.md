# M11 product trial

## Scope and reproducibility

**Passed on Linux with WebKitGTK 2.52.6.** Axiom built Leaflist in two increments from an empty directory, resumed after the first checkpoint and [delivered the reviewed ZIP](design/m11/delivered-it.png). The [packaged task list](design/m11/shipped-leaflist.png) passed the [clean-profile journey](#final-package-and-user-journey) with external networking disabled.

The trial used the production desktop engine and its versioned local commands. Native desktop checks exercised the interface separately. No human wrote application code or edited an agent commit. Earlier diagnostic archives documented two keyboard defects before release. The evidence below distinguishes those archives from the final Axiom ZIP.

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
| #37 · Downstream reference | The approved Focus design and its revision appear in implementation and independent review context. Inspect [the resulting interface](design/m11/shipped-leaflist.png). | No external image service or automated pixel comparison. |
| #38 · Destination and increments | Verify explicit authorization, nonempty directories, parent repositories, symlinks, external changes, failed checks and mismatched evidence. Exercise scheduling and review against actual Git and SQLite. | Live trial ran sequentially. Parallel writers use scripted agents. |
| #38 · Checkpoints and packaging | The live run retained both checkpoints and exported the exact reviewed tree. An isolated WebKit profile passed the journey and a fresh browser process restored both tasks. | The interruption between fast-forward and acknowledgement uses scripted replies. Native macOS and Windows journeys remain untested. |

## Live run on 19 December 2026

Use the [separate M11 ledger](TESTING.md#m11-product-trial) for any authorized live work. All nine turns completed, including two authorized repair and review pairs after the initial five. Each original T3 Code 0.1.16 thread reported one run. The guard verified the configured pair using the local catalog without probe turns and checked the thread receipt and read-only model configuration. The route used the ChatGPT subscription. There was no paid API or fallback. Tokens and monetary usage were unavailable.

| Order | Role | Requested and observed | Axiom revision | Outcome |
| --- | --- | --- | --- | --- |
| 1 | Planning | gpt-6.2-sol · medium | `ef872d511cd422162554feff3fd9a88c3921f1c5` | Two ordered increments, no checkout |
| 2 | Implementation | gpt-6.1-terra · high | `64e428c63fea36931c5a0c91773b4fdfcee17083` | Runnable local task list |
| 3 | Independent review | gpt-6.1-terra · high | `64e428c63fea36931c5a0c91773b4fdfcee17083` | Four criteria, no findings |
| 4 | Implementation | gpt-6.1-terra · high | `64e428c63fea36931c5a0c91773b4fdfcee17083` | Filters, persistence, expanded tests and launch instructions |
| 5 | Independent review | gpt-6.1-terra · high | `b075dffc933eb92d33df87c9fdbbb7a9f2140df9` | Five criteria, one confirmed Medium accessibility finding |
| 6 | Scheduled repair | gpt-6.1-terra · high | `0698fd6cdd550dcbddba7788c75f7c61ffd3c3e8` | Preserve focus in All and extend the regression check |
| 7 | Independent review | gpt-6.1-terra · high | `0698fd6cdd550dcbddba7788c75f7c61ffd3c3e8` | Five criteria, one remaining Medium accessibility finding |
| 8 | Scheduled repair | gpt-6.1-terra · high | `3b2983b5e7add0485570704b0f927c245987e91b` | Preserve focus when removing a filtered row or emptying a view |
| 9 | Independent review | gpt-6.1-terra · high | `3b2983b5e7add0485570704b0f927c245987e91b` | Five criteria met, one verified resolution and no new findings |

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

The [candidate screenshot](design/m11/leaflist-candidate.png) shows this diagnostic. The original reviewer’s finding was reproduced.

## Authorized repair and recovery

The maintainer authorized a single repair and an independent follow-up review. At this point the same ledger held seven reservations, including the original five. The scheduled repair used the feature transport. Threads six and seven used the desktop binary built from `0698fd6`, whose tree matches the merged `d61e79a`. Both ran through T3 Code 0.1.16 on the ChatGPT subscription with no fallback.

1. Reopen the original second schedule at sequence 4 and review revision 4. Authorize one repair. Axiom created `dc78940d508d29fe23a908eaefceb22338b015ed` directly on the rejected candidate. The registered check passed on the new revision. The first checkpoint stayed unchanged.
2. The independent reviewer cited one replacement line as both fixing the All view and still losing focus in filtered views. Axiom initially rejected this overlapping citation. At `11fddd56f73cc412d0cfde6ba4265d9f92c09a9c`, explicitly inspect the original review. The same bound thread and turn at schedule sequence 8 moved from failed review revision 9 to [confirmed blocker at revision 10](design/m11/partial-it.png). The ledger stayed byte-identical. The original problem key and one charged attempt remained. The review did not clear delivery.
3. Extract a diagnostic Git archive of `dc78940` in another empty profile. Run `node test.js`. Add two tasks. In All, focus the first checkbox and press Space, then Tab and Space. Both tasks are complete and focus survived the first toggle.
4. In Completed, toggle the first of two tasks with Space. Inspect the active element after the row disappears. Repeat with the last row, then repeat both steps in Active. Focus fell back to the document body in all four cases. Reload, storage, palette and mobile width checks passed.

Axiom kept delivery blocked before checkpoint two. The first repair consumed one of the two allowed consecutive attempts for this defect.

## Native inspection check

At `3b2983b5e7add0485570704b0f927c245987e91b`, open **New software → Pipeline → Changes & delivery** in WebKitGTK. Use an isolated copy of the saved profile at review revision 9 for each language. Keep new starts paused. Use Shift+Tab and Tab to return focus to [Check original review](design/m11/review-key-en.png) or [Controlla revisione originale](design/m11/review-key-it.png). Press Enter. Both checks read the same original T3 thread and recovered a confirmed blocker at revision 10. Repair was available but required a separate action. The seven reservations at that point were unchanged.

Run `cargo test --locked -p axiom-infrastructure --test planning inspecting_a_failed_repair_review` offline to exercise the journal with scripted replies, including advisory notes, repeated citations and rejection of a clean replacement answer.

## Final package and user journey

The maintainer authorized continuing after the filtered keyboard finding. Both remaining roles used Terra High on the original subscription route. The binary for turns eight and nine was built at `3b2983b`. Its Rust source and dependency lock matched merged revision `b3d37928ffd7d5699791f27e69f5fdac0b53f931`. The later Unix teardown change is covered by separate regression tests.

1. Resume from review revision 10 on the second schedule. Axiom used the second allowed attempt and recorded Leaflist commit `adc4052ecc6ff609327cd84dba639dec0b279779` on top of `dc78940`. The registered check passed on that exact commit. The independent reviewer confirmed all five criteria and resolved the original finding at schedule sequence 12 and review revision 15.
2. Resume the approved product. Axiom recorded the second checkpoint, advanced clean main and exported the package at product revision 27. Reopen offline. The same two schedules, two checkpoints and nine reservations remained. The seven earlier ledger entries were byte-identical.
3. Check the original ZIP with `unzip -t`. Its 3,670 bytes matched a fresh Git archive of the reviewed commit. Its comment matched the commit ID. Compare each entry against the corresponding Git blob. The only files were `AGENTS.md`, `README.md`, `index.html` and `test.js`. The SHA-256 digest was `67d0262d27a1366e1ce9e447415e0098f6895721435c8df5c919d24ba9e0dc89`.
4. Extract to an empty folder without Git metadata. Use a disposable home, configuration, cache and data directories in a Linux network namespace with only loopback. Run `node test.js`, then open `index.html` directly in a fresh WebKitGTK profile using software rendering. No installation or server is required. Local file storage must be enabled.
5. Reject whitespace. Add two tasks with Enter. Press Space on the first checkbox in All, then Tab and Space. Both tasks are complete. In Completed, press Space on the first row. The remaining checkbox receives focus. Press Space again. Focus returns to the [selected filter](design/m11/shipped-empty-completed.png). Repeat in Active and verify [focus on the remaining row](design/m11/shipped-focus-active.png) and the empty view.
6. Restore All, uncheck the second item and switch to Completed. Reload with one task hidden, then close and reopen WebKit with the same profile. Both labels, their distinct completion states and the default All view returned. The plum palette and [390-pixel layout](design/m11/shipped-compact.png) passed.
7. Repeat in another clean profile with keyboard input only. Use Tab to reach the field, Enter to submit, Tab and Shift+Tab between controls, arrow keys between filters and Space to toggle tasks. Verify focus on each transition and after emptying both filtered views. This run used the DOM only to read assertions. It passed, including reopening in a new WebKit process.

The trial used a clean application profile on an existing Linux installation. No native macOS or Windows product journey was performed. The generated package and private profile stayed local.

### Trial size constraint

The synthetic brief added a 6,500-byte target to keep independent review small. For each commit, list the paths changed from its parent with `git diff --name-only HEAD^ HEAD` and sum the sizes of their new Git blobs. Both initial submissions and both repairs stayed below that target.

| Leaflist commit | Files changed | Bytes |
| --- | --- | ---: |
| `6d3eebf` | HTML, tests, README | 5,815 |
| `e5822bc` | HTML, tests, README | 6,498 |
| `dc78940` | HTML, tests | 6,350 |
| `adc4052` | HTML, tests | 6,497 |

Across checkpoints `6d3eebf..adc4052`, the total is **6,833 bytes**, including the 336-byte README unchanged by both repairs. This exceeds the target by 333 bytes under a cumulative interpretation. The reviewer marked all five criteria met. Axiom did not independently enforce that trial-specific size target. The review packet limit and the ZIP size are separate measurements.

## Unix timeout regression

The [macOS job for `a1b26aa`](https://github.com/SteoXX/Axiom/actions/runs/50534600546/job/155928525080) returned `Uncertain` at the timeout assertion in `candidate.rs`. The [same test on merged `b3d3792`](https://github.com/SteoXX/Axiom/actions/runs/50534659971/job/155928704775) passed before the change here. The failure log did not include an OS error. Transient permission denial during [Darwin process group signalling](https://github.com/apple-oss-distributions/xnu/blob/xnu-11417.140.69/bsd/kern/kern_sig.c) is one possible explanation. Native macOS verification of this change was pending at handoff.

The signal-zero probe now retries `EPERM` within the existing 385 ms of scheduled delays. Success still requires `ESRCH`. Stopping a check also requires an acknowledged kill and a successful wait within the existing one-second deadline.

- `cargo test --locked -p axiom-infrastructure --lib git::tests::` passed all four Linux tests, including transient and persistent permission denial and an unrelated probe error.
- `cargo test --locked -p axiom-infrastructure --test candidate timeout_and_dropped_future_stop_a_check_and_its_helpers` passed three consecutive isolated Linux runs and the full workspace run.
