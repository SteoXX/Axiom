//! Rebuild a review packet from the completed schedule. No branch name,
//! command output or worker prompt is part of the reviewer's evidence.
use super::storage;
use crate::{
    Git, SqliteJournal, candidate::changes, git, integration::Phase, parallel, planning, scheduler,
};
use axiom_engine::{
    execution,
    feature::Error,
    history::Status,
    ids::{OperationId, RunId},
    implementation::{CandidateOps, CommitId, Stage},
    inspection::{Candidate, Change, CheckResult},
    parallel::{Contribution, Failure, Pin, Pins, Sources, Vector, sources},
    planning::{Generation, Journal, Task, TaskId},
    scheduler::{Schedule, State},
};
use std::collections::{BTreeMap, BTreeSet};

async fn snapshot(db: &SqliteJournal, run: RunId) -> Result<(Schedule, Generation), Error> {
    let mut tx = db.pool.begin().await.map_err(storage)?;
    let (schedule, generation) = scheduler::load(&mut tx, run)
        .await
        .map_err(storage)?
        .ok_or(Error::Stale)?;
    planning::guard(&mut tx, &generation)
        .await
        .map_err(|_| Error::Stale)?;
    tx.commit().await.map_err(storage)?;
    if schedule.state == State::Cancelled || schedule.status() != Status::Finished {
        return Err(Error::Stale);
    }
    Ok((schedule, generation))
}

pub(crate) async fn build(
    db: &SqliteJournal,
    run: RunId,
) -> Result<(Candidate, BTreeSet<TaskId>), Error> {
    collect(db, run, None).await
}

/// A pending review already has an immutable candidate. Inspect its actual
/// commits and worker receipts without manufacturing missing Git objects.
pub(crate) async fn matches_recorded(db: &SqliteJournal, saved: &Candidate) -> bool {
    collect(db, saved.run, Some(&saved.vector))
        .await
        .is_ok_and(|(current, missing)| missing.is_empty() && &current == saved)
}

async fn collect(
    db: &SqliteJournal,
    run: RunId,
    recorded: Option<&Vector>,
) -> Result<(Candidate, BTreeSet<TaskId>), Error> {
    let (schedule, generation) = snapshot(db, run).await?;
    let approved = db
        .generation(run)
        .await
        .map_err(storage)?
        .ok_or(Error::Stale)?;
    if !approved.complete_profile()
        || approved.sequence != schedule.plan_sequence
        || approved.input != generation.input
    {
        return Err(Error::Stale);
    }
    let plan = approved.plan().ok_or(Error::Stale)?.clone();
    let tasks = &generation.plan().ok_or(Error::Stale)?.tasks;
    let pins = db.pins(run).await?.ok_or(Error::InvalidCandidate)?;
    let workspace = approved.workspace.as_ref().ok_or(Error::Stale)?;
    let scopes = schedule.approved_scopes.as_ref().ok_or(Error::Stale)?;
    if pins
        .values()
        .any(|pin| !workspace.registrations.contains(&pin.repository))
        || tasks
            .iter()
            .any(|task| scopes.get(&task.id) != Some(&task.scopes))
    {
        return Err(Error::Stale);
    }

    let mut operations = BTreeMap::new();
    let mut writers = Vec::new();
    let mut checks = vec![];
    let mut inputs = vec![];
    // Each operation is checked once. Recursively revalidating all ancestors
    // of every task would inspect the same worktrees many times per review.
    for (scheduled, task) in schedule.tasks.iter().zip(tasks) {
        let op = scheduled.operation.ok_or(Error::Stale)?;
        operations.insert(task.id.clone(), op);
        if scheduled.state == axiom_engine::scheduler::TaskState::Superseded {
            // Keep the failure in the journal. Only its replacement can
            // supply check evidence on the final vector.
            if plan.repair.is_none() || execution::writer(task).is_some() {
                return Err(Error::InvalidCandidate);
            }
            continue;
        }
        let owner = schedule.derived.get(&task.id).unwrap_or(&task.id);
        let receipt = match receipt(db, run, task, op, &pins, owner, &plan).await {
            Ok(value) => value,
            Err(Error::Storage) => return Err(Error::Storage),
            Err(error) => {
                // A failed checkout check revokes this operation and its
                // descendants even if the files are later restored.
                db.revalidate_worker(run, op).await?;
                return Err(error);
            }
        };
        if let Some(writer) = receipt.writer {
            writers.push(writer);
        }
        checks.extend(receipt.checks);
        inputs.push((receipt.inputs, receipt.sources, task));
    }
    let all = sources(&writers)?;
    for (dependencies, recorded, task) in inputs {
        let mut expected = all.clone();
        expected.retain(|repo, items| {
            items.retain(|id, _| dependencies.contains_key(id));
            !items.is_empty() && task.scopes.iter().any(|s| s.repository == *repo)
        });
        if expected != recorded {
            return Err(Error::InvalidCandidate);
        }
    }

    let result = if let Some(vector) = recorded {
        if vector.keys().ne(pins.keys()) {
            return Err(Error::InvalidCandidate);
        }
        parallel::inspect(&pins, &writers)
            .await
            .map(|()| vector.clone())
            .map_err(Failure::Invalid)
    } else {
        parallel::compose(&pins, &writers).await
    };
    let vector = match result {
        Ok(vector) => vector,
        Err(Failure::Conflict { .. }) => return Err(Error::InvalidCandidate),
        Err(Failure::Invalid(error)) => {
            for op in operations.values().filter(|op| {
                !schedule.tasks.iter().any(|t| {
                    t.operation == Some(**op)
                        && t.state == axiom_engine::scheduler::TaskState::Superseded
                })
            }) {
                if !db.revalidate_worker(run, *op).await? {
                    return Err(Error::InvalidCandidate);
                }
            }
            return Err(error);
        }
    };
    let mut changes = BTreeMap::new();
    for (id, pin) in &pins {
        if vector[id] != pin.base {
            changes.insert(
                *id,
                change(pin, &vector[id], &writers, &schedule.derived).await?,
            );
        }
    }
    if recorded.is_some() {
        // change() read the complete base..tip history and patch from Git.
        // Every contributing commit must still be in the recorded history.
        if writers.iter().any(|w| {
            !changes
                .get(&w.repository)
                .is_some_and(|c| c.commits.contains(&w.candidate.sha))
        }) {
            return Err(Error::InvalidCandidate);
        }
        parallel::inspect(&pins, &writers).await?;
    }
    if changes.values().all(|change| change.diff.is_empty()) {
        return Err(Error::NoChanges);
    }
    let missing = current_checks(&mut checks, &vector, &plan.tasks);
    let candidate = Candidate {
        run,
        sequence: schedule.sequence,
        input: approved.input,
        plan,
        vector,
        operations,
        changes,
        checks,
    };
    let mut tx = db.pool.begin().await.map_err(storage)?;
    super::journal::guard(&mut tx, &candidate).await?;
    tx.commit().await.map_err(storage)?;
    Ok((candidate, missing))
}

struct Receipt {
    inputs: BTreeMap<TaskId, OperationId>,
    sources: Sources,
    writer: Option<Contribution>,
    checks: Vec<CheckResult>,
}

async fn receipt(
    db: &SqliteJournal,
    run: RunId,
    task: &Task,
    op: OperationId,
    pins: &Pins,
    owner: &TaskId,
    plan: &axiom_engine::planning::review::Plan,
) -> Result<Receipt, Error> {
    let record = db.integration(op).await?.ok_or(Error::Stale)?;
    if !db.inputs_current(run, &record).await?
        || task
            .dependencies
            .iter()
            .any(|id| !record.inputs.contains_key(id))
    {
        return Err(Error::Stale);
    }
    let mut suite = record.suite.ok_or(Error::InvalidCandidate)?;
    if suite.stale
        || suite.pins.len() != task.scopes.len()
        || task.scopes.iter().any(|s| {
            !pins.contains_key(&s.repository)
                || suite.pins.get(&s.repository) != pins.get(&s.repository)
        })
    {
        return Err(Error::InvalidCandidate);
    }
    parallel::check_copies(&suite).await?;
    let (writer, durations) = if let Some(scope) = execution::writer(task) {
        let worker = db.worker_run(op).await?.ok_or(Error::Stale)?;
        let work = worker
            .implementation
            .as_ref()
            .ok_or(Error::InvalidCandidate)?;
        let candidate = work.candidate.as_ref().ok_or(Error::InvalidCandidate)?;
        let evidence = work.evidence.as_ref().ok_or(Error::InvalidCandidate)?;
        if record.phase != Phase::Writing
            || work.stage != Stage::Passed
            || !suite.commands.is_empty()
            || !suite.evidence.is_empty()
            || !evidence.passed_in(&worker)
            || suite.vector[&scope.repository].as_str() != worker.base
            || !execution::permitted_files(&scope.write, &candidate.files)
            || task
                .checks
                .iter()
                .any(|c| c.repository != scope.repository || c.command != work.request.command)
        {
            return Err(Error::InvalidCandidate);
        }
        Git.check_copy(&worker, &candidate.sha).await?;
        // A writer checks its own new commit alongside its pinned inputs.
        suite.vector.insert(scope.repository, candidate.sha.clone());
        let durations = vec![evidence.duration_ms; task.checks.len()];
        (
            Some(Contribution {
                task: task.id.clone(),
                repository: scope.repository,
                candidate: candidate.clone(),
                session: worker.binding.clone().ok_or(Error::Uncertain)?,
                run: worker,
            }),
            durations,
        )
    } else {
        if record.phase != Phase::Passed
            || !plan.matches_suite(task, &suite.commands)
            || !suite.passed()
        {
            return Err(Error::InvalidCandidate);
        }
        (None, suite.evidence.iter().map(|e| e.duration_ms).collect())
    };
    let executed = if writer.is_some() {
        &task.checks
    } else {
        &suite.commands
    };
    let checks = executed
        .iter()
        .zip(durations)
        .map(|(check, duration_ms)| CheckResult {
            owner: owner.clone(),
            check: check.clone(),
            vector: suite.vector.clone(),
            exit: 0,
            duration_ms,
        })
        .collect();
    Ok(Receipt {
        inputs: record.inputs,
        sources: suite.sources,
        writer,
        checks,
    })
}

fn current_checks(
    checks: &mut Vec<CheckResult>,
    vector: &Vector,
    tasks: &[Task],
) -> BTreeSet<TaskId> {
    // A check only sees repositories in its grant. Changes to any of those
    // inputs invalidate the whole receipt, even for a command in another repo.
    let mut seen = BTreeSet::new();
    checks.reverse();
    checks.retain(|c| {
        c.vector.iter().all(|(id, sha)| vector.get(id) == Some(sha))
            && seen.insert((
                c.owner.clone(),
                c.check.repository,
                c.check.criterion,
                c.check.command.clone(),
            ))
    });
    checks.reverse();
    tasks
        .iter()
        .filter(|task| {
            task.checks.iter().any(|check| {
                !checks
                    .iter()
                    .any(|c| c.owner == task.id && c.check == *check)
            })
        })
        .map(|task| task.id.clone())
        .collect()
}

async fn change(
    pin: &Pin,
    tip: &CommitId,
    writers: &[Contribution],
    derived: &BTreeMap<TaskId, TaskId>,
) -> Result<Change, Error> {
    let dir = pin.path()?;
    let (files, diff) = match changes(dir, pin.base.as_str(), tip.to_string()).await {
        Ok(patch) => (patch.files, patch.diff),
        Err(Error::NoChanges) => {
            // A repair may undo every edit in this repository. Retain the
            // actual commits and vector for verification of the full batch.
            let tree = |id: &CommitId| format!("{id}^{{tree}}");
            if git::line(dir, &["rev-parse", "--verify", &tree(&pin.base)]).await?
                != git::line(dir, &["rev-parse", "--verify", &tree(tip)]).await?
            {
                return Err(Error::InvalidCandidate);
            }
            (Vec::new(), String::new())
        }
        Err(error) => return Err(error),
    };
    let history = git::line(
        dir,
        &[
            "rev-list",
            "--topo-order",
            "--reverse",
            &format!("{}..{}", pin.base, tip),
            "--",
        ],
    )
    .await?;
    let commits = history
        .lines()
        .map(|line| CommitId::try_from(line.to_owned()).map_err(|_| Error::InvalidCandidate))
        .collect::<Result<Vec<_>, _>>()?;
    // The approved task order need not be topological. A later edit to an
    // already changed file belongs to its last actual writer.
    let affected: BTreeSet<_> = files.into_iter().collect();
    let mut owners = BTreeMap::new();
    for commit in &commits {
        if let Some(writer) = writers
            .iter()
            .find(|w| w.repository == pin.repository.id && w.candidate.sha == *commit)
        {
            let owner = derived.get(&writer.task).unwrap_or(&writer.task);
            for file in &writer.candidate.files {
                if affected.contains(file) {
                    owners.insert(file.clone(), owner.clone());
                }
            }
        }
    }
    if owners.len() != affected.len() {
        return Err(Error::InvalidCandidate);
    }
    Ok(Change {
        base: pin.base.clone(),
        diff,
        owners,
        commits,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_engine::{
        catalog::{Registration, Repository, Target},
        clarification::{ProjectId, ThreadId, TurnId},
        feature::{AgentStatus, Binding, Phase as WorkerPhase, Worktrees},
        ids::RepositoryId,
    };
    use std::{fs, path::Path};

    #[test]
    fn checks_require_the_current_revision_of_every_scoped_repository() {
        let own = RepositoryId::new();
        let other = RepositoryId::new();
        let task: Task = serde_json::from_value(serde_json::json!({
            "id": "test", "project": RunId::new(), "role": "Verifier", "target": "Local",
            "title": "Check", "objective":"Check", "outputs":["Result"],
            "dependencies":[], "capabilities":["Read","Check"],
            "scopes":[{"repository":own,"read":["."],"write":[]},{"repository":other,"read":["."],"write":[]}],
            "checks":[{"repository":own,"command":"git ls-files","criterion":1}]
        })).unwrap();
        let sha = |c: &str| CommitId::try_from(c.repeat(40)).unwrap();
        let mut vector = Vector::from([(own, sha("1")), (other, sha("2"))]);
        let mut result = CheckResult {
            owner: task.id.clone(),
            check: task.checks[0].clone(),
            vector: vector.clone(),
            exit: 0,
            duration_ms: 5,
        };
        let mut checks = vec![result.clone()];
        vector.insert(other, sha("3"));
        assert_eq!(
            current_checks(&mut checks, &vector, std::slice::from_ref(&task)),
            [task.id.clone()].into()
        );
        assert!(checks.is_empty());
        result.vector.clone_from(&vector);
        checks.push(result.clone());
        result.duration_ms = 9;
        checks.push(result.clone());
        vector.insert(RepositoryId::new(), sha("4"));
        assert!(current_checks(&mut checks, &vector, &[task]).is_empty());
        assert_eq!(checks, [result]);
    }

    async fn edit(root: &Path, pin: &Pin, base: &CommitId, id: &str) -> Contribution {
        let mut run = pin.writer(root, base.clone()).unwrap();
        Git.create(&run).await.unwrap();
        let project = ProjectId::parse(&run.id.to_string()).unwrap();
        let session = Binding {
            measurement: None,
            project,
            thread: ThreadId::try_from(run.id.to_string()).unwrap(),
            turn: TurnId("turn".into()),
            status: AgentStatus::Completed,
            dispositions: Default::default(),
        };
        run.phase = WorkerPhase::Bound;
        run.project = Some(project);
        run.binding = Some(session.clone());
        let file = run.path.join("caffè latte");
        if id == "revert" {
            fs::remove_file(file).unwrap();
        } else {
            fs::write(file, id).unwrap();
        }
        Contribution {
            task: id.to_owned().try_into().unwrap(),
            repository: pin.repository.id,
            candidate: Git.commit(&run).await.unwrap(),
            session,
            run,
        }
    }

    #[tokio::test]
    async fn final_diff_attributes_last_real_edit_to_original_owner_and_excludes_dirty_source() {
        let tmp = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(tmp.path()).unwrap();
        let path = root.join("Città di prova");
        fs::create_dir(&path).unwrap();
        git::git(&path, &["init", "-b", "main"]).await.unwrap();
        git::git(
            &path,
            &[
                "-c",
                "user.name=Axiom",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "--no-gpg-sign",
                "--allow-empty",
                "-m",
                "base",
            ],
        )
        .await
        .unwrap();
        let pin = parallel::pin(&Repository {
            id: RepositoryId::new(),
            registration: Registration {
                profile: None,
                target: Target::Local(path.clone()),
                base: "main".into(),
                checks: vec!["git ls-files".into()],
            },
        })
        .await
        .unwrap();
        fs::write(path.join("caffè latte"), "uncommitted source").unwrap();
        let first = edit(&root, &pin, &pin.base, "initial").await;
        let fix = edit(&root, &pin, &first.candidate.sha, "correction").await;
        let tip = &fix.candidate.sha;
        let owner: TaskId = "reviewed".to_owned().try_into().unwrap();
        let derived = [(fix.task.clone(), owner.clone())].into();
        let result = change(&pin, tip, &[fix.clone(), first.clone()], &derived)
            .await
            .unwrap();
        assert_eq!(result.commits, [first.candidate.sha.clone(), tip.clone()]);
        assert_eq!(result.owners["caffè latte"], owner);
        assert!(result.diff.contains("+correction"));
        assert!(!result.diff.contains("uncommitted source"));
        assert_eq!(
            fs::read_to_string(path.join("caffè latte")).unwrap(),
            "uncommitted source"
        );
        assert_eq!(
            change(&pin, tip, &[], &derived).await,
            Err(Error::InvalidCandidate)
        );

        let revert = edit(&root, &pin, &first.candidate.sha, "revert").await;
        let reverted = change(
            &pin,
            &revert.candidate.sha,
            &[first.clone(), revert.clone()],
            &derived,
        )
        .await
        .unwrap();
        assert_eq!(reverted.base, pin.base);
        assert_eq!(
            reverted.commits,
            [first.candidate.sha, revert.candidate.sha]
        );
        assert!(reverted.owners.is_empty() && reverted.diff.is_empty());
    }
}
