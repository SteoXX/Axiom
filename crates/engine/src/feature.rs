//! One local feature at a time. Each mutating operation has a durable intent.
use crate::clarification::{self, Profile, ProjectId, ThreadId, TurnId, valid_input};
use crate::delivery::Delivery;
use crate::implementation::{Implementation, Stage};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Phase {
    Preparing,
    Collision,
    Prepared,
    Registering,
    Registered,
    Launching,
    Rejected,
    Bound,
    Removing,
    Removed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum AgentStatus {
    Running,
    Completed,
    Failed,
    Interrupted,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Binding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measurement: Option<crate::analytics::Measurement>,
    pub project: ProjectId,
    pub thread: ThreadId,
    pub turn: TurnId,
    pub status: AgentStatus,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub dispositions:
        std::collections::BTreeMap<crate::ids::DefectId, crate::defects::WorkerDisposition>,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Run {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_bytes: Option<u64>,
    pub id: Uuid,
    pub profile: Profile,
    pub revision: i64,
    pub repository: PathBuf,
    pub base: String,
    pub branch: String,
    pub path: PathBuf,
    pub phase: Phase,
    pub cancelled: bool,
    pub project: Option<ProjectId>,
    pub binding: Option<Binding>,
    pub implementation: Option<Implementation>,
    pub delivery: Option<Delivery>,
}

impl Run {
    fn worker_title(id: Uuid) -> String {
        format!("Axiom feature {id}")
    }

    pub fn title(&self) -> String {
        Self::worker_title(self.id)
    }

    pub fn prompt(&self, brief: &str) -> String {
        Self::render_prompt(self.id, &self.branch, &self.base, brief)
    }

    pub(crate) fn render_prompt(id: Uuid, branch: &str, base: &str, brief: &str) -> String {
        format!(
            "{}\nBefore editing, verify the current Git branch is {branch} and HEAD is {base}. Stop on mismatch. Work only in this checkout. Do not commit, create another worktree, push, publish, delegate or change branches.\n{brief}",
            Self::worker_title(id),
        )
    }

    pub fn permits_replacement(&self) -> bool {
        if self.delivery.as_ref().is_some_and(Delivery::pending) {
            return false;
        }
        if !self.cancelled
            && self
                .implementation
                .as_ref()
                .is_some_and(|i| matches!(i.stage, Stage::Testing | Stage::Committing))
        {
            return false;
        }
        match self.phase {
            Phase::Bound => self
                .binding
                .as_ref()
                .is_some_and(|b| b.status != AgentStatus::Running),
            Phase::Removed | Phase::Rejected | Phase::Collision => true,
            Phase::Prepared | Phase::Registered => self.cancelled,
            _ => false,
        }
    }

    fn bind(&mut self, mut next: Binding) -> Result<(), Error> {
        if self.project != Some(next.project)
            || self.binding.as_ref().is_some_and(|old| {
                old.thread != next.thread
                    || old.turn != next.turn
                    || (old.status != AgentStatus::Running && old.status != next.status)
            })
        {
            return Err(Error::Stale);
        }
        // Preserve the claims from the first observed completion. A later
        // provider read cannot amend a receipt used by integrated checks.
        if let Some(old) = &self.binding
            && old.status == AgentStatus::Completed
        {
            next.dispositions.clone_from(&old.dispositions);
        }
        let mut measurement = self.binding.as_ref().and_then(|b| b.measurement);
        crate::analytics::Measurement::enrich(&mut measurement, next.measurement);
        next.measurement = measurement;
        self.binding = Some(next);
        self.phase = Phase::Bound;
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub enum Error {
    InvalidInput,
    Git,
    Destination,
    Forge,
    NoChanges,
    InvalidCandidate,
    ReviewTooLarge,
    UnsupportedPatch,
    PatchTooLarge,
    ArchiveTooLarge,
    RepairTooLarge,
    TestUnavailable,
    Collision,
    Unowned,
    Dirty,
    Storage,
    Stale,
    Busy,
    Uncertain,
    Provider(clarification::Error),
}

impl From<clarification::Error> for Error {
    fn from(error: clarification::Error) -> Self {
        Self::Provider(error)
    }
}

pub trait Journal {
    fn current(&self) -> impl Future<Output = Result<Option<Run>, Error>>;
    fn append(&self, next: &Run) -> impl Future<Output = Result<(), Error>>;

    /// A failed read does not end a turn or advance its workflow revision.
    /// The shared capacity journal tracks whether its release can be expected.
    /// Scheduled attempts record uncertainty on their own lease instead.
    fn record_inspection(
        &self,
        _current: &Run,
        _confirmed: bool,
    ) -> impl Future<Output = Result<(), Error>> {
        std::future::ready(Ok(()))
    }
}

/// Resolve the canonical checkout, external worktree root and commit before any write.
pub struct Location {
    pub repository: PathBuf,
    pub root: PathBuf,
    pub base: String,
}

pub trait Worktrees {
    fn resolve(
        &self,
        repository: &Path,
        root: &Path,
    ) -> impl Future<Output = Result<Location, Error>>;
    fn create(&self, run: &Run) -> impl Future<Output = Result<(), Error>>;
    fn verify(&self, run: &Run) -> impl Future<Output = Result<(), Error>>;
    fn clean(&self, run: &Run) -> impl Future<Output = Result<(), Error>>;
    fn remove(&self, run: &Run) -> impl Future<Output = Result<(), Error>>;
    fn removed(&self, run: &Run) -> impl Future<Output = Result<bool, Error>>;
}

/// Only a check that failed before dispatch can attest that no turn was sent.
/// A provider error alone cannot distinguish that case from a lost receipt.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LaunchError {
    Unsent(clarification::Error),
    PossiblySent(clarification::Error),
}

/// Only a dedicated local project at the recorded worktree may receive this turn.
/// `find` must attest the original launch marker, working directory and identities.
pub trait FeatureThreads {
    fn route(&self) -> Profile {
        Profile::LocalCodex
    }

    fn preflight(&self, _run: &Run) -> impl Future<Output = Result<(), clarification::Error>> {
        std::future::ready(Ok(()))
    }
    fn register(&self, run: &Run) -> impl Future<Output = Result<ProjectId, clarification::Error>>;
    fn before_launch(&self, _run: &Run) -> impl Future<Output = Result<(), clarification::Error>> {
        std::future::ready(Ok(()))
    }
    fn launch(&self, run: &Run, brief: &str) -> impl Future<Output = Result<Binding, LaunchError>>;
    fn find(
        &self,
        run: &Run,
    ) -> impl Future<Output = Result<Option<Binding>, clarification::Error>>;
}

pub struct Feature<J, G, P> {
    pub journal: J,
    pub git: G,
    pub threads: P,
}

impl<J: Journal, G: Worktrees, P: FeatureThreads> Feature<J, G, P> {
    async fn save(&self, run: &mut Run, phase: Phase) -> Result<(), Error> {
        run.phase = phase;
        run.revision += 1;
        self.journal.append(run).await
    }

    // A concurrent cancellation can advance exactly one revision while a
    // reserved effect is in flight. Preserve it when recording the outcome.
    // Never replay the effect or overwrite a different observation.
    async fn outcome(&self, run: &mut Run, phase: Phase) -> Result<(), Error> {
        let mut cancelled = run.clone();
        match self.save(run, phase).await {
            Err(Error::Stale) if !cancelled.cancelled => {
                cancelled.cancelled = true;
                cancelled.revision += 1;
                if self.current(cancelled.revision).await? != cancelled {
                    return Err(Error::Stale);
                }
                run.cancelled = true;
                self.save(run, phase).await
            }
            result => result,
        }
    }

    pub(crate) async fn current(&self, expected: i64) -> Result<Run, Error> {
        self.journal
            .current()
            .await?
            .filter(|r| r.revision == expected)
            .ok_or(Error::Stale)
    }

    pub async fn start(
        &self,
        expected: i64,
        repository: &Path,
        root: &Path,
        brief: &str,
    ) -> Result<Run, Error> {
        self.begin(expected, repository, root, brief, None).await
    }

    pub(crate) async fn begin(
        &self,
        expected: i64,
        repository: &Path,
        root: &Path,
        brief: &str,
        implementation: Option<Implementation>,
    ) -> Result<Run, Error> {
        // An implementation already validated both fields and their joint
        // budget. The 4 KiB single-field limit applies to a plain feature.
        if implementation.is_none() && !valid_input(brief) {
            return Err(Error::InvalidInput);
        }
        let current = self.journal.current().await?;
        if expected != current.as_ref().map_or(0, |r| r.revision) {
            return Err(Error::Stale);
        }
        if current.is_some_and(|r| !r.permits_replacement()) {
            return Err(Error::Busy);
        }
        let location = self.git.resolve(repository, root).await?;
        let id = Uuid::new_v4();
        let mut run = Run {
            id,
            profile: self.threads.route(),
            revision: expected,
            repository: location.repository,
            base: location.base,
            path: location.root.join(id.to_string()),
            branch: format!("axiom/{id}"),
            phase: Phase::Preparing,
            project: None,
            binding: None,
            prompt_bytes: None,
            implementation,
            delivery: None,
            cancelled: false,
        };
        run.prompt_bytes = Some(run.prompt(brief).len() as u64);
        self.save(&mut run, Phase::Preparing).await?;
        match self.git.create(&run).await {
            Err(Error::Collision) => {
                self.outcome(&mut run, Phase::Collision).await?;
                return Err(Error::Collision);
            }
            result => result?,
        }
        self.git.verify(&run).await?;
        self.save(&mut run, Phase::Prepared).await?;
        self.threads.preflight(&run).await?;
        self.save(&mut run, Phase::Registering).await?;
        run.project = Some(self.threads.register(&run).await?);
        self.save(&mut run, Phase::Registered).await?;
        // A concurrent cancellation changes the revision, so the launch
        // intent cannot then be appended. A profile can still expire between
        // this check and the provider's final qualification.
        self.threads.before_launch(&run).await?;
        self.git.verify(&run).await?;
        self.save(&mut run, Phase::Launching).await?;
        let binding = match self.threads.launch(&run, brief).await {
            Ok(binding) => binding,
            Err(LaunchError::Unsent(error)) => {
                self.outcome(&mut run, Phase::Rejected).await?;
                return Err(error.into());
            }
            Err(LaunchError::PossiblySent(clarification::Error::ModelUnavailable)) => {
                // A verified rejection plus an empty dedicated project distinguishes
                // a known failure from a missing launch acknowledgement.
                if self.threads.find(&run).await?.is_some() {
                    return Err(Error::Uncertain);
                }
                self.outcome(&mut run, Phase::Rejected).await?;
                return Err(Error::Provider(clarification::Error::ModelUnavailable));
            }
            Err(LaunchError::PossiblySent(error)) => return Err(error.into()),
        };
        run.bind(binding)?;
        self.save(&mut run, Phase::Bound).await?;
        Ok(run)
    }

    async fn observe(&self, run: &mut Run) -> Result<(), Error> {
        let running = run
            .binding
            .as_ref()
            .is_some_and(|b| b.status == AgentStatus::Running);
        let result = self
            .threads
            .find(run)
            .await
            .map_err(Error::from)
            .and_then(|binding| run.bind(binding.ok_or(Error::Uncertain)?));
        if running {
            self.journal.record_inspection(run, result.is_ok()).await?;
        }
        result
    }

    /// Read the original session independently of the checkout. Its worker
    /// may still run even if a different process moved or removed the path.
    pub async fn reconcile_session(&self, previous: &Run) -> Result<Run, Error> {
        if !matches!(previous.phase, Phase::Launching | Phase::Bound) {
            return Err(Error::Uncertain);
        }
        let mut run = previous.clone();
        self.observe(&mut run).await?;
        if &run != previous {
            self.save(&mut run, Phase::Bound).await?;
        }
        Ok(run)
    }

    /// Inspect only. A lost project receipt cannot be reconstructed by path.
    pub async fn reconcile(&self) -> Result<Run, Error> {
        let previous = self.journal.current().await?.ok_or(Error::Stale)?;
        self.reconcile_run(&previous).await
    }

    pub async fn reconcile_exact(&self, previous: &Run) -> Result<Run, Error> {
        if self.journal.current().await?.as_ref() != Some(previous) {
            return Err(Error::Stale);
        }
        self.reconcile_run(previous).await
    }

    async fn reconcile_run(&self, previous: &Run) -> Result<Run, Error> {
        let mut run = previous.clone();
        match run.phase {
            Phase::Collision | Phase::Removed => return Ok(run),
            Phase::Removing => {
                if !self.git.removed(&run).await? {
                    return Err(Error::Uncertain);
                }
                run.phase = Phase::Removed;
            }
            phase => {
                if let Err(error) = self.git.verify(&run).await {
                    if run
                        .binding
                        .as_ref()
                        .is_some_and(|b| b.status == AgentStatus::Running)
                    {
                        self.journal.record_inspection(&run, false).await?;
                    }
                    return Err(error);
                }
                match phase {
                    Phase::Preparing => run.phase = Phase::Prepared,
                    Phase::Registering => return Err(Error::Uncertain),
                    Phase::Launching | Phase::Bound => self.observe(&mut run).await?,
                    _ => {}
                }
            }
        }
        if previous != &run {
            let phase = run.phase;
            self.save(&mut run, phase).await?;
        }
        Ok(run)
    }

    /// Stop further dispatch. T3 may still be running. Never infer it stopped.
    /// During an unresolved local check, only the operator who has verified
    /// process exit can abandon the operation. Keep its artifacts untouched.
    pub async fn cancel(&self, expected: i64) -> Result<Run, Error> {
        let mut run = self.current(expected).await?;
        if run
            .implementation
            .as_ref()
            .is_some_and(|i| !matches!(i.stage, Stage::Worker | Stage::Committing | Stage::Testing))
        {
            return Err(Error::Busy);
        }
        if matches!(run.phase, Phase::Removing | Phase::Removed) {
            return Err(Error::Stale);
        }
        if !run.cancelled {
            run.cancelled = true;
            let phase = run.phase;
            self.save(&mut run, phase).await?;
        }
        Ok(run)
    }

    pub async fn cleanup(&self, expected: i64) -> Result<Run, Error> {
        let mut run = self.current(expected).await?;
        if run
            .implementation
            .as_ref()
            .is_some_and(|i| matches!(i.stage, Stage::Committing | Stage::Testing))
        {
            return Err(Error::Uncertain);
        }
        match run.phase {
            Phase::Collision | Phase::Removed => return Ok(run),
            Phase::Bound => {
                self.observe(&mut run).await?;
                if !run.permits_replacement() {
                    return Err(Error::Busy);
                }
            }
            Phase::Prepared | Phase::Registered | Phase::Rejected => {}
            _ => return Err(Error::Uncertain),
        }
        self.git.clean(&run).await?;
        self.save(&mut run, Phase::Removing).await?;
        self.git.remove(&run).await?;
        self.save(&mut run, Phase::Removed).await?;
        Ok(run)
    }
}
