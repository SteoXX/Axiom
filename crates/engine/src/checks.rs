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
    /// Assigned by the catalog, so revoking and restoring never revives a grant.
    #[serde(default)]
    pub revision: i64,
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
    /// The original planner and receipt schema use command text as a key.
    /// Leading whitespace changes neither argv nor quoted arguments. Only
    /// disambiguate equal text across directories, before consent.
    pub fn distinguish_directories(&mut self) {
        let mut keys = BTreeMap::new();
        for check in &mut self.checks {
            while keys
                .get(&check.command)
                .is_some_and(|cwd| cwd != &check.cwd)
            {
                check.command.insert(0, ' ');
            }
            keys.insert(check.command.clone(), check.cwd.clone());
        }
    }

    pub fn commands(&self) -> Vec<String> {
        self.checks
            .iter()
            .filter(|c| c.approved)
            .map(|c| c.command.clone())
            .collect()
    }
}

impl Profile {
    /// Command text remains the key used by existing plans and receipts.
    /// Reject ambiguous lookups and require a topological execution order.
    pub fn valid(&self) -> bool {
        use crate::{implementation::TestCommand, planning::area};
        use std::collections::BTreeSet;
        if self.incomplete {
            return false;
        }
        let mut ids = BTreeSet::new();
        let mut approved = BTreeSet::new();
        let mut commands = BTreeSet::new();
        let mut invocations = BTreeSet::new();
        for c in &self.checks {
            if c.id.0.trim().is_empty() || !ids.insert(&c.id) {
                return false;
            }
            if c.required && !c.approved && c.compatible() {
                return false;
            }
            if !c.approved {
                continue;
            }
            let Ok(command) = TestCommand::parse(&c.command) else {
                return false;
            };
            if !area(&c.cwd)
                || !(1..=300).contains(&c.timeout_secs)
                || c.name.trim().is_empty()
                || !commands.insert(&c.command)
                || !invocations.insert((&c.cwd, command.program, command.args))
                || !c.dependencies.iter().all(|id| approved.contains(id))
            {
                return false;
            }
            approved.insert(&c.id);
        }
        (1..=32).contains(&approved.len())
    }

    /// Profiles have already passed topological validation at registration.
    pub fn prerequisites(&self, command: &str) -> Vec<&str> {
        use std::collections::BTreeSet;
        let Some(check) = self.lookup(command) else {
            return vec![];
        };
        let mut needed: BTreeSet<_> = check.dependencies.iter().collect();
        let mut commands = vec![];
        for prior in self.checks.iter().rev() {
            if needed.contains(&prior.id) {
                needed.extend(prior.dependencies.iter());
                commands.push(prior.command.as_str());
            }
        }
        commands.reverse();
        commands
    }

    pub fn lookup(&self, command: &str) -> Option<&Definition> {
        self.checks
            .iter()
            .find(|c| c.approved && c.command == command)
    }
}

impl Definition {
    pub fn compatible(&self) -> bool {
        let os = std::env::consts::OS;
        let platform = format!("{os}/{}", std::env::consts::ARCH);
        self.platforms.is_empty() || self.platforms.iter().any(|p| p == os || p == &platform)
    }
}

mod selection;
pub use selection::{Coverage, Reason, Selection, Stage};
