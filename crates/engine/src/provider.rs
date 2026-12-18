//! Discovery describes the local interface. It grants no execution permissions.

use std::collections::BTreeMap;

pub trait Discover {
    fn discover(&self) -> impl Future<Output = Result<Discovery, DiscoveryError>> + Send;
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscoveryError {
    Missing,
    InvalidPath,
    Launch,
    Denied,
    Timeout,
    Failed,
    InvalidOutput,
}

#[derive(
    serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord,
)]
pub enum Operation {
    Status,
    Start,
    Send,
    Show,
    List,
    Configure,
    StartAndWait,
    SendAndWait,
    Stop,
    Resume,
    Usage,
    LinkedTarget,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    Supported,
    Unsupported,
    Unverified,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Readiness {
    Ready,
    NotReady,
    Unverified,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Discovery {
    pub version: String,
    pub server: Readiness,
    pub provider: Readiness,
    /// Controls available with structured output. An omitted probe is unverified.
    pub controls: BTreeMap<Operation, Support>,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rejected {
    pub operation: Operation,
    pub support: Support,
}

impl Discovery {
    pub fn support(&self, operation: Operation) -> Support {
        self.controls
            .get(&operation)
            .copied()
            .unwrap_or(Support::Unverified)
    }

    /// Check the adapter contract before constructing a dispatch.
    /// Callers must still establish readiness, permissions and target identity.
    pub fn require(&self, operation: Operation) -> Result<(), Rejected> {
        match self.support(operation) {
            Support::Supported => Ok(()),
            support => Err(Rejected { operation, support }),
        }
    }
}
