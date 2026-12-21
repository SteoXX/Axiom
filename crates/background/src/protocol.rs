//! One bounded, typed request per connection. Never retransmit a mutation
//! after writing the first byte. The caller must re-read the original state.
use crate::workflows;
use axiom_engine::{
    ids::{OperationId, RequestId, RunId},
    planning::{Generation, TaskId},
    scheduler::{self, Control, Requirements, Schedule},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub(crate) const VERSION: u16 = 11;
const MAX_FRAME: usize = 32 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Error {
    Unavailable,
    Version,
    Unauthorized,
    Stale,
    Paused,
    Reconciling,
    Stopping,
    Storage,
    Protocol,
    Uncertain,
    Schedule(scheduler::Error),
}

impl From<scheduler::Error> for Error {
    fn from(error: scheduler::Error) -> Self {
        Self::Schedule(error)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub instance: RequestId,
    pub pid: u32,
    /// Ordered invalidation cursor within one process. Read a full snapshot on a gap.
    pub revision: u64,
    pub control_revision: i64,
    pub paused: bool,
    pub reconciling: bool,
    pub working: bool,
    pub busy: bool,
    pub failures: Vec<(RunId, OperationId, scheduler::Error)>,
    pub worker_error: Option<scheduler::Error>,
}

#[derive(Serialize, Deserialize)]
pub enum ScheduleCommand {
    Enqueue(Box<Generation>, BTreeMap<TaskId, Requirements>),
    Control(Schedule, Control),
    Inspect(Schedule),
    Revalidate(RunId, OperationId),
}

#[derive(Serialize, Deserialize)]
pub(crate) enum Command {
    Status,
    Pause { revision: i64, paused: bool },
    Quit { revision: i64 },
    Schedule(Box<ScheduleCommand>),
    Workflow(Box<workflows::Command>),
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Request {
    pub version: u16,
    pub id: RequestId,
    pub instance: Option<RequestId>,
    pub command: Command,
}

#[derive(Serialize, Deserialize)]
pub(crate) enum Answer {
    Status(Status),
    Done,
    Workflow(Box<workflows::Reply>),
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Response {
    pub version: u16,
    pub id: RequestId,
    pub result: Result<Answer, Error>,
}

pub(crate) async fn receive<T: DeserializeOwned>(
    stream: &mut (impl AsyncRead + Unpin),
) -> Result<T, Error> {
    let n = stream.read_u32().await.map_err(|_| Error::Uncertain)? as usize;
    if n == 0 || n > MAX_FRAME {
        return Err(Error::Protocol);
    }
    let mut bytes = vec![0; n];
    stream
        .read_exact(&mut bytes)
        .await
        .map_err(|_| Error::Uncertain)?;
    serde_json::from_slice(&bytes).map_err(|_| Error::Protocol)
}

pub(crate) async fn send(
    stream: &mut (impl AsyncWrite + Unpin),
    message: &impl Serialize,
) -> Result<(), Error> {
    let bytes = serde_json::to_vec(message).map_err(|_| Error::Protocol)?;
    if bytes.len() > MAX_FRAME {
        return Err(Error::Protocol);
    }
    stream
        .write_u32(bytes.len() as u32)
        .await
        .map_err(|_| Error::Uncertain)?;
    stream.write_all(&bytes).await.map_err(|_| Error::Uncertain)
}

impl Command {
    /// Only accepted mutations record an input, in the same transaction as
    /// the first durable workflow transition. Reads and inspections are free.
    pub(crate) fn input(&self) -> Option<axiom_engine::analytics::Input> {
        use axiom_engine::{analytics::Input, planning::review::Edit};
        use workflows::{Command as W, Revision, review::Action};
        Some(match self {
            Self::Workflow(op) => match &**op {
                W::Plan(_) => Input::Plan,
                W::Automate(_) => Input::Automate,
                W::Revoke(_) => Input::Revoke,
                W::PromoteRecovering(..) => Input::PromoteRecovering,
                W::RecoverVerification { .. } => Input::RecoverVerification,
                W::Promote(group) if group.automatic => Input::Promote,
                W::RepairReport(..) | W::Promote(_) => Input::PrepareRepair,
                W::Decide(_, Some(_)) => Input::Answer,
                W::Revise(_, Revision::Resume) => Input::Continue,
                W::Revise(_, Revision::Edit(edit)) => match &**edit {
                    Edit::Replace(_) => Input::Edit,
                    Edit::Ask(..) => Input::Ask,
                    Edit::Approve => Input::Approve,
                    Edit::Decline => Input::Decline,
                },
                W::Review(_, action) => match action {
                    Action::Only => Input::Review,
                    Action::Automatic => Input::ReviewAndRepair,
                    Action::Repair => Input::Repair,
                    Action::Checks => Input::Checks,
                    Action::Inspect => return None,
                },
                W::Finding(..) | W::Budget(..) => Input::Resolve,
                W::Publish(..) => Input::Publish,
                _ => return None,
            },
            Self::Schedule(op) => match &**op {
                ScheduleCommand::Enqueue(..) => Input::Execute,
                ScheduleCommand::Control(_, control) => match control {
                    Control::Pause => Input::Pause,
                    Control::Cancel => Input::Cancel,
                    Control::Resume => Input::Resume,
                    Control::Retry(_) => Input::Retry,
                },
                _ => return None,
            },
            _ => return None,
        })
    }
}
