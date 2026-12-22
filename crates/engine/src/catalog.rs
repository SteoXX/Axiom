//! Registration changes affect the local catalog only. Active work is projected
//! from the original journals, never copied into catalog history.
use crate::{
    clarification::ProjectId,
    ids::{RepositoryId, RunId},
    implementation::TestCommand,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Target {
    Local(PathBuf),
    T3(String),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Registration {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<crate::checks::Profile>,
    pub target: Target,
    pub base: String,
    pub checks: Vec<String>,
}

impl Registration {
    pub fn validate(&self) -> Result<(), Error> {
        match &self.target {
            Target::Local(path) if !path.is_absolute() || path.to_str().is_none() => {
                return Err(Error::Checkout);
            }
            Target::T3(reference) if !label(reference, 1024) => return Err(Error::Reference),
            _ => {}
        }
        let base = &self.base;
        if base.is_empty()
            || base.len() > 255
            || matches!(base.as_str(), "HEAD" | "@")
            || base.starts_with('-')
            || base.ends_with('.')
            || base.contains("..")
            || base.contains("@{")
            || base.contains([' ', '~', '^', ':', '?', '*', '[', '\\'])
            || base.chars().any(char::is_control)
            || base
                .split('/')
                .any(|part| part.is_empty() || part.starts_with('.') || part.ends_with(".lock"))
        {
            return Err(Error::Base);
        }
        if self.profile.as_ref().is_some_and(|p| {
            !matches!(self.target, Target::Local(_)) || !p.valid() || self.checks != p.commands()
        }) || self.checks.is_empty()
            || self.checks.len() > 32
            || self
                .checks
                .iter()
                .any(|text| TestCommand::parse(text).is_err())
        {
            return Err(Error::Checks);
        }
        Ok(())
    }
}

fn label(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.len() <= max
        && value == value.trim()
        && !value.chars().any(char::is_control)
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Repository {
    pub id: RepositoryId,
    pub registration: Registration,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    /// Optional binding to the original local clarification workflow.
    pub local_t3: Option<ProjectId>,
    pub archived: bool,
    pub repositories: Vec<Repository>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalog {
    pub revision: i64,
    pub projects: Vec<Project>,
    #[serde(skip)]
    pub active: Vec<Active>,
    /// Functional checks have no scheduled run. Their own durable intent
    /// keeps the original registration available for inspection.
    #[serde(skip)]
    pub pending_checks: Vec<(ProjectId, RepositoryId)>,
    /// Pending plans from before catalog registration. Never infer ownership
    /// from a shared T3 project, a matching name or a reused filesystem path.
    #[serde(skip)]
    pub unassigned: Vec<Active>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Active {
    pub project: ProjectId,
    pub run: RunId,
    pub work: Work,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Work {
    Clarification,
    Implementation(RepositoryId),
    Planning,
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub enum Change {
    Create(String, Option<ProjectId>),
    Recover(ProjectId, String),
    Edit(ProjectId, String, Option<ProjectId>),
    Archive(ProjectId),
    Restore(ProjectId),
    Remove(ProjectId),
    Attach(ProjectId, Registration),
    Update(ProjectId, RepositoryId, Registration),
    Detach(ProjectId, RepositoryId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Error {
    /// A mutation may have completed before its reply was lost.
    Unconfirmed,
    Name,
    Reference,
    Duplicate,
    Base,
    Checks,
    Checkout,
    Busy,
    Archived,
    Stale,
    Storage,
    SavedNeedsRefresh,
    NewerSchema,
}

impl Catalog {
    pub fn project(&self, id: ProjectId) -> Option<&Project> {
        self.projects.iter().find(|p| p.id == id)
    }

    pub fn busy(&self, id: ProjectId) -> bool {
        self.active.iter().any(|a| a.project == id)
            || self
                .pending_checks
                .iter()
                .any(|(project, _)| *project == id)
    }

    fn editable(&mut self, id: ProjectId) -> Result<&mut Project, Error> {
        let project = self
            .projects
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or(Error::Stale)?;
        if project.archived {
            return Err(Error::Archived);
        }
        Ok(project)
    }

    /// The caller resolves local roots and verifies journal revisions at commit.
    /// No transition issues a checkout, provider, or file removal operation.
    pub fn apply(mut self, change: Change) -> Result<Self, Error> {
        use Change::*;
        match change {
            Create(ref name, t3) | Edit(_, ref name, t3) => {
                if !label(name, 160) {
                    return Err(Error::Name);
                }
                let editing = match change {
                    Edit(id, ..) => Some(id),
                    _ => None,
                };
                if self.projects.iter().any(|p| {
                    Some(p.id) != editing && (p.name == *name || (t3.is_some() && p.local_t3 == t3))
                }) {
                    return Err(Error::Duplicate);
                }
                if let Some(id) = editing {
                    let busy = self.busy(id);
                    let project = self.editable(id)?;
                    if busy && project.local_t3 != t3 {
                        return Err(Error::Busy);
                    }
                    project.name = name.clone();
                    project.local_t3 = t3;
                } else {
                    self.projects.push(Project {
                        id: ProjectId::parse(&Uuid::new_v4().to_string())
                            .map_err(|_| Error::Storage)?,
                        name: name.clone(),
                        local_t3: t3,
                        archived: false,
                        repositories: Vec::new(),
                    });
                }
            }
            Recover(id, name) => {
                if !label(&name, 160) {
                    return Err(Error::Name);
                }
                if self.projects.iter().any(|p| p.name == name || p.id == id) {
                    return Err(Error::Duplicate);
                }
                if !self.unassigned.iter().any(|a| a.project == id) {
                    return Err(Error::Stale);
                }
                self.projects.push(Project {
                    id,
                    name,
                    local_t3: None,
                    archived: false,
                    repositories: Vec::new(),
                });
                let (recovered, rest) = self
                    .unassigned
                    .into_iter()
                    .partition::<Vec<_>, _>(|a| a.project == id);
                self.active.extend(recovered);
                self.unassigned = rest;
            }
            Restore(id) => {
                let p = self
                    .projects
                    .iter_mut()
                    .find(|p| p.id == id && p.archived)
                    .ok_or(Error::Stale)?;
                p.archived = false;
            }
            Archive(id) | Remove(id) => {
                if self.busy(id) {
                    return Err(Error::Busy);
                }
                if matches!(change, Archive(_)) {
                    self.editable(id)?.archived = true;
                } else {
                    let index = self
                        .projects
                        .iter()
                        .position(|p| p.id == id)
                        .ok_or(Error::Stale)?;
                    self.projects.remove(index);
                }
            }
            Attach(id, ref registration) | Update(id, _, ref registration) => {
                registration.validate()?;
                let editing = match change {
                    Update(_, repo, _) => Some(repo),
                    _ => None,
                };
                if self
                    .projects
                    .iter()
                    .flat_map(|p| &p.repositories)
                    .any(|r| Some(r.id) != editing && r.registration.target == registration.target)
                {
                    return Err(Error::Duplicate);
                }
                if editing.is_some() && self.busy(id) {
                    return Err(Error::Busy);
                }
                let repositories = &mut self.editable(id)?.repositories;
                if let Some(repo) = editing {
                    let r = repositories
                        .iter_mut()
                        .find(|r| r.id == repo)
                        .ok_or(Error::Stale)?;
                    if std::mem::discriminant(&r.registration.target)
                        != std::mem::discriminant(&registration.target)
                    {
                        return Err(Error::Reference);
                    }
                    r.registration = registration.clone();
                } else {
                    repositories.push(Repository {
                        id: RepositoryId::new(),
                        registration: registration.clone(),
                    });
                }
            }
            Detach(id, repo) => {
                if self.busy(id) {
                    return Err(Error::Busy);
                }
                let repos = &mut self.editable(id)?.repositories;
                let index = repos
                    .iter()
                    .position(|r| r.id == repo)
                    .ok_or(Error::Stale)?;
                repos.remove(index);
            }
        }
        self.revision = self.revision.checked_add(1).ok_or(Error::Storage)?;
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Change::*;

    #[test]
    fn only_a_known_unassigned_plan_can_restore_its_project_identity() {
        let id = ProjectId::parse("01111111-2222-4333-a444-555555555555").unwrap();
        let mut catalog = Catalog::default();
        assert_eq!(
            catalog.clone().apply(Recover(id, "Editor".into())),
            Err(Error::Stale)
        );
        let active = Active {
            project: id,
            run: RunId::new(),
            work: Work::Planning,
        };
        catalog.unassigned.push(active);
        let recovered = catalog.apply(Recover(id, "Editor".into())).unwrap();
        let project = recovered.project(id).unwrap();
        assert!(project.local_t3.is_none() && project.repositories.is_empty());
        assert_eq!(recovered.active, [active]);
        assert!(recovered.unassigned.is_empty());
        assert_eq!(recovered.apply(Remove(id)), Err(Error::Busy));
    }

    #[test]
    fn archived_projects_reserve_names_and_active_work_blocks_removal() {
        let mut catalog = Catalog::default()
            .apply(Create("Editor".into(), None))
            .unwrap();
        let id = catalog.projects[0].id;
        catalog.active.push(Active {
            project: id,
            run: RunId::new(),
            work: Work::Clarification,
        });
        assert_eq!(catalog.clone().apply(Remove(id)), Err(Error::Busy));
        assert_eq!(catalog.clone().apply(Archive(id)), Err(Error::Busy));
        catalog.active.clear();
        let archived = catalog.apply(Archive(id)).unwrap();
        assert_eq!(
            archived.clone().apply(Create("Editor".into(), None)),
            Err(Error::Duplicate)
        );
        assert_eq!(
            archived.clone().apply(Edit(id, "App".into(), None)),
            Err(Error::Archived)
        );
        let restored = archived.apply(Restore(id)).unwrap();
        assert!(restored.apply(Remove(id)).unwrap().projects.is_empty());
    }

    #[test]
    fn profiles_accept_multiple_commands_and_reject_invalid_refs_or_empty_checks() {
        let mut registration = Registration {
            profile: None,
            target: Target::T3("opaque/α".into()),
            base: "release/2026".into(),
            checks: vec!["cargo test".into(), "cargo fmt --check".into()],
        };
        assert_eq!(registration.validate(), Ok(()));
        for base in [
            "-x", "HEAD", "a/.b", "a..b", "a.lock/b", "foo/", "a b", "a@{1}",
        ] {
            registration.base = base.into();
            assert_eq!(registration.validate(), Err(Error::Base));
        }
        registration.base = "main".into();
        registration.checks = vec!["test '".into()];
        assert_eq!(registration.validate(), Err(Error::Checks));
        registration.checks.clear();
        assert_eq!(registration.validate(), Err(Error::Checks));
    }
}
