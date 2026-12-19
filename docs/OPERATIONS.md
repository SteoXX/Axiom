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
| Confirm provider account, cost and quota | Check in T3 | Check in T3 | Check in T3 |
| Start dedicated local T3 service from Setup | Explicit consent and prerequisites below | Blocked | Blocked |
| New profiled planning | Dedicated policy required | Blocked | Blocked |
| New profiled worker or fix | Dedicated policy required | Blocked | Blocked |
| Independent AI review | Dedicated policy required | Blocked | Blocked |
| Linked execution | T3 handoff only | T3 handoff only | T3 handoff only |

Intel Mac has no candidate. It needs a separate native build and installation campaign. The worker restriction also applies there. A Windows Server run does not qualify Windows 11.

## Troubleshooting

Open **Settings → Setup and diagnostics**. On a new profile these checks also appear in Overview. Record the displayed versions, platform, engine state, most recent failure category and the operation that failed. Do not send profile files, paths, command output, conversations, receipts or credentials. **Check again** repeats discovery without sending a turn.

- **Engine unavailable**. Check free space and owner access to the profile. A second client must speak IPC version 8. If an earlier owner is running, quit it from its original installation and environment. Do not delete the lock, force a restart or switch profiles to retry work.
- **Git unavailable**. Install Git separately and ensure the graphical session can find it. Repository checks also need the project's own toolchain. **Run missing checks** on a completed local candidate can run an authorized verifier offline. It cannot start a writer, reviewer or correction.
- **CLI missing**. Make the T3 Code 0.1.16 launcher available on PATH or set an absolute `AXIOM_T3_PATH`. After changing the environment quit the engine and reopen Axiom. A running service does not establish authentication. Confirm the provider, model and billing in T3.
- **Policy blocked**. Public T3 service controls cannot attest restrictions on the provider's nested delegation on Windows or macOS. Linux requires Python 3.10+, Bubblewrap with temporary overlay support, no existing system Codex policy, Codex CLI 0.178.0 with an existing ChatGPT login and a private, dedicated T3 home. Some Ubuntu environments restrict unprivileged user namespaces or lack the required overlay feature. Keep OS protections in place.
- **Start unconfirmed**. Inspect the original T3 service and profile. Never start a second server to recover an uncertain operation. The engine does not adopt external servers. An engine-owned server exits with the engine.

For a new isolated Linux workspace launch the installed application with `T3CODE_HOME="$HOME/.axiom-t3" axiom-desktop` using an unused location outside the Axiom and normal T3 profiles. Keep this environment for every launch. Open **Connect T3 Code** and explicitly start the dedicated service. No repository script is needed. A verified receipt only clears the worker policy check. Project grants, a compatible profile, execution consent and authorization still apply. No direct or alternate-machine route is available.

## Migration and recovery

Before updating, stop the engine and back up the entire profile privately, including associated files. Back up the independent T3 state using its own procedure. Do not move checkouts as part of installation. Axiom keeps prior snapshots until the owner removes them. Budget free space for a full database copy and migration work.

The current SQLite schema is 24. When migrating an existing older journal, the engine takes a writer reservation, snapshots the committed database including WAL state, checks the schema and integrity and renames the verified copy to `backups/v<schema>-<id>/clarifications.sqlite3`. A snapshot can contain sensitive history. A partial file cannot be used for recovery. A failed backup or migration blocks startup and leaves the prior schema intact.

1. Keep the failed profile and any WAL files together. Record the error category and version. Resolve storage or permission errors, then retry with the same installation. Never edit the schema version manually.
2. If recovery is required, stop all owners. Restore the complete verified pre-update profile to a separate private location with the matching executable. A snapshot only covers SQLite. If using a verified snapshot for the database, put it into a fresh recovery copy with the matching ancillary files and no stale WAL or shared-memory files.
3. Before resuming, check settings, profiles, projects, history, decisions, original T3 sessions, branches and PRs. A restored copy can predate acknowledged work. Reconcile all later effects before authorizing any start. Keep the failed state until recovery is confirmed.

## Size limits

Count UTF-8 bytes after formatting, including JSON escaping where applicable. These are separate boundaries. A diff accepted by Git can still be too large for a review.

| Boundary | Limit and consequence |
| --- | --- |
| Planning | 4,096 per bounded input, 8 KiB for the earlier rendered requests and 16 KiB for v3 and product requests |
| Worker | 4,096 each for the composed brief and joined criteria, 7,500 combined, 8 KiB in the CLI wrapper. Profile instructions have a 2,048 byte limit |
| Review | 16 KiB for a feature, 32 KiB for a new product, including plan, checks, prior evidence and escaped patch. Oversize input is rejected before launch |
| Patch | 1 MiB per repository. Large generated files and binary changes reach this quickly |
| Check | 32 KiB each for stdout and stderr with an explicit omission marker. The process is drained and the ordinary timeout is 300 seconds |
| T3 CLI | Ordinary streams 64 KiB, structured plan and review inspection stdout 512 KiB, list stdout 4 MiB. The thread window covers 100 messages |
| Engine IPC | A framed JSON message must be nonempty and at most 32 MiB |
| Generated product | Git command output is limited to 16 MiB, including the ZIP archive. This is separate from the native desktop installer. Source images are limited to 1 MiB and 4,096 pixels per dimension |

Plan small independently testable changes before starting. Agree on shared interfaces first, then split repositories or components by ownership. Keep the exact diff, checks and cross-component integration evidence for each reviewed revision. Regenerate evidence when it changes. A set of partial reviews cannot authorize an unreviewed combined candidate. When a packet exceeds its limit, narrow the request and produce a smaller candidate. Never discard hunks or substitute a summary for required review evidence.
