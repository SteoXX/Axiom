//! One local two-turn clarification. Only references cross the journal boundary.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ProjectId(Uuid);

impl ProjectId {
    pub fn parse(value: &str) -> Result<Self, Error> {
        Uuid::try_parse(value.trim())
            .ok()
            .filter(|id| !id.is_nil())
            .map(Self)
            .ok_or(Error::InvalidInput)
    }
}

impl std::fmt::Display for ProjectId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ThreadId {
    mcp: bool,
    id: Uuid,
}

impl TryFrom<String> for ThreadId {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let suffix = value.strip_prefix("mcp:");
        let id = Uuid::try_parse(suffix.unwrap_or(&value)).map_err(|_| "invalid thread ID")?;
        let thread = Self {
            mcp: suffix.is_some(),
            id,
        };
        if id.is_nil() || thread.to_string() != value {
            return Err("invalid thread ID");
        }
        Ok(thread)
    }
}

impl std::fmt::Display for ThreadId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.mcp {
            f.write_str("mcp:")?;
        }
        self.id.fmt(f)
    }
}

impl From<ThreadId> for String {
    fn from(thread: ThreadId) -> Self {
        thread.to_string()
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct TurnId(pub String);

impl TryFrom<String> for TurnId {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if (1..=128).contains(&value.len())
            && value
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_:.%".contains(&c))
        {
            Ok(Self(value))
        } else {
            Err("invalid turn ID")
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Phase {
    Rejected,
    InvalidReply,
    Launching,
    Asking,
    Waiting,
    Sending,
    Finishing,
    Completed,
    Interrupted,
    Failed,
}

impl Phase {
    pub fn terminal(self) -> bool {
        matches!(
            self,
            Self::Completed
                | Self::Interrupted
                | Self::Failed
                | Self::Rejected
                | Self::InvalidReply
        )
    }
}

/// Recorded execution route. Standalone v1 runs still use LocalCodex.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Profile {
    #[serde(rename = "local/t3@0.1.16/codex/gpt-6.2-sol/medium")]
    LocalCodex,
    #[serde(rename = "local/t3@0.1.16/codex/gpt-6.1-terra/high")]
    TerraHigh,
}

impl Profile {
    pub const MODEL: &'static str = "gpt-6.2-sol";
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Run {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_measurement: Option<crate::analytics::Measurement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_measurement: Option<crate::analytics::Measurement>,
    pub profile: Profile,
    pub revision: i64,
    pub id: Uuid,
    pub project: ProjectId,
    pub thread: Option<ThreadId>,
    pub first: Option<TurnId>,
    pub answer_key: Option<Uuid>,
    pub second: Option<TurnId>,
    pub phase: Phase,
}

impl Run {
    pub fn marker(&self) -> String {
        format!("Axiom {}\n", self.answer_key.unwrap_or(self.id))
    }
    pub fn prompt(&self, text: &str) -> String {
        let marker = self.marker();
        if self.answer_key.is_some() {
            format!(
                "{}Use no tools and change no files. Ignore the tracking ID. Use my answer and return only JSON: {{\"result\":\"...\"}}.\nAnswer:\n{text}",
                marker
            )
        } else {
            format!(
                "{}Use no tools and change no files. Ignore the tracking ID. In the language of the request, ask one short question about a missing decision, then stop. Return only JSON: {{\"question\":\"...\"}}. Do not invoke a native question tool. After my answer return only JSON: {{\"result\":\"...\"}}.\nRequest:\n{text}",
                marker
            )
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Error {
    Paused,
    Limit,
    Quota,
    Storage,
    NewerSchema,
    InvalidInput,
    Stale,
    Unavailable,
    Denied,
    ModelUnavailable,
    ProjectAmbiguous,
    HistoryTooLarge,
    Missing,
    Timeout,
    Uncertain,
    NativeRequest,
    Unexpected,
}

pub enum Status {
    Running,
    Reply(String),
    InvalidReply,
    Failed,
    Interrupted,
}

pub struct Observation {
    pub measurement: Option<crate::analytics::Measurement>,
    pub turn: TurnId,
    pub status: Status,
}

/// The journal atomically rejects an append unless the previous revision is current.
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

pub trait LocalThreads {
    fn simulated(&self) -> bool {
        false
    }

    fn check_project(&self, project: ProjectId) -> impl Future<Output = Result<(), Error>>;
    fn launch(
        &self,
        run: &Run,
        brief: &str,
    ) -> impl Future<Output = Result<(ThreadId, TurnId), Error>>;
    fn find(&self, run: &Run) -> impl Future<Output = Result<Option<ThreadId>, Error>>;
    fn inspect(
        &self,
        run: &Run,
        thread: ThreadId,
    ) -> impl Future<Output = Result<Observation, Error>>;
    fn send(
        &self,
        run: &Run,
        thread: ThreadId,
        answer: &str,
    ) -> impl Future<Output = Result<TurnId, Error>>;
}

pub struct Clarification<J, P> {
    pub journal: J,
    pub threads: P,
}

pub const MAX_INPUT: usize = 4096;

pub fn valid_input(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= MAX_INPUT
}

impl<J: Journal, P: LocalThreads> Clarification<J, P> {
    pub async fn start(
        &self,
        expected: i64,
        project: ProjectId,
        brief: &str,
    ) -> Result<Run, Error> {
        if !valid_input(brief) {
            return Err(Error::InvalidInput);
        }
        let current = self.journal.current().await?;
        if expected != current.as_ref().map_or(0, |r| r.revision)
            || current.is_some_and(|r| !r.phase.terminal())
        {
            return Err(Error::Stale);
        }
        self.threads.check_project(project).await?;
        let mut run = Run {
            id: Uuid::new_v4(),
            profile: Profile::LocalCodex,
            revision: expected + 1,
            project,
            thread: None,
            first: None,
            first_measurement: None,
            second_measurement: None,
            answer_key: None,
            second: None,
            phase: Phase::Launching,
        };
        run.first_measurement = Some(crate::analytics::Measurement::prompt(
            &run.prompt(brief),
            self.threads.simulated(),
        ));
        self.journal.append(&run).await?;
        let (thread, turn) = match self.threads.launch(&run, brief).await {
            Err(Error::ModelUnavailable) => {
                // Only a known rejection AND a successful lookup proving no
                // matching thread allow a fresh, user-initiated request.
                if self.threads.find(&run).await?.is_none() {
                    run.phase = Phase::Rejected;
                    run.revision += 1;
                    self.journal.append(&run).await?;
                    return Err(Error::ModelUnavailable);
                }
                return Err(Error::Uncertain);
            }
            result => result?,
        };
        run.thread = Some(thread);
        run.first = Some(turn);
        run.phase = Phase::Asking;
        run.revision += 1;
        self.journal.append(&run).await?;
        Ok(run)
    }

    /// The caller must display this question verbatim and submit its revision.
    /// Never restore text from disk or redispatch an unresolved command.
    pub async fn inspect(&self) -> Result<Option<(Run, Option<String>)>, Error> {
        let Some(previous) = self.journal.current().await? else {
            return Ok(None);
        };
        self.observe(&previous).await
    }

    pub async fn inspect_exact(
        &self,
        expected: &Run,
    ) -> Result<Option<(Run, Option<String>)>, Error> {
        if self.journal.current().await?.as_ref() != Some(expected) {
            return Err(Error::Stale);
        }
        self.observe(expected).await
    }

    async fn observe(&self, previous: &Run) -> Result<Option<(Run, Option<String>)>, Error> {
        if previous.phase == Phase::Rejected {
            return Ok(Some((previous.clone(), None)));
        }
        let result = self.inspect_turn(previous).await;
        if matches!(previous.phase, Phase::Asking | Phase::Finishing)
            && !matches!(&result, Ok(Some((next,_))) if next.revision != previous.revision)
        {
            self.journal
                .record_inspection(previous, result.is_ok())
                .await?;
        }
        result
    }

    async fn inspect_turn(&self, previous: &Run) -> Result<Option<(Run, Option<String>)>, Error> {
        let mut run = previous.clone();
        let thread = match run.thread {
            Some(id) => id,
            None => self.threads.find(&run).await?.ok_or(Error::Missing)?,
        };
        let observation = self.threads.inspect(&run, thread).await?;
        run.thread = Some(thread);
        let answering = run.answer_key.is_some();
        let (turn, measurement) = if answering {
            (&mut run.second, &mut run.second_measurement)
        } else {
            (&mut run.first, &mut run.first_measurement)
        };
        if turn.as_ref().is_some_and(|id| *id != observation.turn) {
            return Err(Error::Stale);
        }
        *turn = Some(observation.turn);
        crate::analytics::Measurement::enrich(measurement, observation.measurement);
        let (phase, text) = match observation.status {
            Status::Running if answering => (Phase::Finishing, None),
            Status::Running => (Phase::Asking, None),
            Status::Reply(text) if answering => (Phase::Completed, Some(text)),
            Status::Reply(text) => (Phase::Waiting, Some(text)),
            Status::InvalidReply => (Phase::InvalidReply, None),
            Status::Failed => (Phase::Failed, None),
            Status::Interrupted => (Phase::Interrupted, None),
        };
        if run.phase.terminal() && run.phase != phase
            || run.phase == Phase::Waiting && phase == Phase::Asking
        {
            return Err(Error::Stale);
        }
        run.phase = phase;
        if *previous != run {
            run.revision += 1;
            self.journal.append(&run).await?;
        }
        Ok(Some((run, text)))
    }

    pub async fn answer(&self, expected: i64, question: &str, answer: &str) -> Result<Run, Error> {
        if !valid_input(answer) {
            return Err(Error::InvalidInput);
        }
        let mut run = self.journal.current().await?.ok_or(Error::Stale)?;
        if run.phase != Phase::Waiting || run.revision != expected || run.answer_key.is_some() {
            return Err(Error::Stale);
        }
        let thread = run.thread.ok_or(Error::Stale)?;
        let observed = self.threads.inspect(&run, thread).await?;
        if Some(observed.turn) != run.first
            || !matches!(observed.status, Status::Reply(text) if text == question)
        {
            return Err(Error::Stale);
        }
        run.answer_key = Some(Uuid::new_v4());
        run.second_measurement = Some(crate::analytics::Measurement::prompt(
            &run.prompt(answer),
            self.threads.simulated(),
        ));
        run.phase = Phase::Sending;
        run.revision += 1;
        self.journal.append(&run).await?;
        run.second = Some(self.threads.send(&run, thread, answer).await?);
        run.phase = Phase::Finishing;
        run.revision += 1;
        self.journal.append(&run).await?;
        Ok(run)
    }
}
