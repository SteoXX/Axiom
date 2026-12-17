# 006 · Record the authorized implementation and its independent check

**Proposed** · Extends [ADR 005](005-local-feature-worktree.md) for a local implementation. The clarification journal in [ADR 004](004-clarification-journal.md) remains reference-only.

## Context

The desktop needs the original request, criteria and test results even when T3 is unavailable. A completed agent turn does not prove that the local check passed. A crash can also separate a commit or command from its acknowledgement.

## Decision

Store the operator's implementation fields and bounded candidate and test evidence in the versioned feature snapshot. Advance the SQLite profile to version 3 to prevent a previous application dropping this information. Older feature snapshots have no implementation. Never copy raw T3 messages, credentials or provider settings. Use a private local profile and trusted projects only. The operator must keep secrets out of the brief, repository, command and output.

Reserve each effect by revision before executing it. Advance the owned branch only from the pinned base to a direct child with the run marker. Create a local verification clone of the owned branch without hardlinks or a remote destination. Test its detached candidate so ignored worker inputs cannot supply code missing from the commit. Require the exact clean candidate in both locations before and after the single authorized foreground check. Retain the command and worktree, files and patch, commit SHA, exit code if available, elapsed milliseconds and bounded output in the same run. Observing changed files, a different revision or unverifiable evidence invalidates a successful result.

## Consequences

Storage grows with each changed snapshot and retained verification copy. On Unix new profiles use mode 0700 and the database uses 0600, including on upgrade. Keep custom and existing directories private. The desktop creates the worktrees directory with mode 0700 on Unix, even in an older profile. It refuses to use a shared or symlinked worktrees directory. On Windows use the permissions inherited from the private local profile. The profile includes local paths and potentially sensitive code. Keep it private, including backups. A stored patch is historical once the checkout changes. The test inherits the local user's permissions. Dropping a local verification task requests termination of its owned process group or Windows job. The desktop waits for a running foreground check or its deadline. It has no stop button for that command. A crash can leave a process running. The operator must verify process exit before abandoning an unresolved commit or test. Git ignores ordinary ignored build outputs during evidence checks, but cleanup still protects them. Neither a prompt nor a worktree restricts what code can execute.

## Verification

Run the [feature integration tests](../../crates/infrastructure/tests/feature.rs). Simulate losing the commit or test acknowledgement, reopen SQLite twice, and count the writes. Check the original thread, direct parent, file list, patch and exit code. Change the checkout after success and check the stale status survives reverting that edit. Reproduce the [desktop workflow](../WORKFLOWS.md#one-local-implementation) separately.
