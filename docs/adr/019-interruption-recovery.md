# 019 · Reconcile original receipts before admission

## Status

Proposed. Extends [018](018-background.md) and uses the existing [scheduler](013-schedule.md), [integration](014-integration.md), [review](016-inspection.md) and [publication](017-publication.md) journals.

This decision supersedes the startup restriction in [ADR 007](007-github-draft.md) for a pending delivery only. The engine can read the original GitHub destination on restart even when the desktop started it. It cannot issue a write through startup reconciliation. Profiles with no pending GitHub effect make no recovery request to GitHub.

## Context

The desktop and background process have different lifetimes. After a background process restart, T3 may still own the original turn. Git or GitHub may have performed a write before Axiom received its result. An interrupted foreground check may still own local resources.

## Decision

Keep the background engine in reconciliation while it reads previously recorded intents and rechecks successful dependency evidence. A boot scan can record a matching observation, retire invalid evidence or classify an unresolved action. It cannot launch a turn, create a commit or worktree, run a verification command, push, create a pull request or merge. Ordinary scheduling follows for previously authorized work with valid dependencies and available capacity.

Recover only the original T3 operation, project, thread and turn. Use the same qualification and correlation rules when the original launch receipt is missing. Read a scheduled worker's T3 outcome even if its owned checkout has moved. Require checkout ownership and current Git evidence before any local continuation. A missing receipt, blocked route or interrupted check holds its reservation until Axiom can prove a safe terminal outcome. A confirmed terminal session and absent checkout can release the compute reservation without treating the candidate as valid. The qualified local T3 CLI cannot inspect a linked session. The linked environment remains a T3-only target and never falls back to local Git or a direct adapter.

Use the saved branch, base, candidate and pull request identity to reconcile delivery. Record existing GitHub effects independently of permission for a later operation. A confirmed standalone push still requires explicit continuation to create its draft. Preserve original integration inputs, review counters, policy decisions and approvals. An inspection supplies no new authorization.

Schema 18 adds a typed recovery Inbox projection keyed by the original effect identity. Each row describes the current problem and how to inspect it. The original intent journal still controls every grant, receipt and transition. Checking an Inbox row re-reads only that recorded operation. The projection stores no paths, prompts, credentials or provider error text. A terminal attempt with invalid evidence offers dismissal. The engine verifies the terminal state in the deletion statement and removes only the notice. Dismissal leaves the receipt and failed or stale result intact.

## Consequences

An ambiguous original operation can remain visible after restart while independent work uses any compatible spare capacity. Disconnection, observation timeout, cancellation request, known quota exhaustion and a missing effect receipt have separate guidance. Axiom cannot infer account quota from the qualified T3 CLI. Manual inspection may be necessary when the original operation cannot be identified or process exit cannot be confirmed.

## Verification

Run the [offline interruption checks](../TESTING.md#interruption-recovery). Count each effect after killing the engine or losing the acknowledgement. Recheck the exact original identity, preserve leases for unresolved operations and verify that changing a remote head cannot settle a publication.
