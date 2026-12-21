# Axiom

**A desktop software factory for Linux, Windows and macOS.** Give Axiom a brief, answer the decisions that matter and inspect the tested change before delivery.

**Desktop alpha.** Register repositories, draft requests, follow scheduled tasks in Pipeline and answer decisions in Inbox. Changes & delivery groups the selected attempt's patch, checks, review and publication state. [See the running desktop in English and Italian](docs/design/alpha/README.md).

With a registered local T3 Code project and an authorized Codex account, [generate a plan](docs/WORKFLOWS.md#review-a-local-plan), resolve questions in Inbox, edit task dependencies and review the exact revision. Plan approval and execution consent are separate. Start a supported schedule from Plan review or use the [local implementation workflow](docs/WORKFLOWS.md#one-local-implementation). Review the exact candidate before authorizing publication. The [M3 and M4 qualification report](docs/qualification-m3-m4.md) includes native screenshots, a real plan and the limits of the checks.

For an internal build without Cargo, see [native installation](docs/INSTALL.md) and [operating limits and recovery](docs/OPERATIONS.md).

For development, [install the native prerequisites](docs/TESTING.md#prerequisites), then run these commands from the repository root.

```sh
cargo build --workspace --locked
cargo run --locked -p axiom-desktop
```

To test just the engine without desktop libraries, run `cargo test --locked -p axiom-engine`.

Axiom will coordinate existing coding agents. A small bug may need one agent and a regression test. A feature spanning an API and a client can start with one shared contract, branch into independent worktrees and converge on a single tested candidate.

[Get started on Ubuntu](docs/GETTING_STARTED.md) · [M12C workflow audit](docs/m12c.md)

## First delivery workflow

1. Give the desktop a scoped change in an existing repository.
2. Run a real agent through T3 Code, with a durable place to answer questions.
3. Inspect the integrated diff and the checks for its exact commit.
4. Open one authorized pull request and recover it after an interrupted response.

[First delivery](https://github.com/SteoXX/Axiom/issues/9) · [All milestones](https://github.com/SteoXX/Axiom/milestones) · [Issue map](docs/ROADMAP.md)

## Execution boundaries

Axiom uses T3 Code exclusively for provider access and agent turns. Direct integrations are on hold for M9. Local deterministic checks work offline. **Only a connected T3 Code environment may run agents on another machine.** Axiom does not pair machines, install remote workers or silently reroute a remote task to a local provider.

Closing the window leaves the local engine running. Open Axiom again with the same profile to reconnect. Use **Settings → Pause all starts** to hold new work, or **Quit Axiom** to pause and stop the engine. After a full quit, use **Resume all starts** to restore admission. See [desktop lifecycle](docs/TESTING.md#background-engine). Powering off the coordinating computer suspends Axiom scheduling. Only work already handed to a still-running T3 environment may continue there.

## Explore the design

| Interest | Start here |
| --- | --- |
| Product | [Vision](docs/VISION.md) · [User journeys](docs/PRODUCT.md) · [Workflows](docs/WORKFLOWS.md) · [Interface](docs/DESIGN.md) |
| Engineering | [Architecture](docs/ARCHITECTURE.md) · [Domain](docs/DOMAIN.md) · [Decisions](docs/adr/README.md) |
| Execution | [Orchestration](docs/ORCHESTRATION.md) · [Providers](docs/PROVIDERS.md) · [Agent profiles](docs/AGENTS.md) |
| Validation | [Quality policy](docs/QUALITY.md) · [Testing](docs/TESTING.md) · [Benchmarks](docs/BENCHMARKS.md) |
| Contributions | [Contributor guide](CONTRIBUTING.md) · [Coding agent instructions](AGENTS.md) · [Roadmap](docs/ROADMAP.md) |

## License

[Apache License 2.0](LICENSE)
