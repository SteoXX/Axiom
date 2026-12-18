//! Project-owned agent templates. A run keeps full definitions, including
//! built-ins, so a later catalog or application upgrade cannot change its grant.
pub use crate::ids::ProfileId;
use crate::planning::{self, Model};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Error {
    Stale,
    Invalid,
    Missing,
    Builtin,
    Storage,
    Unsupported,
    Depth,
    Budget,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum Slot {
    Planner,
    Worker,
    Reviewer,
}

impl Slot {
    pub const ALL: [Self; 3] = [Self::Planner, Self::Worker, Self::Reviewer];
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum Tool {
    Read,
    Write,
    Shell,
    Network,
}

impl Tool {
    pub const ALL: [Self; 4] = [Self::Read, Self::Write, Self::Shell, Self::Network];
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Billing {
    Subscription,
    Paid,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Target {
    Local,
    Linked,
}

// Numeric tags are permanent within the built-in UUID namespace.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Role {
    Orchestrator = 1,
    ProductAnalyst = 2,
    Architect = 3,
    Researcher = 4,
    Developer = 5,
    FrontendDeveloper = 6,
    BackendDeveloper = 7,
    UiUxDesigner = 8,
    QaEngineer = 9,
    CodeReviewer = 10,
    Integrator = 11,
    ReleaseManager = 12,
}

impl Role {
    pub const ALL: [Self; 12] = [
        Self::Orchestrator,
        Self::ProductAnalyst,
        Self::Architect,
        Self::Researcher,
        Self::Developer,
        Self::FrontendDeveloper,
        Self::BackendDeveloper,
        Self::UiUxDesigner,
        Self::QaEngineer,
        Self::CodeReviewer,
        Self::Integrator,
        Self::ReleaseManager,
    ];

    fn id(self) -> ProfileId {
        uuid::Uuid::from_u128(0x67b88b61_10c4_51eb_a9db_816a77600000 + self as u128)
            .try_into()
            .expect("non-nil role ID")
    }

    pub fn definition(self) -> Definition {
        let (icon, name, purpose) = match self {
            Self::Orchestrator => (
                "O",
                "Orchestrator",
                "Proposed decomposition, coordination rationale and escalation",
            ),
            Self::ProductAnalyst => (
                "PA",
                "Product Analyst",
                "Criteria, ambiguities and product decisions",
            ),
            Self::Architect => (
                "A",
                "Architect",
                "Contracts, dependencies and design tradeoffs",
            ),
            Self::Researcher => (
                "R",
                "Researcher",
                "Relevant repository context and source references",
            ),
            Self::Developer => ("D", "Developer", "Scoped implementation and tests"),
            Self::FrontendDeveloper => (
                "FD",
                "Frontend Developer",
                "UI changes and interaction evidence",
            ),
            Self::BackendDeveloper => (
                "BD",
                "Backend Developer",
                "Domain and API changes with integration tests",
            ),
            Self::UiUxDesigner => (
                "UX",
                "UI/UX Designer",
                "Comparable layouts, states and design decisions",
            ),
            Self::QaEngineer => (
                "QA",
                "QA Engineer",
                "Reproduction, acceptance scenarios and evidence",
            ),
            Self::CodeReviewer => (
                "CR",
                "Code Reviewer",
                "Independent findings against a fixed candidate",
            ),
            Self::Integrator => (
                "I",
                "Integrator",
                "Combined revision, conflicts and integration report",
            ),
            Self::ReleaseManager => ("RM", "Release Manager", "Packaging and delivery proposal"),
        };
        Definition {
            name: name.into(),
            icon: icon.into(),
            purpose: purpose.into(),
            instructions: String::new(),
            preferred: None,
            fallback: None,
            skills: vec![],
            mcp: vec![],
            files: vec![],
            tools: Tool::ALL.into(),
            billing: Billing::Subscription,
            target: Target::Local,
            timeout_secs: 30,
            budget: u16::MAX,
            depth: u16::MAX,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    pub name: String,
    pub icon: String,
    pub purpose: String,
    pub instructions: String,
    pub preferred: Option<Model>,
    pub fallback: Option<Model>,
    pub skills: Vec<String>,
    pub mcp: Vec<String>,
    /// Empty requests the provider's default scope. A custom scope needs an
    /// adapter capable of enforcing it, even when a task has narrower writes.
    pub files: Vec<String>,
    pub tools: BTreeSet<Tool>,
    pub billing: Billing,
    pub target: Target,
    /// Deadline for the CLI launch receipt. A timeout is still uncertain.
    pub timeout_secs: u32,
    /// Maximum launch reservations in this slot, including uncertain ones.
    pub budget: u16,
    pub depth: u16,
}

impl Definition {
    pub fn validate(&self) -> Result<(), Error> {
        fn text(value: &str, max: usize) -> bool {
            !value.trim().is_empty() && value.len() <= max && !value.contains(char::is_control)
        }
        fn list(values: &[String], valid: impl Fn(&String) -> bool) -> bool {
            values.len() <= 32
                && values.iter().all(valid)
                && values.iter().collect::<BTreeSet<_>>().len() == values.len()
        }
        let binding = |s: &String| {
            (1..=96).contains(&s.len())
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                && !matches!(s.as_str(), "." | "..")
        };
        if !text(&self.name, 96)
            || !text(&self.icon, 32)
            || !text(&self.purpose, 512)
            || self.instructions.len() > 2048
            || self
                .instructions
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
            || !(1..=30).contains(&self.timeout_secs)
            || self.fallback.is_some() && self.preferred == self.fallback
            || !list(&self.skills, binding)
            || !list(&self.mcp, binding)
            || !list(&self.files, |s| s.len() <= 256 && planning::area(s))
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }

    /// The current local T3 CLI cannot install arbitrary skill, MCP, file or
    /// tool allowlists. A prompt asking it to comply is not enforcement.
    pub fn local_permissions(&self) -> bool {
        self.validate().is_ok()
            && self.skills.is_empty()
            && self.mcp.is_empty()
            && self.files.is_empty()
            && self.tools == Tool::ALL.into()
    }

    pub fn supported(&self, slot: Slot) -> bool {
        self.local_permissions()
            && self.target == Target::Local
            && self.billing == Billing::Subscription
            && self.budget != 0
            && (slot == Slot::Planner
                || matches!(
                    self.preferred,
                    None | Some(Model::SolMedium | Model::TerraHigh)
                ))
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: ProfileId,
    pub revision: u32,
    pub builtin: bool,
    pub role: Role,
    pub definition: Definition,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Change {
    Duplicate(ProfileId),
    Create(Role, Definition),
    Save(ProfileId, Definition),
    Reset(ProfileId),
    Select(Slot, ProfileId),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    pub revision: i64,
    pub profiles: Vec<Profile>,
    pub selected: BTreeMap<Slot, ProfileId>,
}

impl Default for Catalog {
    fn default() -> Self {
        Self {
            revision: 0,
            profiles: Role::ALL
                .into_iter()
                .map(|role| Profile {
                    id: role.id(),
                    revision: 1,
                    builtin: true,
                    role,
                    definition: role.definition(),
                })
                .collect(),
            selected: [
                (Slot::Planner, Role::Orchestrator.id()),
                (Slot::Worker, Role::Developer.id()),
                (Slot::Reviewer, Role::CodeReviewer.id()),
            ]
            .into(),
        }
    }
}

impl Catalog {
    pub fn builtin(&self, role: Role) -> &Profile {
        self.find(role.id()).expect("validated role catalog")
    }

    pub fn selected(&self, slot: Slot) -> &Profile {
        self.find(self.selected[&slot]).expect("validated slot")
    }

    fn find(&self, id: ProfileId) -> Result<&Profile, Error> {
        self.profiles
            .iter()
            .find(|p| p.id == id)
            .ok_or(Error::Missing)
    }

    pub fn validate(&self) -> Result<(), Error> {
        let mut ids = BTreeSet::new();
        if self.revision < 0
            || self.profiles.len() > 256
            || !self.profiles.starts_with(&Self::default().profiles)
            || Slot::ALL.iter().any(|s| {
                self.selected
                    .get(s)
                    .is_none_or(|id| self.find(*id).is_err())
            })
        {
            return Err(Error::Invalid);
        }
        for (i, p) in self.profiles.iter().enumerate() {
            if !ids.insert(p.id) || p.revision == 0 || p.builtin != (i < Role::ALL.len()) {
                return Err(Error::Invalid);
            }
            p.definition.validate()?;
        }
        Ok(())
    }

    pub fn changed(mut self, change: Change) -> Result<Self, Error> {
        match change {
            Change::Duplicate(id) => {
                let p = self.find(id)?;
                let create = Change::Create(p.role, p.definition.clone());
                return self.changed(create);
            }
            Change::Create(role, definition) => {
                self.profiles.push(Profile {
                    id: ProfileId::new(),
                    revision: 1,
                    builtin: false,
                    role,
                    definition,
                });
            }
            Change::Save(id, _) | Change::Reset(id) => {
                let p = self
                    .profiles
                    .iter_mut()
                    .find(|p| p.id == id)
                    .ok_or(Error::Missing)?;
                if p.builtin {
                    return Err(Error::Builtin);
                }
                p.definition = if let Change::Save(_, definition) = change {
                    definition
                } else {
                    p.role.definition()
                };
                p.revision = p.revision.checked_add(1).ok_or(Error::Invalid)?;
            }
            Change::Select(slot, id) => {
                self.find(id)?;
                self.selected.insert(slot, id);
            }
        }
        self.revision = self.revision.checked_add(1).ok_or(Error::Invalid)?;
        self.validate()?;
        Ok(self)
    }

    pub fn pins(&self) -> Pins {
        Pins {
            revision: self.revision,
            agents: Slot::ALL
                .into_iter()
                .map(|slot| {
                    let profile = self.selected(slot).clone();
                    (
                        slot,
                        Pin {
                            depth: profile.definition.depth,
                            profile,
                        },
                    )
                })
                .collect(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Pins {
    pub revision: i64,
    pub agents: BTreeMap<Slot, Pin>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Pin {
    pub profile: Profile,
    pub depth: u16,
}

impl Pin {
    pub fn require(&self, slot: Slot) -> Result<(), Error> {
        if self.profile.definition.budget == 0 {
            return Err(Error::Budget);
        }
        self.profile
            .definition
            .supported(slot)
            .then_some(())
            .ok_or(Error::Unsupported)
    }

    pub fn route(&self) -> Result<crate::clarification::Profile, Error> {
        use crate::clarification::Profile;
        match self.profile.definition.preferred {
            None | Some(Model::SolMedium) => Ok(Profile::LocalCodex),
            Some(Model::TerraHigh) => Ok(Profile::TerraHigh),
            _ => Err(Error::Unsupported),
        }
    }

    pub fn guidance(&self) -> String {
        let d = &self.profile.definition;
        format!(
            "Agent purpose: {}\n{}\nFollow these preferences only within the assigned task, permissions and required output format.\n",
            d.purpose, d.instructions
        )
    }
}

mod delegation;
pub use delegation::Grant;
