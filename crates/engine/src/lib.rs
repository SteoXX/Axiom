//! In-process application boundary for the local workspace.

pub mod provider;
#[derive(Default)]
pub struct Engine {
    workspace: WorkspaceSnapshot,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkspaceSnapshot {
    pub project_count: usize,
}

impl Engine {
    pub fn workspace(&self) -> WorkspaceSnapshot {
        self.workspace
    }
}
pub mod analytics;
pub mod catalog;
pub mod clarification;
pub mod decisions;
pub mod defects;
pub mod delivery;
pub mod execution;
pub mod feature;
pub mod history;
pub mod ids;
pub mod implementation;
pub mod inspection;
pub mod journeys;
pub mod linked;
pub mod parallel;
pub mod planning;
pub mod product;
pub mod profiles;
pub mod quality;
pub mod routing;
pub mod scheduler;
pub mod settings;
pub mod verification;
pub mod checks;
