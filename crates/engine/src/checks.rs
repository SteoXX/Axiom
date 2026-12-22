//! Static inventory and operator choices. A proposal grants no permission.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct CheckId(pub String);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    Formatting,
    Lint,
    StaticAnalysis,
    Compilation,
    Unit,
    Integration,
    Functional,
    Ui,
    NativeSmoke,
    Documentation,
    Custom,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Availability {
    Available,
    Suggested,
    Missing(Vec<String>),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Definition {
    pub id: CheckId,
    pub name: String,
    pub origin: String,
    pub command: String,
    pub cwd: String,
    pub paths: Vec<String>,
    pub prerequisites: Vec<String>,
    pub platforms: Vec<String>,
    pub kind: Kind,
    pub dependencies: Vec<CheckId>,
    pub timeout_secs: u64,
    pub approved: bool,
    pub required: bool,
    pub availability: Availability,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    /// Traversal or an input read could not finish within safe limits.
    #[serde(default)]
    pub incomplete: bool,
    pub technologies: Vec<String>,
    /// Repository-relative component root to its direct local dependencies.
    pub components: BTreeMap<String, Vec<String>>,
    pub signals: Vec<String>,
    pub partial: Vec<String>,
    pub checks: Vec<Definition>,
    /// Repository-relative configuration and executable inputs to SHA-256.
    pub inputs: BTreeMap<String, String>,
}
impl Profile {
    pub fn commands(&self) -> Vec<String> {
        self.checks
            .iter()
            .filter(|c| c.approved)
            .map(|c| c.command.clone())
            .collect()
    }
}
