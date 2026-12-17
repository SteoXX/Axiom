//! Translate an admitted local task into the existing, journalled M2 path.
//! The caller owns the operation journal and the provider, never the view.
use crate::{
    catalog::{Registration, Target},
    feature::{AgentStatus, Error, Feature, FeatureThreads, Journal, Phase, Run, Worktrees},
    implementation::{CandidateOps, Request, Stage, inspect_local},
    planning::{Generation, Task},
    scheduler::{Launch, Observation},
};
use std::path::Path;

/// A scheduled adapter binds every start to the pool that supplied the
/// grant. An ordinary local feature adapter has no such launch authority.
pub trait WorkerThreads: FeatureThreads {
    fn for_grant(self, launch: &Launch) -> Self;
}

/// One checked writer. A graph with prerequisites needs an integration adapter.
pub fn local_writer(g: &Generation) -> Option<(&Task, &Registration)> {
    let [task] = g.plan()?.tasks.as_slice() else {
        return None;
    };
    let [scope] = task.scopes.as_slice() else {
        return None;
    };
    let check = task.checks.first()?;
    if scope.write.is_empty()
        || task
            .checks
            .iter()
            .any(|c| c.repository != scope.repository || c.command != check.command)
    {
        return None;
    }
    let repo = &g
        .workspace
        .as_ref()?
        .registrations
        .iter()
        .find(|r| r.id == scope.repository)?
        .registration;
    matches!(repo.target, Target::Local(_)).then_some((task, repo))
}

pub fn request(g: &Generation, task: &Task) -> Result<Request, Error> {
    let [scope] = task.scopes.as_slice() else {
        return Err(Error::InvalidInput);
    };
    let repo = g
        .input
        .repositories
        .iter()
        .find(|r| r.id == scope.repository)
        .ok_or(Error::InvalidInput)?;
    let brief = format!(
        "Request context: {}\nTask {}: {}\n{}\nExpected output: {}\nConventions: {}\nRead only within: {}\nWrite only within: {}\nLeave all changes in the checkout. Axiom runs the checks independently.",
        g.input.brief,
        task.id,
        task.title,
        task.objective,
        task.outputs.join(", "),
        repo.conventions,
        scope.read.join(", "),
        scope.write.join(", "),
    );
    let criteria = task
        .checks
        .iter()
        .map(|check| {
            g.input
                .criteria
                .get(usize::from(check.criterion.get() - 1))
                .map(String::as_str)
                .ok_or(Error::InvalidInput)
        })
        .collect::<Result<Vec<_>, _>>()?
        .join("\n");
    if !crate::clarification::valid_input(&brief)
        || !crate::clarification::valid_input(&criteria)
        || brief.len() + criteria.len() > 7500
    {
        return Err(Error::InvalidInput);
    }
    Ok(Request {
        brief,
        criteria,
        command: task
            .checks
            .first()
            .ok_or(Error::InvalidInput)?
            .command
            .clone(),
    })
}

pub async fn start<J: Journal, G: Worktrees + CandidateOps, P: FeatureThreads>(
    worker: &Feature<J, G, P>,
    launch: &Launch,
    root: &Path,
) -> Result<Run, Error> {
    let (task, repo) = local_writer(&launch.generation).ok_or(Error::InvalidInput)?;
    let Target::Local(path) = &repo.target else {
        return Err(Error::InvalidInput);
    };
    if *task != launch.task || launch.lease.cancel_requested || launch.lease.slots != 1 {
        return Err(Error::Stale);
    }
    worker
        .implement(0, path, root, request(&launch.generation, task)?)
        .await
}

pub fn permitted_files(writes: &[String], files: &[String]) -> bool {
    !files.is_empty()
        && files.iter().all(|file| {
            !file.contains('\\')
                && file.split('/').all(|p| !matches!(p, "" | "." | ".."))
                && writes.iter().any(|p| crate::planning::contains(p, file))
        })
}

/// Inspect only the recorded attempt. Committing may recover a lost receipt
/// from the original ref. An interrupted foreground check cannot be replayed.
pub async fn follow<J: Journal, G: Worktrees + CandidateOps, P: FeatureThreads>(
    worker: &Feature<J, G, P>,
    cancel_requested: bool,
) -> Result<Observation, Error> {
    let mut run = worker.journal.current().await?.ok_or(Error::Uncertain)?;
    if matches!(run.phase, Phase::Rejected | Phase::Collision) {
        return Ok(Observation::Failed);
    }
    if !matches!(run.phase, Phase::Launching | Phase::Bound) {
        return Err(Error::Uncertain);
    }
    if run
        .binding
        .as_ref()
        .is_none_or(|b| b.status == AgentStatus::Running)
    {
        run = worker.reconcile().await?;
    }
    let stage = run.implementation.as_ref().ok_or(Error::Stale)?.stage;
    let status = run.binding.as_ref().ok_or(Error::Uncertain)?.status;
    if status == AgentStatus::Running {
        return Ok(Observation::Running);
    }
    if cancel_requested && !matches!(stage, Stage::Committing | Stage::Testing) {
        return Ok(Observation::Cancelled);
    }
    if status != AgentStatus::Completed {
        return Ok(Observation::Failed);
    }
    if matches!(stage, Stage::Committing | Stage::Committed | Stage::Passed) {
        run = inspect_local(&worker.journal, &worker.git)
            .await?
            .ok_or(Error::Uncertain)?;
    }
    if matches!(
        run.implementation.as_ref().unwrap().stage,
        Stage::Worker | Stage::Committed
    ) {
        if cancel_requested {
            return Ok(Observation::Cancelled);
        }
        run = worker.verify_candidate(run.revision).await?;
    }
    Ok(match run.implementation.as_ref().unwrap().stage {
        Stage::Passed => Observation::Succeeded,
        Stage::Failed | Stage::Stale => Observation::Failed,
        _ => Observation::Unknown,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_candidate_to_complete_path_components() {
        let grants = ["src".into(), "LICENSE".into()];
        assert!(permitted_files(
            &grants,
            &["src/élite.rs".into(), "LICENSE".into()]
        ));
        for file in [
            "src-old/lib.rs",
            "src/../other",
            "src\\hidden",
            "outside",
            "/src/foo",
        ] {
            assert!(!permitted_files(&grants, &[file.into()]));
        }
    }
}
