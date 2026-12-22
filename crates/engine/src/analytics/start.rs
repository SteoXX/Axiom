use crate::{
    clarification::{ThreadId, TurnId},
    ids::{OperationId, ProfileId},
    planning::{Model, Revision, TaskId},
    settings::Limit,
};
use serde::{Deserialize, Serialize};

use super::Measurement;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub enum Role {
    Planning,
    Worker,
    Repair,
    Review,
    Clarification,
}

impl Role {
    pub const ALL: [Self; 5] = [
        Self::Planning,
        Self::Worker,
        Self::Repair,
        Self::Review,
        Self::Clarification,
    ];

    pub fn limit(self) -> Limit {
        match self {
            Self::Planning => Limit::PlanningStarts,
            Self::Worker => Limit::WorkerStarts,
            Self::Repair => Limit::RepairStarts,
            Self::Review => Limit::ReviewStarts,
            Self::Clarification => Limit::ClarificationStarts,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TurnBinding {
    pub thread: ThreadId,
    pub turn: TurnId,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Start {
    pub role: Role,
    pub task: Option<TaskId>,
    pub operation: Option<OperationId>,
    pub plan_revision: Option<Revision>,
    pub agent: Option<String>,
    pub agent_id: Option<ProfileId>,
    pub agent_revision: Option<u32>,
    pub requested: Option<Model>,
    pub binding: Option<TurnBinding>,
    pub measurement: Option<Measurement>,
    pub elapsed_secs: Option<u64>,
    pub prepared_prompt_bytes: Option<u64>,
    pub retry: Option<bool>,
    pub continuation: bool,
    /// Imported bindings can predate their corresponding intent record.
    pub reserved: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Budget {
    pub remaining_starts: Option<u64>,
    pub remaining_by_role: std::collections::BTreeMap<Role, u64>,
    pub independent_review_reserved: bool,
    pub requires_tokens: bool,
    pub token_warning: Option<u64>,
    pub observed_tokens: Option<u64>,
    /// A known subtotal may trigger a warning even with incomplete coverage.
    pub token_warning_reached: bool,
    pub remaining_minutes: Option<u64>,
    pub max_prompt_bytes: Option<u64>,
}
