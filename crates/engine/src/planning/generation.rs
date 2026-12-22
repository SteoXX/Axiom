use super::*;
use crate::clarification::{Error as ProviderError, ThreadId, TurnId};
use crate::feature::LaunchError;
use crate::{
    decisions::{self, Context, Owner, Question, Resolution},
    implementation::CommitId,
};

/// An explicit, local T3 planning profile. No automatic model selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Model {
    #[serde(rename = "local/t3@0.1.16/codex/gpt-6.2-sol/medium")]
    SolMedium,
    #[serde(rename = "local/t3@0.1.16/codex/gpt-6.2-sol/high")]
    SolHigh,
    #[serde(rename = "local/t3@0.1.16/codex/gpt-6.3-astra/high")]
    AstraHigh,
    #[serde(rename = "local/t3@0.1.16/codex/gpt-6.1-terra/high")]
    TerraHigh,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measurement: Option<crate::analytics::Measurement>,
    pub thread: ThreadId,
    pub turn: TurnId,
}

impl Binding {
    pub fn same_turn(&self, other: &Self) -> bool {
        self.thread == other.thread && self.turn == other.turn
    }

    pub fn with_previous(mut self, previous: Option<&Self>) -> Self {
        let mut measurement = previous
            .filter(|b| b.same_turn(&self))
            .and_then(|b| b.measurement);
        crate::analytics::Measurement::enrich(&mut measurement, self.measurement);
        self.measurement = measurement;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Product(Box<crate::product::Suggestion>),
    Review,
    Options(Question),
    TaskQuestion {
        affected: Box<Task>,
        head: Option<CommitId>,
        prompt: Question,
    },
    Clarified(Box<Resolution>),
    Launching,
    Running,
    NativePending,
    ModelRejected,
    Interrupted,
    Failed,
    Malformed,
    Invalid(Invalid),
    NeedsInput {
        question: String,
        reason: String,
    },
    NonExecutable {
        rationale: String,
        tasks: Vec<Task>,
    },
}

impl State {
    pub fn waiting_for_answer(&self) -> bool {
        matches!(
            self,
            Self::NeedsInput { .. }
                | Self::Options(_)
                | Self::TaskQuestion { .. }
                | Self::NativePending
        )
    }

    pub fn pending(&self) -> bool {
        matches!(self, Self::Launching | Self::Running | Self::NativePending)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Protocol {
    #[default]
    V1,
    V2,
    V3,
    Product,
}

/// The plan identity also correlates its one generation operation. Journal
/// sequence numbers advance independently of the content revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Generation {
    pub id: PlanId,
    pub revision: Revision,
    pub sequence: i64,
    pub input: Input,
    pub t3_project: ProjectId,
    pub model: Model,
    #[serde(default)]
    pub protocol: Protocol,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<Box<review::Workspace>>,
    pub binding: Option<Binding>,
    pub state: State,
}

impl Generation {
    /// No pin exists for legacy snapshots. An incomplete new snapshot must
    /// never be treated as permission to use provider defaults.
    pub fn agent(
        &self,
        slot: crate::profiles::Slot,
    ) -> Result<Option<&crate::profiles::Pin>, ProviderError> {
        let Some(workspace) = self.workspace.as_ref() else {
            return Ok(None);
        };
        let Some(pins) = workspace.settings.profiles.as_ref() else {
            return if workspace.settings.routing.is_some() {
                Err(ProviderError::Denied)
            } else {
                Ok(None)
            };
        };
        let pin = pins.agents.get(&slot).ok_or(ProviderError::Denied)?;
        if workspace.settings.routing.is_some() {
            self.routing(slot, false)?;
            return Ok(Some(pin));
        }
        pin.require(slot).map_err(|_| ProviderError::Denied)?;
        if slot == crate::profiles::Slot::Planner
            && pin
                .profile
                .definition
                .preferred
                .is_some_and(|model| model != self.model)
        {
            return Err(ProviderError::ModelUnavailable);
        }
        Ok(Some(pin))
    }

    /// The engine first checks the frozen project rules. Live capacity and
    /// observations can only narrow those choices before admission.
    pub fn routing(
        &self,
        slot: crate::profiles::Slot,
        fix: bool,
    ) -> Result<Option<crate::routing::Decision>, ProviderError> {
        let Some(settings) = self
            .workspace
            .as_ref()
            .map(|w| &w.settings)
            .filter(|s| s.routing.is_some())
        else {
            return Ok(None);
        };
        let explicit = (slot == crate::profiles::Slot::Planner).then_some(self.model);
        let decision = settings
            .routing_preview(slot, explicit, fix)
            .ok_or(ProviderError::Denied)?;
        if decision.chosen.is_none() {
            return Err(
                if explicit.is_some() && decision.request.preferred.is_some_and(|m| m != self.model)
                {
                    ProviderError::ModelUnavailable
                } else {
                    ProviderError::Denied
                },
            );
        }
        Ok(Some(decision))
    }

    /// Correlation marker for the active turn. Reviewed edits have no turn.
    pub fn thread_title(&self) -> String {
        if matches!(self.protocol, Protocol::V3 | Protocol::Product) {
            format!("Axiom plan {} v{}", self.id, self.revision.0)
        } else {
            format!("Axiom plan {}", self.id)
        }
    }
}

pub enum Response {
    Product(Box<crate::product::Suggestion>),
    Running,
    NativePending,
    Interrupted,
    Failed,
    Malformed,
    Proposed(Proposal),
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Error {
    Limit,
    Invalid(Invalid),
    Storage,
    Stale,
    Provider(ProviderError),
}

impl From<ProviderError> for Error {
    fn from(error: ProviderError) -> Self {
        Self::Provider(error)
    }
}

pub trait Journal {
    fn generation(&self, run: RunId) -> impl Future<Output = Result<Option<Generation>, Error>>;
    fn append(&self, next: &Generation) -> impl Future<Output = Result<(), Error>>;

    /// A failed read does not end a turn or advance its workflow revision.
    /// The shared capacity journal tracks whether its release can be expected.
    /// Scheduled attempts record uncertainty on their own lease instead.
    fn record_inspection(
        &self,
        _current: &Generation,
        _confirmed: bool,
    ) -> impl Future<Output = Result<(), Error>> {
        std::future::ready(Ok(()))
    }
}

pub trait PlanningThreads {
    fn preflight(&self, generation: &Generation)
    -> impl Future<Output = Result<(), ProviderError>>;
    fn launch(&self, generation: &Generation)
    -> impl Future<Output = Result<Binding, LaunchError>>;
    /// Only a complete listing scoped to the original project may prove absence.
    fn launch_absent(
        &self,
        generation: &Generation,
    ) -> impl Future<Output = Result<bool, ProviderError>>;
    fn inspect(
        &self,
        generation: &Generation,
    ) -> impl Future<Output = Result<(Binding, Response), ProviderError>>;
}

pub struct Planner<J, P> {
    pub journal: J,
    pub threads: P,
}

impl<J: Journal, P: PlanningThreads> Planner<J, P> {
    pub async fn start(
        &self,
        input: Input,
        t3_project: ProjectId,
        model: Model,
    ) -> Result<Generation, Error> {
        self.begin(input, t3_project, model, None).await
    }

    pub(super) async fn begin(
        &self,
        input: Input,
        t3_project: ProjectId,
        model: Model,
        workspace: Option<review::Workspace>,
    ) -> Result<Generation, Error> {
        input.validate().map_err(Error::Invalid)?;
        ProjectId::parse(&t3_project.to_string())?;
        if self.journal.generation(input.run).await?.is_some() {
            return Err(Error::Stale);
        }
        let generation = Generation {
            id: PlanId::new(),
            revision: Revision::FIRST,
            sequence: 1,
            input,
            t3_project,
            model,
            protocol: if workspace.is_some() {
                Protocol::V3
            } else {
                Protocol::V2
            },
            workspace: workspace.map(Box::new),
            binding: None,
            state: State::Launching,
        };
        self.launch(generation).await
    }

    pub(super) async fn launch(&self, mut generation: Generation) -> Result<Generation, Error> {
        generation.agent(crate::profiles::Slot::Planner)?;
        self.threads.preflight(&generation).await?;
        // Reserve the run atomically before any provider mutation. A cancelled
        // future or lost receipt leaves only inspection available.
        self.journal.append(&generation).await?;
        match self.threads.launch(&generation).await {
            Err(LaunchError::Unsent(error)) => {
                generation.state = State::Failed;
                generation.sequence = generation.sequence.checked_add(1).ok_or(Error::Stale)?;
                self.journal.append(&generation).await?;
                return Err(error.into());
            }
            Err(LaunchError::PossiblySent(ProviderError::ModelUnavailable)) => {
                if !self.threads.launch_absent(&generation).await? {
                    return Err(ProviderError::Uncertain.into());
                }
                generation.state = State::ModelRejected;
                generation.sequence = generation.sequence.checked_add(1).ok_or(Error::Stale)?;
                self.journal.append(&generation).await?;
                return Err(ProviderError::ModelUnavailable.into());
            }
            Err(LaunchError::PossiblySent(error)) => return Err(error.into()),
            Ok(binding) => {
                generation.binding = Some(binding);
                generation.state = State::Running;
            }
        }
        generation.sequence = generation.sequence.checked_add(1).ok_or(Error::Stale)?;
        self.journal.append(&generation).await?;
        Ok(generation)
    }

    pub async fn inspect(&self, run: RunId) -> Result<Generation, Error> {
        let generation = self.journal.generation(run).await?.ok_or(Error::Stale)?;
        self.observe(generation).await
    }

    pub async fn inspect_exact(&self, expected: &Generation) -> Result<Generation, Error> {
        let current = self
            .journal
            .generation(expected.input.run)
            .await?
            .ok_or(Error::Stale)?;
        if &current != expected {
            return Err(Error::Stale);
        }
        self.observe(current).await
    }

    /// Recheck exactly the native question the operator saw, even when
    /// discovery yielded while another client advanced the journal.
    pub async fn inspect_decision(
        &self,
        expected: &Context,
    ) -> Result<Generation, decisions::Error> {
        let run = expected.run;
        let generation = self
            .journal
            .generation(run)
            .await?
            .ok_or(decisions::Error::Stale)?;
        expected.current(&generation)?;
        if !matches!(expected.owner, Owner::T3 { .. }) {
            return Err(decisions::Error::Invalid);
        }
        let observed = self.observe(generation).await;
        // A new measurement may have advanced the sequence. Check that the
        // snapshot this inspection returned is still the latest question.
        if observed.is_err()
            || observed
                .as_ref()
                .is_ok_and(|g| g.state == State::NativePending)
        {
            let latest = self
                .journal
                .generation(run)
                .await?
                .ok_or(decisions::Error::Stale)?;
            if let Ok(ref refreshed) = observed {
                if refreshed != &latest {
                    return Err(decisions::Error::Replaced);
                }
            } else {
                expected.current(&latest)?;
            }
        }
        observed.map_err(Into::into)
    }

    async fn observe(&self, mut generation: Generation) -> Result<Generation, Error> {
        if !generation.state.pending() {
            return Ok(generation);
        }
        let result = self
            .threads
            .inspect(&generation)
            .await
            .map_err(Error::from)
            .and_then(|(binding, observed)| {
                if generation
                    .binding
                    .as_ref()
                    .is_some_and(|b| !b.same_turn(&binding))
                {
                    Err(Error::Stale)
                } else {
                    Ok((binding.with_previous(generation.binding.as_ref()), observed))
                }
            });
        if generation.state == State::Running {
            self.journal
                .record_inspection(&generation, result.is_ok())
                .await?;
        }
        let (binding, observed) = result?;
        let state = match observed {
            Response::Running => State::Running,
            Response::NativePending => State::NativePending,
            Response::Failed => State::Failed,
            Response::Interrupted => State::Interrupted,
            Response::Malformed => State::Malformed,
            Response::Product(suggestion)
                if generation.protocol == Protocol::Product && suggestion.validate().is_ok() =>
            {
                State::Product(suggestion)
            }
            Response::Product(_) => State::Malformed,
            Response::Proposed(_) if generation.protocol == Protocol::Product => State::Malformed,
            Response::Proposed(proposal) => match proposal.validate(&generation.input) {
                Err(e) => State::Invalid(e),
                Ok(()) => match proposal {
                    Proposal::Options(question) => State::Options(question),
                    Proposal::Clarify { question, reason } => {
                        State::NeedsInput { question, reason }
                    }
                    Proposal::Assessed {
                        rationale,
                        tasks,
                        impacts,
                    } => generation.assessed(rationale, tasks, impacts, true),
                    Proposal::Plan { .. } if generation.workspace.is_some() => State::Malformed,
                    Proposal::Plan { rationale, tasks } => {
                        State::NonExecutable { rationale, tasks }
                    }
                },
            },
        };
        if generation.state != state || generation.binding.as_ref() != Some(&binding) {
            generation.binding = Some(binding);
            generation.state = state;
            generation.sequence = generation.sequence.checked_add(1).ok_or(Error::Stale)?;
            self.journal.append(&generation).await?;
        }
        Ok(generation)
    }
}
