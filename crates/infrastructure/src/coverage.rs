//! A read-only view over original receipts. Delivery and review independently
//! reconstruct the integrated candidate and check the approved graph.
use crate::{SqliteJournal, check_profiles, scheduler};
use axiom_engine::{
    catalog::Target,
    checks::{Availability, Coverage, Definition, Reason, Selection, Stage},
    clarification::ProjectId,
    execution,
    feature::Error,
    ids::{RepositoryId, RunId},
    implementation::{CommitId, Evidence},
    planning::{Journal, TaskId},
    scheduler::{State, TaskState},
};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResultRow {
    pub task: TaskId,
    pub status: Coverage,
    pub sha: CommitId,
    pub duration_ms: u64,
    pub criteria: Vec<u16>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Row {
    pub check: Definition,
    pub preflight: (bool, Reason),
    pub feedback: (bool, Reason),
    pub integrated: (bool, Reason),
    pub status: Coverage,
    pub results: Vec<ResultRow>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Report {
    pub repository: RepositoryId,
    pub revision: i64,
    pub stale: bool,
    pub ui_gap: bool,
    pub incomplete: bool,
    pub rows: Vec<Row>,
}

fn status(e: &Evidence, accepted: bool, stale: bool) -> Coverage {
    if stale || e.checkout_changed {
        Coverage::Stale
    } else if e.exit.is_none() {
        Coverage::Inconclusive
    } else if e.exit == Some(0) && accepted {
        Coverage::Passed
    } else {
        Coverage::Failed
    }
}

fn missing_ui_evidence(changes: &Selection<'_>, rows: &[Row]) -> bool {
    let measured = |paths: &[String]| {
        rows.iter().any(|row| {
            row.status == Coverage::Passed && row.check.interactive() && row.check.applies_to(paths)
        })
    };
    let mut scoped = false;
    for path in changes.paths {
        let paths = std::slice::from_ref(path);
        if (Selection {
            paths,
            ..Default::default()
        })
        .ui()
        {
            scoped = true;
            if !measured(paths) {
                return true;
            }
        }
    }
    !scoped && changes.ui() && !measured(changes.paths)
}

impl SqliteJournal {
    /// Priority only. A receipt from an older attempt never clears a new check.
    pub(crate) async fn prior_failures(
        &self,
        run: RunId,
        repository: RepositoryId,
    ) -> Result<Vec<String>, Error> {
        sqlx::query_scalar(
            "SELECT DISTINCT json_extract(c.value,'$.command')
             FROM schedules s JOIN current_integrations i ON i.operation=s.operation
             JOIN json_each(i.state,'$.suite.commands') c
             JOIN json_each(i.state,'$.suite.evidence') e ON e.key=c.key
             WHERE s.run_id=? AND json_extract(c.value,'$.repository')=?
             AND (json_extract(e.value,'$.exit')<>0
                  OR json_extract(i.state,'$.suite.verdicts['||e.key||']')=0)
             ORDER BY 1",
        )
        .bind(run.to_string())
        .bind(repository.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(|_| Error::Storage)
    }

    pub async fn coverage(&self, run: RunId) -> Result<Vec<Report>, Error> {
        let Some(g) = self.generation(run).await.map_err(|_| Error::Storage)? else {
            return Ok(vec![]);
        };
        let Some(workspace) = &g.workspace else {
            return Ok(vec![]);
        };
        if !workspace
            .registrations
            .iter()
            .any(|r| r.registration.profile.is_some())
        {
            return Ok(vec![]);
        }
        let Some(plan) = g.plan() else {
            return Ok(vec![]);
        };
        let catalog = self.catalog().await.map_err(|_| Error::Storage)?;
        let schedule = scheduler::load(
            &mut *self.pool.acquire().await.map_err(|_| Error::Storage)?,
            run,
        )
        .await
        .map_err(|_| Error::Storage)?;
        let mut files: BTreeMap<RepositoryId, Vec<String>> = BTreeMap::new();
        let mut results: BTreeMap<(RepositoryId, String), Vec<ResultRow>> = BTreeMap::new();
        if let Some((s, extended)) = &schedule {
            let tasks = &extended.plan().ok_or(Error::Stale)?.tasks;
            let writers = s
                .tasks
                .iter()
                .zip(tasks)
                .filter_map(|(entry, t)| {
                    let repository = execution::writer(t)?.repository;
                    Some((repository, entry.current_operation()?))
                })
                .collect::<Vec<_>>();
            for (entry, task) in s.tasks.iter().zip(tasks) {
                let Some(op) = entry.operation else { continue };
                let Some(record) = self.integration(op).await? else {
                    continue;
                };
                let inputs_current = self.inputs_current(run, &record).await?;
                let Some(suite) = record.suite else { continue };
                let owner = s.derived.get(&task.id).unwrap_or(&task.id);
                let stale = !inputs_current
                    || suite.stale
                    || s.state == State::Cancelled
                    || matches!(
                        entry.state,
                        TaskState::Superseded | TaskState::Cancelled | TaskState::Queued(_)
                    )
                    || writers.iter().any(|(id, writer)| {
                        *writer != op
                            && suite.vector.contains_key(id)
                            && !record.inputs.values().any(|v| v == writer)
                    });
                let criteria = |repo, command: &str| {
                    if plan.supplemental(owner) {
                        return vec![];
                    }
                    task.checks
                        .iter()
                        .filter(|c| {
                            !plan.independent_control(owner, c)
                                && c.repository == repo
                                && c.command == command
                                && plan
                                    .repair_criteria
                                    .as_ref()
                                    .is_none_or(|rows| rows.iter().any(|r| r.check == **c))
                        })
                        .map(|c| c.criterion.get())
                        .collect()
                };
                if let Some(scope) = execution::writer(task) {
                    let Some(work) = self.worker_run(op).await?.and_then(|w| w.implementation)
                    else {
                        continue;
                    };
                    let Some(candidate) = work.candidate else {
                        continue;
                    };
                    let repo = scope.repository;
                    files.entry(repo).or_default().extend(candidate.files);
                    if let Some(e) = work.evidence {
                        let command = work.request.command;
                        results
                            .entry((repo, command.clone()))
                            .or_default()
                            .push(ResultRow {
                                task: task.id.clone(),
                                sha: candidate.sha,
                                duration_ms: e.duration_ms,
                                status: status(
                                    &e,
                                    work.stage == axiom_engine::implementation::Stage::Passed,
                                    stale,
                                ),
                                criteria: criteria(repo, &command),
                            });
                    }
                } else {
                    for (i, (check, e)) in suite.commands.iter().zip(&suite.evidence).enumerate() {
                        let repo = check.repository;
                        let sha = suite.vector.get(&repo).ok_or(Error::Stale)?.clone();
                        let accepted = if plan.repair.is_some() {
                            suite.accepted(i, plan)
                        } else {
                            e.exit == Some(0)
                        };
                        results
                            .entry((repo, check.command.clone()))
                            .or_default()
                            .push(ResultRow {
                                task: task.id.clone(),
                                sha,
                                duration_ms: e.duration_ms,
                                status: status(e, accepted, stale),
                                criteria: criteria(repo, &check.command),
                            });
                    }
                }
            }
        }
        let mut reports = vec![];
        for repo in &workspace.registrations {
            let Some(profile) = &repo.registration.profile else {
                continue;
            };
            let Target::Local(root) = &repo.registration.target else {
                continue;
            };
            let id = repo.id;
            let fresh = check_profiles::inspect(root, profile).await;
            let stale = !g.current_grants(&catalog) || fresh.is_err();
            let planned = plan
                .tasks
                .iter()
                .flat_map(|t| &t.scopes)
                .filter(|s| s.repository == id)
                .flat_map(|s| s.write.iter().cloned())
                .collect::<Vec<_>>();
            let actual = files.get(&id).unwrap_or(&planned);
            let regressions = plan.assertions.keys().cloned().collect::<Vec<_>>();
            let failures = self.prior_failures(run, id).await?;
            let criterion_commands = plan
                .tasks
                .iter()
                .flat_map(|t| {
                    t.checks
                        .iter()
                        .filter(|c| !plan.independent_control(&t.id, c))
                })
                .filter(|c| {
                    c.repository == id
                        && plan
                            .repair_criteria
                            .as_ref()
                            .is_none_or(|rows| rows.iter().any(|r| r.check == **c))
                })
                .map(|c| c.command.clone())
                .collect::<Vec<_>>();
            let scope = Selection {
                criterion_commands: &criterion_commands,
                paths: &planned,
                criteria: &g.input.criteria,
                regressions: &regressions,
                failures: &failures,
            };
            let pre = profile.select(Stage::Preflight, &scope);
            let changes = Selection {
                paths: actual,
                ..scope
            };
            let feedback = profile.select(Stage::Task, &changes);
            let integrated = profile.select(Stage::Final, &changes);
            let rows: Vec<Row> = profile
                .checks
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let c = fresh.as_ref().map_or(c, |p| &p.checks[i]);
                    let mut history = if c.approved {
                        results.remove(&(id, c.command.clone())).unwrap_or_default()
                    } else {
                        vec![]
                    };
                    if stale {
                        for row in &mut history {
                            row.status = Coverage::Stale;
                        }
                    }
                    let status = if !c.compatible() {
                        Coverage::NotApplicable
                    } else if !c.approved && c.required {
                        Coverage::Insufficient
                    } else if matches!(c.availability, Availability::Missing(_)) {
                        Coverage::MissingPrerequisite
                    } else if !c.approved {
                        Coverage::NotRun
                    } else if stale {
                        Coverage::Stale
                    } else if history.iter().any(|r| r.status == Coverage::Failed) {
                        Coverage::Failed
                    } else if plan.repair.is_some()
                        && !history.iter().any(|r| {
                            r.status == Coverage::Passed
                                && plan
                                    .tasks
                                    .iter()
                                    .any(|t| t.id == r.task && execution::writer(t).is_none())
                        })
                        && history.iter().all(|r| r.status == Coverage::Passed)
                    {
                        Coverage::NotRun
                    } else {
                        history.last().map_or(Coverage::NotRun, |r| r.status)
                    };
                    Row {
                        check: c.clone(),
                        preflight: pre[i],
                        feedback: feedback[i],
                        integrated: integrated[i],
                        status,
                        results: history,
                    }
                })
                .collect();
            let ui_gap = missing_ui_evidence(&changes, &rows);
            let unknown_script = actual.iter().any(|p| {
                p.ends_with(".js")
                    && !profile
                        .checks
                        .iter()
                        .any(|c| c.approved && c.paths.contains(p))
            });
            reports.push(Report {
                repository: id,
                revision: profile.revision,
                stale,
                ui_gap,
                incomplete: profile.components.is_empty()
                    || !profile.partial.is_empty()
                    || unknown_script,
                rows,
            });
        }
        Ok(reports)
    }

    /// Failed profile checks need inspection, never an implicit retry.
    pub async fn coverage_inbox(
        &self,
        project: Option<ProjectId>,
    ) -> Result<Vec<(ProjectId, RunId)>, Error> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT s.project_id,s.run_id FROM current_schedules s
             JOIN planning p ON p.run_id=s.run_id AND p.sequence=s.plan_sequence
             WHERE (?1 IS NULL OR s.project_id=?1) AND json_extract(s.status,'$')='Failed'
             AND json_extract(p.state,'$.workspace.plan.repair') IS NULL
             AND EXISTS (SELECT 1 FROM json_each(p.state,'$.workspace.registrations') r
                        WHERE json_type(r.value,'$.registration.profile')='object')
             ORDER BY s.id DESC",
        )
        .bind(project.map(|id| id.to_string()))
        .fetch_all(&self.pool)
        .await
        .map_err(|_| Error::Storage)?;
        rows.into_iter()
            .map(|(p, r)| {
                Ok((
                    ProjectId::parse(&p).map_err(|_| Error::Storage)?,
                    RunId::parse(&r).map_err(|_| Error::Storage)?,
                ))
            })
            .collect()
    }
}
