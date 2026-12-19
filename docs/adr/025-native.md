# 025 · Install the desktop independently of its profile

**Proposed** · Extends [018](018-background.md), [020](020-agent-profiles.md) and [023](023-functional.md). Supersedes no earlier decision.

## Context

[Native installation](https://github.com/SteoXX/Axiom/issues/39) needs a standalone distribution while M9 and the direct-adapter prerequisite in #32 are on hold. #35 and #38 are integrated. The suspension applies to the T3-only candidate. It leaves the adapter ports, benchmark and release gates intact.

## Decision

Package the locked Rust release build of `axiom-desktop` for Ubuntu x64 (deb), Windows x64 (per-user installer) and macOS arm64 (application in a disk image). Keep Dioxus and the native WebView. Use the workspace version, target and source commit in build evidence. Version 0.2.0 identifies this internal build line. Produce checksums, installation results, prerequisites and signing status with manual Actions artifacts. Signing, notarization, tagging and public release require separate authority.

A single executable also hosts the local engine. IPC 8 adds setup state and service consent. SQLite schema 24 records review requests rejected before launch without changing prior evidence. The kernel lock and versioned handshake govern attachment. Refuse incompatible owners and instruct the operator to drain the old engine. Never kill or replace an existing owner. Keep the current per-user local data root (`Axiom` beneath the platform local data directory), with an absolute `AXIOM_DATA_DIR` override. No installer owns that directory or any checkout. Preserve a consistent private database snapshot before migrating an existing schema. Refuse unsafe upgrades, retain the original on failure and reconcile outstanding work before any rollback.

Git enables repository operations. Missing T3 must leave local tools available. Use engine-owned read-only discovery, explicit consent for starting a local service and no automatic install, login or global edits. Keep dedicated worker profiles separate from normal T3 state. Require the exact qualified policy, CLI, settings and live server receipt for profiled starts. Refuse unsupported platforms. An explicitly requested missing delivery check on a composed revision may use the existing scheduler offline. Only standalone local verifiers without write scopes, provider identity or delegation qualify. The same SQLite transaction checks scope, capacity, project grants, retry limits and cancellation. Detection, provider readiness and permission to launch are separate facts. Keep linked execution exclusively in T3.

## Consequences and verification

Exercise installed launch without Rust or the source tree, both languages, focus, scaling, missing tools, upgrade with a running engine, migration failure, restart, removal and retained data on isolated profiles. Test representative multi-file changes and refusal at bounded interfaces offline. Record desktop and CI results separately for each architecture. Windows Server is insufficient evidence for Windows 11. Assess Intel Mac separately. No live turn or release decision is part of these checks.
