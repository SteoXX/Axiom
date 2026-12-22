# Implementation roadmap

This is the initial dependency map. [GitHub milestones](https://github.com/SteoXX/Axiom/milestones) and [open issues](https://github.com/SteoXX/Axiom/issues) carry live status. Use native blockers to pick ready tasks. The numbers below are stable links, not completion claims.

**Start in parallel** with [#1](https://github.com/SteoXX/Axiom/issues/1) for the workspace and [#3](https://github.com/SteoXX/Axiom/issues/3) for design. Local T3 discovery follows the workspace. Screen approval is needed before expanding the interface.

## Delivery gates

| Gate | Required demonstration |
| --- | --- |
| M2 · [#9](https://github.com/SteoXX/Axiom/issues/9) | A real request reaches a tested PR with no duplicate publication |
| M7 · [#25](https://github.com/SteoXX/Axiom/issues/25) | Two projects, integrated changes, independent review and interruption recovery |
| M12 · [#41](https://github.com/SteoXX/Axiom/issues/41) | Native install evidence, paired benchmark, known limitations and an explicit release decision |

## Work breakdown

P0 blocks a product gate. P1 is required for the planned scope. P2 is reserved for refinements. Blockers determine ordering. Work on independent paths may overlap.

### [M0 · Native desktop foundation](https://github.com/SteoXX/Axiom/milestone/1)

Build the Rust workspace on Linux, Windows and macOS. Review the primary screens before expanding the UI.

| Issue | Deliverable | Depends on |
| --- | --- | --- |
| [#1](https://github.com/SteoXX/Axiom/issues/1) | Bootstrap the Rust workspace and start the desktop shell | Ready to start |
| [#2](https://github.com/SteoXX/Axiom/issues/2) | Build and smoke-test all three native platforms in CI | [#1](https://github.com/SteoXX/Axiom/issues/1) |
| [#3](https://github.com/SteoXX/Axiom/issues/3) | Review primary screen mockups and interaction states | Ready to start |

### [M1 · T3 Code integration](https://github.com/SteoXX/Axiom/milestone/2)

Run a real local thread and validate linked-machine execution through T3 alone. Document capability gaps.

| Issue | Deliverable | Depends on |
| --- | --- | --- |
| [#4](https://github.com/SteoXX/Axiom/issues/4) | Define execution capabilities and local T3 discovery | [#1](https://github.com/SteoXX/Axiom/issues/1) |
| [#5](https://github.com/SteoXX/Axiom/issues/5) | Drive a real T3 thread through a clarification | [#4](https://github.com/SteoXX/Axiom/issues/4) |
| [#6](https://github.com/SteoXX/Axiom/issues/6) | Prove linked-machine execution exclusively through T3 Code | [#5](https://github.com/SteoXX/Axiom/issues/5) |

### [M2 · First verified pull request](https://github.com/SteoXX/Axiom/milestone/3)

Deliver a real scoped feature from a desktop request through tests and diff to one GitHub PR.

| Issue | Deliverable | Depends on |
| --- | --- | --- |
| [#7](https://github.com/SteoXX/Axiom/issues/7) | Isolate a single feature in a disposable Git worktree | [#5](https://github.com/SteoXX/Axiom/issues/5) |
| [#8](https://github.com/SteoXX/Axiom/issues/8) | Take a desktop brief through implementation, tests and diff | [#7](https://github.com/SteoXX/Axiom/issues/7) |
| [#9](https://github.com/SteoXX/Axiom/issues/9) | Deliver one real feature as a verified pull request | [#8](https://github.com/SteoXX/Axiom/issues/8), [#2](https://github.com/SteoXX/Axiom/issues/2), [#6](https://github.com/SteoXX/Axiom/issues/6) |

### [M3 · Projects and repositories](https://github.com/SteoXX/Axiom/milestone/4)

Manage projects, multiple repositories, settings and per-project history without modifying user checkouts.

| Issue | Deliverable | Depends on |
| --- | --- | --- |
| [#10](https://github.com/SteoXX/Axiom/issues/10) | Manage projects and register multiple repositories | [#9](https://github.com/SteoXX/Axiom/issues/9) |
| [#11](https://github.com/SteoXX/Axiom/issues/11) | Persist project history and versioned settings | [#10](https://github.com/SteoXX/Axiom/issues/10) |
| [#12](https://github.com/SteoXX/Axiom/issues/12) | Build project navigation and concurrent run views | [#11](https://github.com/SteoXX/Axiom/issues/11), [#3](https://github.com/SteoXX/Axiom/issues/3) |

### [M4 · Planning and decisions](https://github.com/SteoXX/Axiom/milestone/5)

Turn a brief into a validated plan. Resolve missing requirements through the inbox and enforce autonomy settings.

| Issue | Deliverable | Depends on |
| --- | --- | --- |
| [#13](https://github.com/SteoXX/Axiom/issues/13) | Compile the brief into an executable plan | [#9](https://github.com/SteoXX/Axiom/issues/9) |
| [#14](https://github.com/SteoXX/Axiom/issues/14) | Resolve decisions and implement the four autonomy modes | [#13](https://github.com/SteoXX/Axiom/issues/13), [#3](https://github.com/SteoXX/Axiom/issues/3) |
| [#15](https://github.com/SteoXX/Axiom/issues/15) | Review, edit and approve a plan before execution | [#14](https://github.com/SteoXX/Axiom/issues/14), [#11](https://github.com/SteoXX/Axiom/issues/11) |

### [M5 · Parallel development](https://github.com/SteoXX/Axiom/milestone/6)

Schedule independent tasks across projects in isolated worktrees and validate the integrated revision.

| Issue | Deliverable | Depends on |
| --- | --- | --- |
| [#16](https://github.com/SteoXX/Axiom/issues/16) | Schedule independent tasks with fair concurrency limits | [#15](https://github.com/SteoXX/Axiom/issues/15), [#12](https://github.com/SteoXX/Axiom/issues/12) |
| [#17](https://github.com/SteoXX/Axiom/issues/17) | Integrate parallel worktrees against the correct base | [#16](https://github.com/SteoXX/Axiom/issues/16) |
| [#18](https://github.com/SteoXX/Axiom/issues/18) | Exercise two projects and a cross-repository feature | [#17](https://github.com/SteoXX/Axiom/issues/17) |

### [M6 · Quality and delivery](https://github.com/SteoXX/Axiom/milestone/7)

Apply configurable review limits, verify findings and authorize delivery against the tested commit.

| Issue | Deliverable | Depends on |
| --- | --- | --- |
| [#62](https://github.com/SteoXX/Axiom/issues/62) | Add Sol High planning and enforce the live qualification budget | Before live M6 tests |
| [#19](https://github.com/SteoXX/Axiom/issues/19) | Implement the configurable automation and quality policy | [#17](https://github.com/SteoXX/Axiom/issues/17) |
| [#20](https://github.com/SteoXX/Axiom/issues/20) | Review an immutable candidate and deduplicate findings | [#19](https://github.com/SteoXX/Axiom/issues/19) |
| [#21](https://github.com/SteoXX/Axiom/issues/21) | Gate PR updates and merges on current evidence | [#20](https://github.com/SteoXX/Axiom/issues/20) |

### [M7 · Desktop alpha and recovery](https://github.com/SteoXX/Axiom/milestone/8)

Operate from the live pipeline, resume safely after interruptions and prove the alpha on real tasks.

| Issue | Deliverable | Depends on |
| --- | --- | --- |
| [#22](https://github.com/SteoXX/Axiom/issues/22) | Run the engine independently of the desktop window | [#16](https://github.com/SteoXX/Axiom/issues/16) |
| [#23](https://github.com/SteoXX/Axiom/issues/23) | Ship the live pipeline, inbox and task inspector | [#17](https://github.com/SteoXX/Axiom/issues/17), [#14](https://github.com/SteoXX/Axiom/issues/14) |
| [#24](https://github.com/SteoXX/Axiom/issues/24) | Recover interrupted work without repeating external effects | [#22](https://github.com/SteoXX/Axiom/issues/22), [#21](https://github.com/SteoXX/Axiom/issues/21) |
| [#25](https://github.com/SteoXX/Axiom/issues/25) | Qualify the desktop alpha with real project work | [#23](https://github.com/SteoXX/Axiom/issues/23), [#24](https://github.com/SteoXX/Axiom/issues/24), [#18](https://github.com/SteoXX/Axiom/issues/18) |

### [M8 · Agent profiles and routing](https://github.com/SteoXX/Axiom/milestone/9)

Manage built-in and custom agents. Choose eligible models using capabilities, budget and measured outcomes.

| Issue | Deliverable | Depends on |
| --- | --- | --- |
| [#26](https://github.com/SteoXX/Axiom/issues/26) | Edit and version built-in and custom agent profiles | [#25](https://github.com/SteoXX/Axiom/issues/25) |
| [#27](https://github.com/SteoXX/Axiom/issues/27) | Route tasks by capability, context, quota and cost | [#26](https://github.com/SteoXX/Axiom/issues/26) |
| [#28](https://github.com/SteoXX/Axiom/issues/28) | Show run analytics and explain routing decisions | [#27](https://github.com/SteoXX/Axiom/issues/27) |

### [M9 · Direct local harnesses](https://github.com/SteoXX/Axiom/milestone/10)

**On hold since 2026-12-19.** Keep these issues and adapter interfaces for a future decision. [ADR 023](adr/023-functional.md) requires T3 Code for all provider access and AI execution. M10 proceeds independently. Deterministic local checks remain available offline.

| Issue | Deliverable | Depends on |
| --- | --- | --- |
| [#29](https://github.com/SteoXX/Axiom/issues/29) | Support direct local Codex App Server sessions | [#25](https://github.com/SteoXX/Axiom/issues/25) |
| [#30](https://github.com/SteoXX/Axiom/issues/30) | Support direct local Claude Code through the Agent SDK | [#25](https://github.com/SteoXX/Axiom/issues/25) |
| [#31](https://github.com/SteoXX/Axiom/issues/31) | Support local Gemini models through Google Antigravity | [#25](https://github.com/SteoXX/Axiom/issues/25) |
| [#32](https://github.com/SteoXX/Axiom/issues/32) | Qualify adapter capabilities and provider switching | [#29](https://github.com/SteoXX/Axiom/issues/29), [#30](https://github.com/SteoXX/Axiom/issues/30), [#31](https://github.com/SteoXX/Axiom/issues/31), [#27](https://github.com/SteoXX/Axiom/issues/27) |

### [M10 · Functional bugs and regressions](https://github.com/SteoXX/Axiom/milestone/11)

Reports and offline discovery share an [evidence contract](adr/023-functional.md). [Promote confirmed defects](journeys.md#repair-confirmed-defects) under project policy and inspect the [qualification results](m10-fixture.md). M9 remains on hold.

| Issue | Deliverable | Depends on |
| --- | --- | --- |
| [#33](https://github.com/SteoXX/Axiom/issues/33) | Reproduce a reported bug and verify a focused repair | [#25](https://github.com/SteoXX/Axiom/issues/25) |
| [#34](https://github.com/SteoXX/Axiom/issues/34) | Discover functional regressions in analysis-only mode | [#25](https://github.com/SteoXX/Axiom/issues/25) |
| [#35](https://github.com/SteoXX/Axiom/issues/35) | Promote confirmed functional defects into bounded repair runs | [#33](https://github.com/SteoXX/Axiom/issues/33), [#34](https://github.com/SteoXX/Axiom/issues/34) |

### [M11 · New software from a brief](https://github.com/SteoXX/Axiom/milestone/12)

Plan, design, implement and package a new application in accepted increments. See the [desktop workflow](WORKFLOWS.md#new-software--m11) and [qualification record](m11-product.md).

| Issue | Deliverable | Depends on |
| --- | --- | --- |
| [#36](https://github.com/SteoXX/Axiom/issues/36) | Turn a new product idea into a reviewed roadmap | [#26](https://github.com/SteoXX/Axiom/issues/26) |
| [#37](https://github.com/SteoXX/Axiom/issues/37) | Offer visual alternatives through the decision inbox | [#36](https://github.com/SteoXX/Axiom/issues/36) |
| [#38](https://github.com/SteoXX/Axiom/issues/38) | Build a new application through successive verified increments | [#37](https://github.com/SteoXX/Axiom/issues/37), [#27](https://github.com/SteoXX/Axiom/issues/27) |

### [M12 · Release qualification](https://github.com/SteoXX/Axiom/milestone/13)

Validate usability, recovery, cost and hands-on time against a baseline. Produce tested native packages.

[M12B · Operational readiness](https://github.com/SteoXX/Axiom/issues/82) follows the initial packaging work in [#81](https://github.com/SteoXX/Axiom/pull/81). It covers [desktop setup](m12b-setup.md), [complete reviews](m12b-review.md) and [one installed feature trial](m12b.md). The paired study and release decision below keep their original criteria.

**[M12E · Native cross-platform AI execution](https://github.com/SteoXX/Axiom/issues/89)** is a parallel P0. It extends the [native worker boundary](adr/032-native-workers.md) on Windows 11 x64 and Apple Silicon while preserving the Linux x64 path. Track [conditional capabilities and outstanding upstream requirements](m12e-native.md) separately from packaging, M12D and live qualification. The P0 remains open for machines without compatible policy and for real native interoperability. M9 stays on hold.

| Issue | Deliverable | Depends on |
| --- | --- | --- |
| [#39](https://github.com/SteoXX/Axiom/issues/39) | Package native builds and validate clean installations ([#32 suspended for T3 only](adr/025-native.md)) | [#35](https://github.com/SteoXX/Axiom/issues/35), [#38](https://github.com/SteoXX/Axiom/issues/38) |
| [#40](https://github.com/SteoXX/Axiom/issues/40) | Run the paired benchmark and publish reproducible results | [#32](https://github.com/SteoXX/Axiom/issues/32), [#35](https://github.com/SteoXX/Axiom/issues/35), [#38](https://github.com/SteoXX/Axiom/issues/38), [#28](https://github.com/SteoXX/Axiom/issues/28) |
| [#41](https://github.com/SteoXX/Axiom/issues/41) | Make the v1.0 release decision from evidence | [#39](https://github.com/SteoXX/Axiom/issues/39), [#40](https://github.com/SteoXX/Axiom/issues/40) |

### M12C · Autonomy, usability and stabilization

[Issue #86](https://github.com/SteoXX/Axiom/issues/86) follows the [completed M12B exercise](m12b.md#final-hosted-results). It covers explicit per-request automation, desktop project profiles and workflow suggestions, cross-project monitoring, interaction accounting, and offline interruption checks. See [getting started](GETTING_STARTED.md) and the [operational audit](m12c.md). This stage authorizes no live AI turn. M9 remains on hold. Internal candidates do not satisfy the remaining physical platform, paired benchmark or release gates above.

### M12D · First self-development exercise

[Projects search and filters](https://github.com/SteoXX/Axiom/issues/90) remains open. The [installed trial](m12d.md) stopped before any feature edit. [Retry guidance](https://github.com/SteoXX/Axiom/issues/91) is separate factory work. Keep the existing release gates and M9 hold in effect.

### M12D.2 · Second self-development exercise

The [second installed trial](m12d2.md) completed local automation. Independent validation blocked delivery of [#90](https://github.com/SteoXX/Axiom/issues/90). The original M12D result and budget remain unchanged.

### M12D.3 · Recovery of the Projects feature

The [assisted M10 recovery](m12d3.md) retained the generated commits locally. Additional running-work regressions blocked delivery of [#90](https://github.com/SteoXX/Axiom/issues/90). The three trials remain separate. No change to release gates or the M9 hold.

### M12F.1 · Reliable autonomous repair and complete acceptance criteria

[Offline qualification](m12f1.md) covers [grouped acceptance](https://github.com/SteoXX/Axiom/issues/97), [bounded recovery](https://github.com/SteoXX/Axiom/issues/98), [desktop decisions and evidence](https://github.com/SteoXX/Axiom/issues/99) and [failure and restart checks](https://github.com/SteoXX/Axiom/issues/100). [ADR 030](adr/030-repair-criteria.md) separates acceptance from the worker check. [ADR 031](adr/031-verification-recovery.md) keeps existing grants one-shot. The [M12D.3 result](m12d3.md), Projects feature and M9 hold are unchanged. M12F.2 can use the full registered suite as a baseline for future selection work. General token optimization remains separate for M12F.3.

### M12F.2 · Automatic verification discovery, selection and coverage

[Verification specification](VERIFICATION.md) builds on the [zero-exit recovery correction](https://github.com/SteoXX/Axiom/issues/105). [Static discovery](https://github.com/SteoXX/Axiom/issues/106) supplies proposals for [approved profiles](https://github.com/SteoXX/Axiom/issues/107) and [selection and coverage](https://github.com/SteoXX/Axiom/issues/108). [Offline qualification and measurements](m12f2.md) cover all three for [#109](https://github.com/SteoXX/Axiom/issues/109). [ADR 033](adr/033-verification-profiles.md) binds approval to the existing execution and review gates. No live AI turns, change to Projects, M9 activation, benchmark or release. M12F.3 remains separate.

### M12F.3 · AI usage, context efficiency and bounded execution

[Accounting and limits](https://github.com/SteoXX/Axiom/issues/118) and [worker and repair context](https://github.com/SteoXX/Axiom/issues/119) build on M12F.2. [Desktop and offline qualification](m12f3.md) integrates both for [#120](https://github.com/SteoXX/Axiom/issues/120). [ADR 034](adr/034-turn-usage.md) distinguishes reservations, turn observations and unavailable usage. Keep M9 on hold and leave the Projects exercise, live ledgers and release gates unchanged.

## Closing a milestone

Check all issue criteria, reproduce the milestone demonstration and link evidence to the tested commit. Explicitly record unresolved gaps. Reopen or split unfinished scope rather than declaring success from simulated runs. Update this map if the dependency structure changes.
