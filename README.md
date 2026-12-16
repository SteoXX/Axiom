# Axiom

**A desktop software factory for Linux, Windows and macOS.** Give Axiom a brief, answer the decisions that matter and inspect the tested change before delivery.

> **Planning stage.** This repository contains the product specification and implementation backlog. There is no runnable desktop build yet. [Start with the workspace](https://github.com/SteoXX/Axiom/issues/1) or [review the interface direction](https://github.com/SteoXX/Axiom/issues/3).

Axiom will coordinate existing coding agents. A small bug may need one agent and a regression test. A feature spanning an API and a client can start with one shared contract, branch into independent worktrees and converge on a single tested candidate.

## What the first delivery must prove

1. Give the desktop a scoped change in an existing repository.
2. Run a real agent through T3 Code, with a durable place to answer questions.
3. Inspect the integrated diff and the checks for its exact commit.
4. Open one authorized pull request and recover it after an interrupted response.

[Track the first delivery](https://github.com/SteoXX/Axiom/issues/9) · [All milestones](https://github.com/SteoXX/Axiom/milestones) · [Issue map](docs/ROADMAP.md)

## Execution boundaries

Local work can use T3 Code or, once implemented, direct harness adapters. **Only a connected T3 Code environment may run agents on another machine.** Axiom does not pair machines, install remote workers or silently reroute a remote task to a local provider.

The local engine can keep running after the window closes. Powering off the coordinating computer suspends Axiom scheduling. Only work already handed to a still-running T3 environment may continue there.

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
