# Dedicated worker setup for an installed desktop

[Issue #82](https://github.com/SteoXX/Axiom/issues/82) · [Decision](adr/027-desktop-worker.md)

## Ubuntu

1. Open Axiom from the application menu. In Overview or Settings open **Setup and diagnostics → Connect T3 Code**. Check Git, T3 Code 0.1.16, Python 3.10+ and Bubblewrap with temporary overlay support under /usr/bin, Codex CLI 0.178.0 and your existing ChatGPT sign-in. Keep system policies in place. Axiom cannot install missing tools or sign you in.
2. On a new workspace accept the proposed private sibling of the Axiom data folder or supply an unused absolute directory in a trusted existing parent. Keep it separate from Axiom, T3, Codex and your projects. An existing empty folder must belong to you and have mode 0700. Keep executable fields blank for automatic discovery on PATH and in ~/.local/bin, or enter absolute paths to trusted launchers. Keep the name `codex` for the Codex launcher, including npm symlinks.
3. Choose **Create private profile and save paths**. This creates a marker and a private, create-only `worker-v1.json` in the Axiom profile. It does not start a server. Keep both directories with your backups. The saved paths are fixed. To override a launcher for a new engine use `AXIOM_T3_PATH` or `AXIOM_CODEX_PATH`. The latter prepends its directory to the service PATH. Overrides are never automatically copied to disk. A configured `T3CODE_HOME` must match the saved path. Existing explicitly configured environments can still use their original service without saving. Never switch profiles to retry an operation.
4. Resume the engine if paused. Choose **Start dedicated T3 service**. The loopback server and its descendants can access this machine. This action checks the existing login, versions, policy and process receipt. It requests no turn. A linked Codex login file must reference a regular file. Bubblewrap mounts that target read-only. This [launcher](../scripts/serve_workers.py) is a policy mechanism, not a sandbox for untrusted projects.
5. Close and reopen the window to reconnect. Use **Check again** after a change or an uncertain receipt. Never retry a start automatically. Inspect and reconcile any pending operation first. **Stop dedicated T3 service** affects only the engine-owned child. It cannot revoke a submitted turn. Quitting the engine also drains local activity and ends that service. A new engine needs explicit start consent.

The two model rows reflect visible slug and effort pairs in local Codex metadata, limited to an 8 MiB regular cache file modified within 24 hours. An absent, stale, malformed or ambiguous cache is unverified. A listed pair does not establish entitlement, login, available quota or price. Check these in T3 before authorizing work. Respect a reported quota reset or ask when timing is unknown. A launch still requires project policy, availability and a compatible grant.

## Recover an existing default session

Without a saved worker profile or home override, the Linux engine can inspect an initialized default T3 home during startup and Inbox reconciliation. It allows only read operations through the original T3 CLI under a read-only Bubblewrap mount. No new turn or server start is enabled on that home. An absent environment, unsupported isolation or failed probe can leave status unverified. Keep the original server available and inspect the original session in T3 if necessary. Never switch profiles to retry work.

Save and start refuse worker directories under registered checkouts, symlink aliases and Git worktrees. A prior completed standalone candidate awaiting Git revalidation does not prevent setup or stop. Unresolved provider work and active scheduled leases still block these changes.

## Windows and macOS

Open **Connect T3 Code**. Follow the [native prerequisites and limits](m12e-native.md#native-prerequisites). Choose a new private sibling and trusted native executables. Leave AXIOM_CODEX_PATH unset. Create the profile once. Saving requires no administrator policy, login or server. Keep that folder and its permissions for recovery.

Only an existing verified administrator policy enables the separate start action. Axiom checks the existing login, pins the selected Codex path in the private T3 instance and verifies the new loopback process. T3 may check the account with the provider. Wait for T3 to report a personal ChatGPT subscription with available native quota and choose **Check again**. Missing, stale or managed account evidence blocks new work even if the service is running. There is no system policy installer. Do not edit the private settings or switch homes. Reopen the window to reattach. Reconcile unresolved work before stopping the owned service. A new engine needs explicit start consent. An initialized default home with a runtime record supports bounded original-session queries without authorizing a start. No read-only filesystem overlay is available there.

## Deterministic verification

Run the following offline from a checkout. The last case additionally requires working Linux Bubblewrap temporary overlays and no system Codex policy. It starts synthetic commands, never a provider.

```sh
cargo test --locked --offline -p axiom-providers --lib cli::service
cargo test --locked --offline -p axiom-background --test process setup_
cargo test --locked --offline -p axiom-background --lib setup
cargo test --locked --offline -p axiom-desktop setup
cargo test --locked --offline -p axiom-background --test setup -- --include-ignored
```

Check a fresh profile, a path containing spaces and Unicode, permissions, refusal of unrelated files and links, concurrent saves, malformed overrides, login refusal, credential preservation, live PID receipt, detach, stale stop and explicit shutdown. These tests do not establish native installation or provider interoperability.

## Connect an existing local project

In **Projects**, create or select an active project, register the local repositories and save any edits. If you already have a planning project in the same T3 environment, enter its ID manually and save. Otherwise, with a verified dedicated worker and a resumed engine, choose **Create T3 planning project** in project details. This is available for idle projects with at least one local repository, no linked targets and no existing T3 binding.

The engine registers a new empty directory inside the private Axiom profile. It sends no checkout and requests no turn. On success the catalog stores the returned UUID. The private directory persists as the project-specific registration intent. If a response is lost, refresh Projects and inspect the original `Axiom-<project UUID>` project in T3. Enter its ID manually if missing. Never delete the directory to force another attempt. The [offline process test](../crates/background/tests/setup.rs) covers unavailable service, stale catalog, successful registration and lost acknowledgement.
