# Product contract

## From first launch to delivery

The shell opens offline with an empty project list. A setup check distinguishes Git, an available harness, a T3 connection, and optional GitHub authorization. Only actions needing a missing capability are disabled. Direct adapters remain local even when T3 happens to be connected.

1. Create a project and attach one or more local repositories. For linked work, select a target supplied by T3. Show branch, existing changes, active runs and check commands per repository.
2. Enter a request with criteria, attachments and optional constraints. Pick a [workflow](WORKFLOWS.md), or inspect the suggested one. A draft can be edited without running an agent.
3. Review a proposed plan when the selected mode requires it. Each task exposes its model, destination, dependencies, expected evidence and billing class. Display unavailable estimates honestly.
4. Follow work in the pipeline. Pause prevents new dispatch. Cancellation requests a stop and preserves recoverable work. Independent tasks may continue while a decision waits.
5. Inspect a concise result with accepted criteria, failing or skipped checks, PR links, changes and open concerns. A Git-only project can retain a candidate without publishing.

## Autonomy

| Mode | Plan | Routine work | Delivery |
| --- | --- | --- | --- |
| Assisted | Confirm | Confirm major stages | Confirm publication and merge |
| Supervised | Confirm | Continue within plan | Confirm delivery and merge |
| Autonomous (default) | Confirm complex or consequential plans | Ask only for material ambiguity, limits or missing permission | May open a preauthorized PR. Confirm merge |
| Full Autonomous | Continue within explicit policy | Same hard limits | Merge only with project opt-in and current passing gates |

A plan is complex if it creates a product, spans independent repositories, changes a shared contract with downstream impact or introduces consequential data changes. Explain the classification and allow stricter project settings. No mode authorizes new paid usage or broader permissions implicitly.

## Decision inbox

A question includes the request, affected task, blocking reason, recommended option, alternatives, consequences and a free-text answer. A visual decision includes comparable previews. Persist an answer once, tied to the exact plan or candidate revision. Expired questions explain what changed. If T3 owns a prompt that cannot be answered through a public interface, offer a link to the original thread and show the pending state until confirmed.

## Project lifecycle

Create, edit, archive, reattach and remove catalog entries. Removal cannot delete source directories, remote repositories or unfinished work. Offer a recovery path for missing folders. Multiple projects run concurrently under shared [limits](QUALITY.md).
