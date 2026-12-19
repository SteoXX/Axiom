# Working on Axiom

These instructions apply to contributors and coding agents building Axiom. Product agent profiles are described separately in [docs/AGENTS.md](docs/AGENTS.md).

## Start with a bounded change

1. Read the selected issue, its linked specification, [roadmap](docs/ROADMAP.md) and applicable [decisions](docs/adr/README.md). Check live blockers. When starting from an empty workspace, follow [#1](https://github.com/SteoXX/Axiom/issues/1).
2. Inspect the current branch, user edits and existing build instructions. Work from the intended base. Keep changes scoped to the issue and preserve unrelated edits.
3. Write down the observable acceptance checks. Ask only when a missing decision affects behavior, permissions, cost or irreversible work. Prefer a small working path over speculative abstractions.
4. Implement and test the behavior including its failure path. Open a focused PR when authorized. Link the issue, checks, candidate SHA and remaining limitations. Do not equate opening a PR with approval to merge it.

## Engineering rules

- This is a new Rust 2024 application. Keep domain logic independent of Dioxus, SQLite and provider SDKs. Start with the workspace in [architecture](docs/ARCHITECTURE.md). Add dependencies for a concrete use case.
- Use typed IDs and errors across boundaries. Avoid blocking the UI executor. Own child processes, cancellation and pending tasks explicitly. No network calls or provider login during ordinary tests.
- M9 is on hold. Use T3 Code exclusively for all provider access and AI turns. Keep deterministic local checks available offline. Preserve adapter ports without adding direct fallback. Linked targets always require T3 Code. Never add an Axiom remote runner, remote shell transport, host discovery, pairing, tunnel or fallback to another machine.
- Persist intent before external effects. On uncertain completion, inspect the original session, branch or PR. Avoid blind retries. Bind evidence to the exact candidate revision.
- Preserve the user's checkout. Never delete an unowned worktree or discard uncommitted changes. A project removal only changes the Axiom catalog.
- Keep provider material in the OS credential store. Exclude machine-specific paths, personal data and raw conversations from published evidence. A paid API fallback needs explicit approval.
- Localize desktop strings in English and Italian. Keep code, documentation and GitHub work items in English. Provide accessible keyboard and textual equivalents for graph interactions.

## Development and live qualification

For every new live qualification that launches agents through Axiom, including T3 Code, require GPT-6.2 Sol Medium (`gpt-6.2-sol`, `medium`) for planning and GPT-6.1 Terra High (`gpt-6.1-terra`, `high`) for implementation, review, fixes and every other role. Verify the exact pair in the available catalog without probe turns. Stop only the affected check on a mismatch, unsupported route or uncertain billing. Never substitute a model, effort or paid API. Keep product preferences, development agents and historical evidence independent of this test policy. Do not compare with direct Codex unless essential to diagnose a specific problem. Explain the need before starting.

M10 has at most five real T3 turns across all issues, retries, restarts and revisions. Use a separate M10 ledger. The historical M8 allowance cannot be transferred or reset. Use deterministic fixtures, mocks and replay first. Skip unnecessary turns and previously verified scenarios. Count continuations and uncertain starts. Record roles, requested and observed models, reasoning and available usage with units. Mark missing data unknown. Follow the [shared ledger procedure](docs/TESTING.md#live-qualification-budget).

## Verification and handoff

Before Cargo exists, validate changed references and issue links. Once the workspace exists, use the commands in [testing](docs/TESTING.md). Record the command, outcome and any skipped live checks honestly. A fake provider cannot demonstrate interoperability.

Use [axiom-rust](.agents/skills/axiom-rust/SKILL.md) for Rust changes and [axiom-acceptance](.agents/skills/axiom-acceptance/SKILL.md) for review and qualification. Update the relevant spec and add an ADR when an architectural boundary changes. Work out of the existing issue graph rather than creating duplicate work.
