//! A linked target is a T3 reference. An inventory entry never grants execution.
use crate::provider::DiscoveryError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct EnvironmentId(Uuid);

impl TryFrom<String> for EnvironmentId {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Uuid::try_parse(&value)
            .ok()
            .filter(|id| !id.is_nil() && id.to_string() == value)
            .map(Self)
            .ok_or("invalid environment ID")
    }
}

impl std::fmt::Display for EnvironmentId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub enum Target {
    #[default]
    Local,
    Linked(Option<EnvironmentId>),
}

impl Target {
    /// All local adapters, including direct harnesses, are ineligible even
    /// before a linked ID has been picked or when it disappears.
    pub fn local_adapter<T>(self, acquire: impl FnOnce() -> T) -> Option<T> {
        match self {
            Self::Local => Some(acquire()),
            Self::Linked(_) => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Reachable,
    Unreachable,
    Expired,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Access {
    ReadOnly,
    ApprovalRequired,
    AutoAcceptEdits,
    Auto,
    FullAccess,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub status: Status,
    pub access: Access,
}

impl Link {
    pub fn can_suggest_handoff(self) -> bool {
        self.status == Status::Reachable && self.access != Access::ReadOnly
    }
}

pub type Inventory = BTreeMap<EnvironmentId, Link>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LinkError {
    Discovery(DiscoveryError),
    Unsupported,
    Unverified,
    ServerOffline,
    ServerUnverified,
}

impl From<DiscoveryError> for LinkError {
    fn from(error: DiscoveryError) -> Self {
        Self::Discovery(error)
    }
}

pub trait LinkedEnvironments {
    fn links(&self) -> impl Future<Output = Result<Inventory, LinkError>> + Send;
}
