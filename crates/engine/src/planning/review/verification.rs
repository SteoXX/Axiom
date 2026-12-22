//! Add read-only controls before endorsement. The original task checks stay
//! intact. An extra control cannot stand in for a planned acceptance check.
use super::*;
use crate::checks::{Availability, Selection, Stage};

impl Plan {
    pub fn supplemental(&self, id: &TaskId) -> bool {
        self.generated(id) && !self.has_setup(id)
    }

    pub fn generated(&self, id: &TaskId) -> bool {
        self.controls.contains(id)
    }

    /// A prerequisite can gate a suite without demonstrating its criterion.
    pub fn independent_control(&self, owner: &TaskId, check: &Check) -> bool {
        self.supplemental(owner)
            || self
                .setup
                .get(owner)
                .is_some_and(|checks| checks.contains(check))
    }

    pub fn has_setup(&self, task: &TaskId) -> bool {
        self.setup.contains_key(task)
    }

    fn expand_prerequisites(&mut self, workspace: &Workspace) -> Result<(), Invalid> {
        let count = self.tasks.len();
        let profile_for = |id| {
            workspace
                .registrations
                .iter()
                .find(|r| r.id == id)
                .and_then(|r| r.registration.profile.as_ref())
        };
        for index in 0..count {
            let task = &self.tasks[index];
            if !task.checks.iter().any(|c| {
                profile_for(c.repository)
                    .and_then(|p| p.lookup(&c.command))
                    .is_some_and(|d| !d.dependencies.is_empty())
            }) {
                continue;
            }
            let mut expanded = vec![];
            let mut setup = vec![];
            for check in &task.checks {
                if let Some(profile) = profile_for(check.repository) {
                    for command in profile.prerequisites(&check.command) {
                        let same =
                            |c: &Check| c.repository == check.repository && c.command == command;
                        if expanded.iter().any(same) {
                            continue;
                        }
                        if let Some(original) = task.checks.iter().find(|c| same(c)) {
                            expanded.push(original.clone());
                        } else {
                            let extra = Check {
                                command: command.into(),
                                ..check.clone()
                            };
                            setup.push(extra.clone());
                            expanded.push(extra);
                        }
                    }
                }
                if !expanded.contains(check) {
                    expanded.push(check.clone());
                }
            }
            if setup.is_empty() && expanded == task.checks {
                continue;
            }
            let mut owner = task.id.clone();
            if crate::execution::writer(task).is_some() {
                // A writer can run only one check. Give it the first build
                // and move its actual acceptance checks to a read-only task
                // with a fresh build in that suite's private output tree.
                let first = expanded
                    .first()
                    .ok_or_else(|| Invalid::Check(owner.clone()))?
                    .clone();
                let mut read = task.scopes.clone();
                for scope in &mut read {
                    scope.write.clear();
                }
                let consumer = self.add_control(vec![owner.clone()], read, expanded, false)?;
                if let Some(task) = self.tasks.last_mut() {
                    task.objective =
                        "Run prerequisites and verify the planned acceptance checks in one copy."
                            .into();
                }
                // Keep every original criterion in the worker prompt. The
                // single invocation still produces just one writer receipt.
                for check in &mut self.tasks[index].checks {
                    check.command.clone_from(&first.command);
                }
                self.setup
                    .insert(owner.clone(), self.tasks[index].checks.clone());
                for dependent in &mut self.tasks[..count] {
                    if dependent.dependencies.contains(&owner) {
                        dependent.dependencies.push(consumer.clone());
                    }
                }
                owner = consumer;
            } else {
                self.tasks[index].checks = expanded;
            }
            if !setup.is_empty() {
                self.setup.insert(owner, setup);
            }
        }
        Ok(())
    }

    pub(super) fn include_profiles(
        &mut self,
        workspace: &Workspace,
        input: &Input,
    ) -> Result<(), Invalid> {
        self.expand_prerequisites(workspace)?;
        let original = self.tasks.len();
        let mut final_checks = Vec::new();
        let mut scopes = Vec::new();
        for repo in &workspace.registrations {
            let Some(profile) = &repo.registration.profile else {
                continue;
            };
            let id = repo.id;
            let source = input.repository(id)?;
            let writers = self.tasks[..original]
                .iter()
                .flat_map(|t| {
                    t.scopes
                        .iter()
                        .filter(|s| s.repository == id && !s.write.is_empty())
                        .map(|s| (t.id.clone(), s.clone()))
                })
                .collect::<Vec<_>>();
            if !self.tasks[..original]
                .iter()
                .any(|t| t.scopes.iter().any(|s| s.repository == id))
            {
                continue;
            }
            let existing: BTreeSet<_> = self.tasks[..original]
                .iter()
                .flat_map(|t| &t.checks)
                .filter(|c| c.repository == id)
                .map(|c| c.command.clone())
                .collect();
            // Dependencies produce artifacts in one suite's private output.
            // A successful build in a different directory cannot supply them.
            let dependent: BTreeSet<_> = profile
                .checks
                .iter()
                .filter(|c| c.approved && c.compatible() && !existing.contains(&c.command))
                .flat_map(|c| profile.prerequisites(&c.command))
                .filter_map(|command| profile.lookup(command).map(|c| &c.id))
                .collect();
            let paths: Vec<_> = writers
                .iter()
                .flat_map(|(_, s)| s.write.iter().cloned())
                .collect();
            let selected = profile.select(
                Stage::Final,
                &Selection {
                    paths: &paths,
                    ..Default::default()
                },
            );
            let mut remaining = vec![];
            for (check, (include, _)) in profile.checks.iter().zip(selected) {
                if !include || (existing.contains(&check.command) && !dependent.contains(&check.id))
                {
                    continue;
                }
                remaining.push(Check {
                    repository: id,
                    // A control must fit the legacy scheduler's numbered slot.
                    // It is explicitly excluded from criterion decisions.
                    criterion: NonZeroU16::MIN,
                    command: check.command.clone(),
                });
            }
            if remaining.is_empty() {
                continue;
            }
            // Only place a fast control early when it has a single relevant
            // writer. The normal missing-check gate refreshes stale vectors.
            if writers.len() > 1 {
                let mut owners: BTreeMap<String, Vec<usize>> = BTreeMap::new();
                for (i, (_, scope)) in writers.iter().enumerate() {
                    let feedback = profile.select(
                        Stage::Task,
                        &Selection {
                            paths: &scope.write,
                            ..Default::default()
                        },
                    );
                    for (check, (include, _)) in profile.checks.iter().zip(feedback) {
                        if include
                            && check.dependencies.is_empty()
                            && !dependent.contains(&check.id)
                        {
                            owners.entry(check.command.clone()).or_default().push(i);
                        }
                    }
                }
                for (i, (writer, scope)) in writers.iter().enumerate() {
                    let mut fast = vec![];
                    remaining.retain(|c| {
                        if owners
                            .get(&c.command)
                            .is_some_and(|indices| indices == &[i])
                        {
                            fast.push(c.clone());
                            false
                        } else {
                            true
                        }
                    });
                    if fast.is_empty() {
                        continue;
                    }
                    let mut scope = scope.clone();
                    scope.write.clear();
                    let follow =
                        self.add_control(vec![writer.clone()], vec![scope], fast, false)?;
                    for task in &mut self.tasks[..original] {
                        if task.dependencies.contains(writer) {
                            task.dependencies.push(follow.clone());
                        }
                    }
                }
            }
            if !remaining.is_empty() {
                scopes.push(Scope {
                    repository: id,
                    read: source.read.clone(),
                    write: vec![],
                });
                final_checks.extend(remaining);
            }
        }
        let dependencies = self.tasks.iter().map(|t| t.id.clone()).collect();
        if !final_checks.is_empty() {
            self.add_control(dependencies, scopes, final_checks, true)?;
        }
        if !self.controls.is_empty() || !self.setup.is_empty() {
            Proposal::Plan {
                rationale: self.rationale.clone(),
                tasks: self.tasks.clone(),
            }
            .validate(input)?;
        }
        Ok(())
    }

    fn add_control(
        &mut self,
        dependencies: Vec<TaskId>,
        scopes: Vec<Scope>,
        checks: Vec<Check>,
        integrated: bool,
    ) -> Result<TaskId, Invalid> {
        let name = if integrated { "integrated" } else { "feedback" };
        let id = (1..=65)
            .filter_map(|n| TaskId::try_from(format!("verify-{name}-{n}")).ok())
            .find(|id| self.tasks.iter().all(|t| t.id != *id))
            .ok_or(Invalid::TaskCount)?;
        self.tasks.push(Task {
            id: id.clone(),
            title: if integrated {
                "Verify integrated profile"
            } else {
                "Verify affected component"
            }
            .into(),
            objective: "Run the approved controls independently of criterion checks.".into(),
            dependencies,
            scopes,
            checks,
            project: self.tasks[0].project,
            target: Target::Local,
            role: Role::Verifier,
            capabilities: vec![Capability::Read, Capability::Check],
            outputs: vec!["Verification receipts".into()],
        });
        self.controls.insert(id.clone());
        Ok(id)
    }
}

impl Generation {
    /// Recheck after edits and again at delivery. No incomplete or missing
    /// command can disappear by replacing a planned task.
    pub fn complete_profile(&self) -> bool {
        let (Some(workspace), Some(plan)) = (self.workspace.as_ref(), self.plan()) else {
            return false;
        };
        workspace.registrations.iter().all(|repo| {
            let Some(profile) = &repo.registration.profile else {
                return true;
            };
            let id = repo.id;
            if !plan
                .tasks
                .iter()
                .any(|t| t.scopes.iter().any(|s| s.repository == id))
            {
                return true;
            }
            profile.valid()
                && profile.revision > 0
                && plan.tasks.iter().all(|task| {
                    let mut done = BTreeSet::new();
                    task.checks.iter().filter(|k| k.repository == id).all(|k| {
                        profile.lookup(&k.command).is_some_and(|c| {
                            let ready =
                                c.compatible() && c.dependencies.iter().all(|d| done.contains(d));
                            done.insert(&c.id);
                            ready
                        })
                    })
                })
                && profile
                    .checks
                    .iter()
                    .filter(|c| c.approved && c.compatible())
                    .all(|c| {
                        !matches!(c.availability, Availability::Missing(_))
                            && plan.tasks.iter().any(|t| {
                                t.checks
                                    .iter()
                                    .any(|k| k.repository == id && k.command == c.command)
                            })
                    })
        })
    }
}

impl Plan {
    /// Only generated controls allow prioritization. Original criterion and
    /// repair checks keep their contractual order. A permutation cannot
    /// introduce another command or omit a check from the reviewed task.
    pub fn matches_suite(&self, task: &Task, commands: &[Check]) -> bool {
        if crate::execution::writer(task).is_some() {
            return commands.is_empty();
        }
        task.checks == commands
            || (self.supplemental(&task.id)
                && self.repair.is_none()
                && commands.len() == task.checks.len()
                && task
                    .checks
                    .iter()
                    .all(|c| commands.iter().filter(|v| *v == c).count() == 1))
    }
}
