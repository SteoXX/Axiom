# Vision

A developer should be able to submit a piece of work, leave the desk and return to either a verified change or a short decision with the information to resolve it. Axiom owns the development plan and evidence. Existing harnesses own the coding session.

## Product principles

- Minimize active human minutes for a correct result. Count interruptions and rework, including maintenance of the automation itself.
- Select the smallest useful team. Start sequentially and split independent work only when the expected saving exceeds coordination and integration time.
- Make the result inspectable. Link each criterion to its check, candidate, finding and resolution.
- Preserve user control. Pause, cancel and explain consequences. Distinguish an unknown outcome from a failure.
- Keep local state local. Show which external provider receives work, where it runs and whether it can incur a charge.

## Scope

The initial audience is an individual developer managing multiple Git projects. Native desktop builds, local persistence, a local background engine and an optional T3 connection form the deployment model. GitHub is the first hosted forge. Git-only work can finish with a reviewed local candidate.

Building a general-purpose IDE, remote execution network, model-serving platform, mandatory hosted account or an asset generation service is outside the first release. Design decisions can use supplied images and supported mockups. Keep future media tools optional.

## Decision points

[First verified PR](https://github.com/SteoXX/Axiom/issues/9) tests usefulness before expansion. [Desktop alpha](https://github.com/SteoXX/Axiom/issues/25) tests recovery and independent parallel work. [Release qualification](BENCHMARKS.md) measures whether automation earns its cost.
