//! One local worker. Only the engine can turn a committed revision into a
//! verified candidate. Reopening the window never executes a test or a commit.
use crate::{
    clarification::valid_input,
    feature::{AgentStatus, Error, Feature, FeatureThreads, Journal, Phase, Run, Worktrees},
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub brief: String,
    pub criteria: String,
    pub command: String,
    /// The exact ordered defect IDs rendered in a fixed repair request.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repair_defects: Vec<crate::ids::DefectId>,
}

impl Request {
    pub(crate) fn fits(&self) -> bool {
        valid_input(&self.brief)
            && valid_input(&self.criteria)
            && self.brief.len() + self.criteria.len() <= 7500
    }

    /// Retain the exact text so an interrupted turn can prove it received
    /// these instructions and this acceptance snapshot.
    pub fn prompt(&self) -> String {
        format!(
            "Implement this request.\n{}\n\nAcceptance criteria\n{}",
            self.brief, self.criteria
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestCommand {
    pub program: String,
    pub args: Vec<String>,
}

impl TestCommand {
    pub fn parse(text: &str) -> Result<Self, Error> {
        if !valid_input(text) || text.contains(['\0', '\n', '\r']) {
            return Err(Error::InvalidInput);
        }
        let mut words = shlex::split(text).ok_or(Error::InvalidInput)?.into_iter();
        let program = words
            .next()
            .filter(|s| !s.trim().is_empty())
            .ok_or(Error::InvalidInput)?;
        Ok(Self {
            program,
            args: words.collect(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct CommitId(String);

impl TryFrom<String> for CommitId {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if matches!(value.len(), 40 | 64)
            && value.bytes().all(|c| c.is_ascii_hexdigit())
            && value.bytes().any(|c| c != b'0')
        {
            Ok(Self(value))
        } else {
            Err("invalid full commit ID")
        }
    }
}

impl CommitId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for CommitId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub sha: CommitId,
    pub files: Vec<String>,
    pub diff: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub directory: PathBuf,
    pub checkout_changed: bool,
    pub exit: Option<i32>,
    pub duration_ms: u64,
    pub output: String,
}

impl Evidence {
    pub fn passed_in(&self, run: &Run) -> bool {
        self.exit == Some(0) && !self.checkout_changed && self.directory == run.check_path()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage {
    Worker,
    Committing,
    Committed,
    Testing,
    Passed,
    Failed,
    Stale,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Implementation {
    pub request: Request,
    pub stage: Stage,
    pub candidate: Option<Candidate>,
    pub evidence: Option<Evidence>,
}

pub trait CandidateOps {
    fn commit(&self, run: &Run) -> impl Future<Output = Result<Candidate, Error>>;
    fn inspect(&self, run: &Run) -> impl Future<Output = Result<Candidate, Error>>;
    fn check_copy(&self, run: &Run, sha: &CommitId) -> impl Future<Output = Result<(), Error>>;
    fn test(
        &self,
        run: &Run,
        command: &TestCommand,
    ) -> impl Future<Output = Result<Evidence, Error>>;
}

impl Run {
    pub fn completed(&self) -> bool {
        !self.cancelled
            && self.phase == Phase::Bound
            && self.binding.as_ref().is_some_and(|b| {
                b.status == AgentStatus::Completed && self.project == Some(b.project)
            })
    }

    pub(crate) fn check_name(id: uuid::Uuid) -> String {
        format!("{id}-check")
    }

    pub fn check_path(&self) -> PathBuf {
        self.path.with_file_name(Self::check_name(self.id))
    }
}

async fn advance(journal: &impl Journal, run: &mut Run, stage: Stage) -> Result<(), Error> {
    run.implementation
        .as_mut()
        .ok_or(Error::InvalidInput)?
        .stage = stage;
    run.revision += 1;
    journal.append(run).await
}

/// Compare the recorded branch, candidate and detached check with Git.
pub async fn candidate_is_current(git: &impl CandidateOps, run: &Run) -> bool {
    let Some(task) = run.implementation.as_ref() else {
        return false;
    };
    let Some(candidate) = &task.candidate else {
        return false;
    };
    run.completed()
        && git.inspect(run).await.as_ref().ok() == Some(candidate)
        && (task.stage != Stage::Passed
            || (task.evidence.as_ref().is_some_and(|e| e.passed_in(run))
                && git.check_copy(run, &candidate.sha).await.is_ok()))
}

/// Validate stored evidence against the actual checkout even when T3 is offline.
/// Keep failed evidence and historical diffs visible, labelled with their SHA.
pub async fn inspect_local(
    journal: &impl Journal,
    git: &impl CandidateOps,
) -> Result<Option<Run>, Error> {
    let Some(run) = journal.current().await? else {
        return Ok(None);
    };
    inspect_candidate(journal, git, run).await.map(Some)
}

pub async fn inspect_local_exact(
    journal: &impl Journal,
    git: &impl CandidateOps,
    expected: &Run,
) -> Result<Run, Error> {
    if journal.current().await?.as_ref() != Some(expected) {
        return Err(Error::Stale);
    }
    inspect_candidate(journal, git, expected.clone()).await
}

async fn inspect_candidate(
    journal: &impl Journal,
    git: &impl CandidateOps,
    mut run: Run,
) -> Result<Run, Error> {
    if let Some(task) = &run.implementation {
        match task.stage {
            Stage::Committing if run.completed() => match git.inspect(&run).await {
                Ok(candidate) => {
                    run.implementation.as_mut().unwrap().candidate = Some(candidate);
                    advance(journal, &mut run, Stage::Committed).await?;
                }
                Err(error @ (Error::PatchTooLarge | Error::UnsupportedPatch)) => {
                    advance(journal, &mut run, Stage::Failed).await?;
                    return Err(error);
                }
                Err(_) => {}
            },
            Stage::Passed | Stage::Committed | Stage::Failed if task.candidate.is_some() => {
                if !candidate_is_current(git, &run).await {
                    advance(journal, &mut run, Stage::Stale).await?;
                }
            }
            Stage::Passed | Stage::Committed => advance(journal, &mut run, Stage::Stale).await?,
            _ => {}
        }
    }
    Ok(run)
}

impl<J: Journal, G: Worktrees + CandidateOps, P: FeatureThreads> Feature<J, G, P> {
    pub async fn implement(
        &self,
        expected: i64,
        repository: &Path,
        root: &Path,
        request: Request,
    ) -> Result<Run, Error> {
        if !request.fits() {
            return Err(Error::InvalidInput);
        }
        TestCommand::parse(&request.command)?;
        let prompt = request.prompt();
        let task = Implementation {
            request,
            stage: Stage::Worker,
            candidate: None,
            evidence: None,
        };
        self.begin(expected, repository, root, &prompt, Some(task))
            .await
    }

    pub async fn verify_candidate(&self, expected: i64) -> Result<Run, Error> {
        let mut run = self.current(expected).await?;
        if !run.completed() {
            return Err(Error::Busy);
        }
        let task = run.implementation.as_ref().ok_or(Error::InvalidInput)?;
        let command = TestCommand::parse(&task.request.command)?;
        match task.stage {
            Stage::Worker => {
                advance(&self.journal, &mut run, Stage::Committing).await?;
                match self.git.commit(&run).await {
                    Ok(candidate) => {
                        run.implementation.as_mut().unwrap().candidate = Some(candidate);
                        advance(&self.journal, &mut run, Stage::Committed).await?;
                    }
                    Err(error) => {
                        if !matches!(error, Error::Uncertain) {
                            advance(&self.journal, &mut run, Stage::Failed).await?;
                        }
                        return Err(error);
                    }
                }
            }
            Stage::Committed => {}
            _ => return Err(Error::Busy),
        }
        let candidate = run
            .implementation
            .as_ref()
            .unwrap()
            .candidate
            .as_ref()
            .ok_or(Error::InvalidCandidate)?;
        if self.git.inspect(&run).await.as_ref() != Ok(candidate) {
            advance(&self.journal, &mut run, Stage::Stale).await?;
            return Err(Error::InvalidCandidate);
        }
        advance(&self.journal, &mut run, Stage::Testing).await?;
        let evidence = match self.git.test(&run, &command).await {
            Ok(evidence) => evidence,
            Err(error) => {
                if error != Error::Uncertain {
                    advance(&self.journal, &mut run, Stage::Failed).await?;
                }
                return Err(error);
            }
        };
        let directory = run.check_path();
        let observed = self.git.inspect(&run).await;
        let task = run.implementation.as_mut().unwrap();
        let stage = if evidence.checkout_changed
            || evidence.directory != directory
            || observed.as_ref().ok() != task.candidate.as_ref()
        {
            Stage::Stale
        } else if evidence.exit == Some(0) {
            Stage::Passed
        } else {
            Stage::Failed
        };
        task.evidence = Some(evidence);
        advance(&self.journal, &mut run, stage).await?;
        Ok(run)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_full_object_ids_identify_a_candidate() {
        for invalid in ["main".into(), "a".repeat(7), "0".repeat(40), "x".repeat(64)] {
            assert!(CommitId::try_from(invalid).is_err());
        }
        for width in [40, 64] {
            assert!(CommitId::try_from("b".repeat(width)).is_ok());
        }
    }
    #[test]
    fn accept_explicit_argv_and_reject_missing_or_ambiguous_commands() {
        let command =
            TestCommand::parse(r#""/workspace/Check build" 'test case' "$HOME" &&"#).unwrap();
        assert_eq!(command.program, "/workspace/Check build");
        assert_eq!(command.args, ["test case", "$HOME", "&&"]);
        for invalid in ["", "  ", "''", "'open", "test\nsecond", "test\0"] {
            assert_eq!(TestCommand::parse(invalid), Err(Error::InvalidInput));
        }
    }
}
