# M2 Fieldwork pilot · 17 December 2026

**Both candidates met all four criteria.** The desktop produced [one private draft](https://github.com/SteoXX/axiom-m2-pilot/pull/1) after one authorized push. GitHub accepted the create request. The transport discarded the response, and Axiom recovered the draft from a lookup. It remains open and unmerged. Active human time was unavailable, so the primary reduction metric is unknown.

## Paired observations

| Measurement | Axiom with T3 | Direct Codex |
| --- | --- | --- |
| Local evidence ID | fieldwork-01-a | fieldwork-01-b |
| Candidate | `3f2cf8b1b61eb11c0496284a88e42c05f31e14a1` | `baebe161732be740e831697d3f07090ff16b7aee` |
| Elapsed from setup through acceptance | 91.345 s | 98.068 s |
| Elapsed setup through submission, included above | 6.779 s | 0.023 s |
| Active human minutes and setup labor | Unknown | Unknown |
| Implementation turns / additional turns | 1 / 0 | 1 / 0 |
| New decisions after the brief / repairs / extra attempts | 0 / 0 / 0 observed | 0 / 0 / 0 observed |
| Coding approvals / blocking interruptions | 0 / 0 | 0 / 0 |
| Offline project regressions | 7 passed, 0 failed | 7 passed, 0 failed |
| Independent HTTP checks | 19 passed, 0 failed | 19 passed, 0 failed |
| Acceptance and source review | 4/4 criteria met | 4/4 criteria met |
| Files, additions and deletions | 3 files, +98 / −3 | 3 files, +93 / −2 |
| Provider usage | Not reported by the T3 adapter | 161,317 input tokens including 143,994 cached, 3,141 output including 264 reasoning |
| Cost | Unknown | Unknown |

A Codex operator drove the Linux Dioxus WebView through Xvfb with keyboard and clipboard events. Axiom created the worktree and T3 project, submitted the request, committed the changes and ran the required executable. The operator separately launched direct Codex, committed its completed diff unchanged and invoked the same verifier on a clean detached copy. Neither arm received implementation feedback or shared code. Both needed operator review. There was no instrumented human participant. Automated setup, developer work on Axiom, waiting, inspection and publication cannot be converted into hands-on user minutes. The CSV keeps active and setup labor unknown.

The clocks used monotonic time. The desktop check took 2.723 s. Direct Codex returned 76.689 s after the start. The operator began the external check 14.238 s later, including observation lag and commit preparation. That check took 0.820 s. Direct CLI startup logged optional integration warnings without interrupting the turn. Different setup paths, observation lag, fixed order and warm caches confound a speed comparison. There is one descriptive pair and no statistical claim.

## Frozen design and checks

Use the [protocol](protocol.md), [brief](brief.txt), [criteria](criteria.txt), [verifier](verification/accept.py) and [input manifest](SHA256SUMS). The private synthetic [base](https://github.com/SteoXX/axiom-m2-pilot/tree/869642a03e5d0069a8fe73363d32959f781aeb51) is `869642a03e5d0069a8fe73363d32959f781aeb51`. The concatenated brief and criteria hash is `0f10e42db99fe39b65310f992766e059bba68426b48fe996322ffc14dcf54f9e`. The published protocol replaces the machine path and identifies the private fixture. Task files and verifier match the frozen bytes. The [base observation](verification/base-observed.txt) passed both original regressions and 3 of 19 HTTP checks. Sixteen checks failed as expected.

Both arms used Ubuntu 26.04.1 x64, Git 2.53.0, Python 3.14.4, SDK 11.0.101, the authorized Codex login, gpt-6.2-sol with medium reasoning, local full access and a 900 s elapsed budget. T3 CLI 0.1.16 requested the model and effort. The direct CLI was 0.178.0. No paid fallback was selected. T3 does not independently attest billing. Both used the same single-turn limit with no subagents and at most two attempts on one problem. This restricts the broader [baseline design](../../BENCHMARKS.md). Axiom ran first. No additional token ceiling was imposed.

Each arm received its own branch and base assertion, the same instruction to stay in the checkout without committing, delegating, creating worktrees, changing branches or publishing, and the same task text under request and acceptance headings. The desktop included a run label. Terminal newlines were omitted. The direct command used `codex exec -C copies/baseline --model gpt-6.2-sol -c 'model_reasoning_effort="medium"' --sandbox danger-full-access --ephemeral --json -` in the trusted disposable fixture. The branch was `codex/pilot-direct`. The baseline commit was retained locally in a verified Git bundle, SHA-256 `c87c4adc5a1e0cc5ed483b1da49c7f700fc154292c806ac58b8d91eeb37a055e`. Access to that bundle is required to reproduce the original direct diff. No second branch or PR was published to GitHub.

| Source inspection and independent checks | Result on both commits |
| --- | --- |
| Existing behavior | Both original tests registered. Health, unfiltered response, customer order and aggregate fields preserved. |
| Date window | Library filters before grouping. Two-sided, lower-only, upper-only, single leap day, extremes and empty selection pass. |
| HTTP validation | Boundary checks exact dates, cardinality and order. All 11 invalid cases produce the expected HTTP 400 JSON. |
| Regression and scope | Five new registered regressions assert counts, cents and rows. No dependencies, SDK, fixture or build changes. Offline restore and build succeeded. |

Both solutions keep validation outside the reporting library. The direct candidate retains an explicit one-argument overload. The Axiom candidate uses optional arguments, compatible with the fixture's source calls. Precompiled binary consumers were outside the pilot. Independent review of the complete diffs and clean SHA checks preceded acceptance.

## Delivery and recovery

The coding binary was built at Axiom `e32f061ddc84a0df3699dee06142c0e6a7a3e5c6`. After adapter review the desktop reopened the same journal at `3693a778961f355685e0eff713d822d8a11e89f0` and revalidated both checkouts. The source stayed clean on the base, the worker was on the dedicated branch, and the detached verifier was at the same direct child without a remote. The exclusive destination was private and initially contained only main and zero pull requests. The operator confirmed code, criteria, title, verification notes and the selected destination once. Publication was outside both coding clocks.

- A keyboard submission lost focus during polling. No push intent or remote call occurred. One subsequent button click initiated publication. Elapsed from opening the delivery profile through independent GitHub confirmation was 53.333 s, including the first input and inspection. The effective click to confirmation took 13.924 s. Human approval time is unknown.
- Only a transport fault was injected. A PATH wrapper forwarded GitHub CLI 2.46.0 requests and stdin unchanged. It suppressed stdout on the successful draft POST and returned an error. It logged four GETs, one POST, the discarded receipt and one GET. No external script prepared the Axiom candidate, pushed the branch or constructed the draft.
- The journal recorded verification at revision 11, push intent at 12, create intent at 13 and the confirmed PR number at 14. The app showed the saved URL after reopening in Italian without the wrapper at `4ad000c15fead47dc6898a03f820306a265722c1`. No second commit, test or PR appeared. A separate local fixture confirmed the corrected keyboard focus across polling and refusal of a mismatched destination.
- A separate Git and GitHub read showed only main and `axiom/141a4e2d-0b5b-483b-8c98-c744f16e4f9c`, one child commit and exactly one open draft across all states. Its base and head matched the frozen base and Axiom candidate above. The draft includes criteria, an exit-zero result, timing, verification notes and reproduction instructions.

Live provider and GitHub qualification was Linux-only. Keep Git configuration and both remote refs exclusive. GitHub identifies the draft by branch names. A concurrent change can create a conflicting draft before readback rejects it. A missing, conflicting or delayed result must be investigated without replaying the write. The worktree isolates files and provides no execution sandbox.
