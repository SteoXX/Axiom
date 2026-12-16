# Contributing to Axiom

Choose an open issue from the [dependency map](docs/ROADMAP.md). Check its live GitHub blockers and coordinate overlapping work. A milestone can contain parallel work. Its number alone does not determine readiness.

## A focused pull request

- Branch from the intended base, for example `feat/1-desktop-shell`. Keep unrelated refactors separate.
- Explain the observable result and link the issue with `Closes #<number>` only when all criteria are satisfied.
- Include a failing path and the relevant test output. UI changes need a screenshot or brief recording, keyboard checks and both locales. For live runs use disposable repositories and synthetic data.
- Include effective limits, adapter version and candidate commit where relevant. Report untested systems explicitly. Do not publish private paths, raw conversations or credentials.
- Update the linked specification when behavior changes. Discuss changes to remote execution, billing, release gates or persistence in a short [ADR](docs/adr/README.md).

Run `python3 scripts/check_docs.py` to check local links in tracked Markdown files. Start with [the test plan](docs/TESTING.md). The initial repository is a specification. Issue #1 establishes the build commands and prerequisite versions. Issue #2 turns those checks into native CI.

## Review standard

Review the current head against the acceptance criteria. Separate reproducible defects from preferences. A request to change code should include observed behavior, impact and a way to verify the fix. Recheck the integrated result after a change. No automatic release or merge follows from a successful review.

## License

Contributions are accepted under the repository's [Apache-2.0 license](LICENSE).
