# Automatic verification

M12F.2 extends [quality policy](QUALITY.md) for trusted **local** repositories. T3 references stay opaque. Discovery, selection and coverage use no provider, login or network. A suggested command is data. It grants no right to run repository code.

## Repository inventory

[Discovery](../crates/infrastructure/src/discovery.rs) reads static files and local tool metadata only. It never evaluates scripts, hooks, templates or CI. The caller can cancel the blocking scan from another thread. Bound traversal to 12,000 entries, depth 16, 384 KiB per configuration, 8 MiB of configuration data and 180 suggestions. Skip generated and vendor trees, links, special files and nested checkouts. Report partial discovery when the available evidence cannot establish local checks.

Recognize Cargo and workspaces, .NET projects and solutions, JavaScript and TypeScript, npm, pnpm, yarn, bun, Python tests and mixed components. Report the manifests, locks, scripts, test roots, application traits, relative dependencies and CI sources that informed the proposals. Parse literal GitHub Actions verification steps using a restricted grammar. Dynamic matrices, wrapper commands, expressions and unsupported configurations remain partial. A matching native build and host smoke step can use a designated build output argument. Never replay a job, provision a runner, install or restore anything during discovery.

Each proposal records a stable identifier, name, origin, argument text, relative working directory, path scopes, prerequisites, compatible platforms, kind, dependencies, timeout, approval and required flag. Distinguish available checks from suggestions and missing prerequisites. A tool on PATH does not prove that dependencies are installed or that the check passes. Local checks inherit the user's permissions. Inspect commands and their underlying code before approving them.

## Acceptance checks

- [Inventory fixtures](../crates/infrastructure/tests/discovery.rs) cover multiple packages, languages, partial workflows, unsafe inputs, cancellation and the actual repository. Rust checks, documentation, JavaScript syntax and native smoke must be discoverable without a repository-name exception.
- Saving an approved profile must preserve the previous catalog and evidence. A changed script, configuration or approval must not silently authorize another effect. Old registrations keep their existing meaning.
- Show preflight, task feedback and final selection separately. Explain selected, excluded, missing and stale evidence. Preserve mandatory checks, the approved plan, every fixed repair regression and separate review. An unmeasured UI behavior is a gap.
- Exercise a duplicate declaration with successful Cargo checks. Require the relevant JavaScript failure to block delivery. Repeat the [repair fixtures](m12f1.md) offline and measure command counts without attributing simulated work to a provider. No new test generation or general AI optimization.

## Approval and execution

On adding a local checkout, leave the path field to start analysis. Review the recommended selection, including the displayed working directory, command, prerequisites and source. Expand details to edit a check, choose its kind, scope and timeout or add a custom command. Approve the selection and save. Use **Scan again** after a configuration change. A rescan or edit requires another explicit confirmation. Existing command-only registrations remain usable. Linked targets keep the existing T3 boundary.

A saved profile admits 1–32 unique invocations, with timeouts of 1–300 seconds. The command parser supplies an executable and literal arguments. There is no implicit shell. A package manager or interpreter can itself execute arbitrary code. Windows shell-only shims are identified as missing native launchers. Recommendations are static signals. A dependency directory can be incomplete, and a detached copy may lack ignored dependencies.

## Selection and evidence

- Preflight compares the frozen inputs with the local checkout and inspects selected tool and directory availability before admitting work. It produces no test receipt.
- Fast checks for one component may follow its writer. Use additions, deletions and both sides of renames to prioritize checks in supplemental suites. Include reverse dependencies, previous failures and known regressions. Unresolved dependencies, shared paths and unknown scope widen selection.
- Final review requires the approved plan and every applicable approved check, including optional choices promoted into the plan. Required checks cannot be silently waived. Reuse an existing receipt only through the original exact-vector and input checks. Preserve independent review and the entire fixed repair verifier.

Pipeline and Analytics show the profile revision, stage reasons and recorded evidence. Inbox links failed runs for inspection. Differentiate passed, failed, not run, not applicable, missing prerequisite, insufficient coverage, inconclusive and stale evidence. A UI gap is advisory unless a contract requires that check. No percentage is inferred. [ADR 033](adr/033-verification-profiles.md) describes the durable boundary.

## Worker context and corrections

The [worker composer](../crates/engine/src/execution.rs) uses stable, one-based criterion IDs from the approved input. Identical brief text can be represented once. A fixed repair retains its defect IDs and full acceptance records. Add relevant check directories and local dependency hints from the frozen profile only where they fit. These hints grant no permission or exemption. The original task, scopes and complete check set remain authoritative.

For a failed integration include the current candidate, the preceding writer’s changed files, confirmed failures and controls to preserve. Read earlier superseded results in one query to identify regressions under matching pins and commands. An older pass cannot replace a current check. For a review correction carry the reviewed revision, base, owned files, criterion decisions, confirmed findings, prior cycle count, consecutive attempts per finding and exact commands for relevant checks that passed on the reviewed revision. The bounded command list reports any omitted receipts. A shortened file list explicitly names the omitted count. Workers can still inspect the authorized checkout. Preserve the [complete independent packet](adr/026-review-context.md) on every candidate.

Use `python3 -B scripts/m12f3/compare_context.py` on Unix with the M12F.2 commit available locally and cached Cargo dependencies. It compares UTF-8 bytes captured on synthetic T3 standard input, including successive corrections replayed from their saved worker requests. No provider token or quota estimates follow from these sizes.
