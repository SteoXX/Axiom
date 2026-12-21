# Operating the 0.2.0 candidate

Use the [installation and rollback instructions](INSTALL.md) for a private test account. The installer and the profile have different owners. The desktop and the engine use the same executable. A window may close while work continues.

## Capabilities

Each row describes the implementation. A package, successful native launch and a working provider require separate observations. None of these rows establishes release qualification.

| Operation | Ubuntu x64 | Windows 11 x64 | Apple silicon |
| --- | --- | --- | --- |
| Distribution | deb, GTK 3 and WebKitGTK 4.1 | Per-user EXE, WebView2 | DMG containing an ad hoc signed app, WebKit |
| Local engine, projects, history and drafts | Native | Native | Native |
| Local repository checks | Git and project tools | Git and project tools | Git and project tools |
| Detect T3 CLI and service | Read-only | Read-only | Read-only |
| Local model metadata | Recent cache only | Recent cache only | Recent cache only |
| Configure private worker paths in Setup | Supported | Protected user DACL | Private Unix directory |
| Confirm provider account, cost and quota | Check in T3 | Check in T3 | Check in T3 |
| Start dedicated local T3 service from Setup | Explicit consent and prerequisites below | Conditional | Conditional |
| New profiled planning | Dedicated policy required | Conditional | Conditional |
| New profiled worker or fix | Dedicated policy required | Conditional | Conditional |
| Independent AI review | Dedicated policy required | Conditional | Conditional |
| Reattach and stop owned service | Engine handle | Job Object | Guardian and process group |
| Original-session recovery | Original home | Original home | Original home |
| Automatic continuation | Active grant and checks | Conditional plus active grant | Conditional plus active grant |
| Linked execution | T3 handoff only | T3 handoff only | T3 handoff only |

**Conditional** service start requires [the exact administrator policy, a private native T3 worker and a ChatGPT login](m12e-native.md#native-prerequisites). New profiled work also requires a current T3 report of a personal ChatGPT login with available native quota. Machines without verified policy keep private setup, discovery, offline tools and original-session inspection where available. No live Windows or macOS provider qualification is claimed.

Intel Mac has no candidate. It needs a separate native build and installation campaign. A Windows Server run does not qualify Windows 11.

## Local feature automation

An [optional grant](GETTING_STARTED.md#authorize-the-first-plan-to-continue) follows one eligible request through local checks and independent review. Inspect the current grant and choose **Revoke automation** in Pipeline, Plan review or Changes & delivery. Closing a window leaves the owner running. Quitting the engine ends the grant. After restart reconcile uncertain tasks in Inbox before choosing a manual continuation. A pause or expired grant does not refund any attempt. If storage is full, stop new work and free space outside the profile. A stale active label after a failed write cannot restore the lost owner.

## Troubleshooting

Open **Settings → Setup and diagnostics**. On a new profile these checks also appear in Overview. Record the displayed versions, platform, engine state, most recent failure category and the operation that failed. Do not send profile files, paths, command output, conversations, receipts or credentials. **Check again** repeats discovery without sending a turn.

- **Engine unavailable**. Check free space and owner access to the profile. A second client must speak IPC version 10. If an earlier owner is running, quit it from its original installation and environment. Do not delete the lock, force a restart or switch profiles to retry work.
- **Git unavailable**. Install Git separately and ensure the graphical session can find it. Repository checks also need the project's own toolchain. **Run missing checks** on a completed local candidate can run an authorized verifier offline. It cannot start a writer, reviewer or correction.
- **CLI missing**. Choose the absolute T3 Code 0.1.16 executable in Setup, make it available on PATH or override it with an absolute `AXIOM_T3_PATH`. After changing the environment quit the engine and reopen Axiom. A running service does not establish authentication. Confirm the provider, model and billing in T3.
- **Policy blocked**. Windows and macOS require the existing administrator file and effective checks above. Leave AXIOM_CODEX_PATH unset and select a trusted Codex executable in Setup. Never replace a system policy. Linux requires Python 3.10+, Bubblewrap with temporary overlay support, no existing system Codex policy, Codex CLI 0.178.0 with an existing ChatGPT login and a private, dedicated T3 home. Some Ubuntu environments restrict unprivileged user namespaces or lack the required overlay feature. Keep OS protections in place.
- **Start unconfirmed**. Inspect the original T3 service and profile. Never start a second server to recover an uncertain operation. The engine does not adopt external servers. An engine-owned server exits with the engine.

For a new workspace [configure a dedicated worker directory](m12b-setup.md) in **Connect T3 Code**. Save once and start the service separately. Reopen the window to reattach. Before stopping the service, reconcile pending operations. The two catalog entries reflect recent local model metadata. Confirm subscription and quota in T3. Wait for a known reset when quota is exhausted. An absent model, unknown policy or disputed billing must stop the affected operation. Keep local verification available.

For an existing repository, create a project, attach the local checkout and register its foreground checks. With the dedicated service ready, choose **Create T3 planning project** in project details when no T3 ID is bound. This registers a separate planning directory. If confirmation is lost, inspect the original project in T3 and enter its existing ID in Projects. New request lets you set the brief, criteria, conventions and repository grants. Inspect the proposed model, permissions and costs before authorizing a turn. Review and execution have separate permissions.

## Migration and recovery

Before updating, stop the engine and back up the entire profile privately, including associated files. Back up the independent T3 state using its own procedure. Do not move checkouts as part of installation. Axiom keeps prior snapshots until the owner removes them. Budget free space for a full database copy and migration work.

The current SQLite schema is 27. When migrating an existing older journal, the engine takes a writer reservation, snapshots the committed database including WAL state, checks the schema and integrity and renames the verified copy to `backups/v<schema>-<id>/clarifications.sqlite3`. A snapshot can contain sensitive history. A partial file cannot be used for recovery. A failed backup or migration blocks startup and leaves the prior schema intact.

1. Keep the failed profile and any WAL files together. Record the error category and version. Resolve storage or permission errors, then retry with the same installation. Never edit the schema version manually.
2. If recovery is required, stop all owners. Restore the complete verified pre-update profile to a separate private location with the matching executable. A snapshot only covers SQLite. If using a verified snapshot for the database, put it into a fresh recovery copy with the matching ancillary files and no stale WAL or shared-memory files.
3. Before resuming, check settings, profiles, projects, history, decisions, original T3 sessions, branches and PRs. A restored copy can predate acknowledged work. Reconcile all later effects before authorizing any start. Keep the failed state until recovery is confirmed.

## Size limits

Count UTF-8 bytes after formatting, including JSON escaping where applicable. These are separate boundaries. These are Axiom input, transport and evidence limits. They do not measure provider context or SQLite capacity. A diff accepted by Git can still be too large for a review.

| Boundary | Limit and consequence |
| --- | --- |
| Planning | 4,096 per bounded input, 8 KiB for the earlier rendered requests and 16 KiB for v3 and product requests |
| Worker | 4,096 each for the composed brief and joined criteria, 7,500 combined, 8 KiB in the CLI wrapper. Profile instructions have a 2,048 byte limit |
| Review | [Indexed, integrated review](m12b-review.md) up to 128 KiB rendered, 256 KiB serialized echo, subject to tighter known model context. One turn includes all files. Legacy prompts retain their original bounds |
| Patch | 1 MiB per repository. Large generated files and binary changes reach this quickly |
| Check | 32 KiB each for stdout and stderr with an explicit omission marker. The process is drained and the ordinary timeout is 300 seconds |
| T3 CLI | Ordinary streams 64 KiB, structured plan and review inspection stdout 512 KiB, list stdout 4 MiB. The thread window covers 100 messages |
| Engine IPC | A framed JSON message must be nonempty and at most 32 MiB |
| Generated product | Git command output is limited to 16 MiB, including the ZIP archive. This is separate from the native desktop installer. Source images are limited to 1 MiB and 4,096 pixels per dimension |

Plan small independently testable changes before starting. Agree on shared interfaces first, then split repositories or components by ownership. Keep the exact diff, checks and cross-component integration evidence for each reviewed revision. Regenerate evidence when it changes. A set of partial reviews cannot authorize an unreviewed combined candidate. When a packet exceeds its limit, narrow the request and produce a smaller candidate. Never discard hunks or substitute a summary for required review evidence.
