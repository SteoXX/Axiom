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
