use axiom_engine::{
    clarification::{Error as ProviderError, ThreadId, TurnId},
    feature::LaunchError,
    ids::RunId,
    planning::*,
};
use axiom_infrastructure::SqliteJournal;
use std::cell::Cell;

fn input() -> Input {
    serde_json::from_str(include_str!("../examples/planning/simple.json")).unwrap()
}

fn binding() -> Binding {
    Binding {
        measurement: None,
        thread: ThreadId::try_from("mcp:82f3adb5-10a2-4aa3-88dc-cfe364151c28".to_owned()).unwrap(),
        turn: TurnId("turn-1".into()),
    }
}

#[derive(Default)]
struct Fixture {
    launches: Cell<usize>,
    last_model: Cell<Option<Model>>,
    lose_receipt: bool,
    unsent: bool,
    rejected: Option<Result<bool, ProviderError>>,
    launched: Option<tokio::sync::Notify>,
    lookup_error: Option<ProviderError>,
    observation: Cell<Option<(Binding, Response)>>,
    advance_during_inspection: Option<SqliteJournal>,
}

impl PlanningThreads for Fixture {
    async fn preflight(&self, _: &Generation) -> Result<(), ProviderError> {
        Ok(())
    }

    async fn launch(&self, g: &Generation) -> Result<Binding, LaunchError> {
        if self.unsent {
            return Err(LaunchError::Unsent(ProviderError::ProjectAmbiguous));
        }
        self.last_model.set(Some(g.model));
        self.launches.set(self.launches.get() + 1);
        if let Some(notify) = &self.launched {
            notify.notify_one();
            return std::future::pending().await;
        }
        if self.rejected.is_some() {
            return Err(LaunchError::PossiblySent(ProviderError::ModelUnavailable));
        }
        if self.lose_receipt {
            return Err(LaunchError::PossiblySent(ProviderError::Timeout));
        }
        Ok(binding())
    }

    async fn launch_absent(&self, _: &Generation) -> Result<bool, ProviderError> {
        self.rejected
            .expect("only a model rejection can prompt a lookup")
    }

    async fn inspect(&self, g: &Generation) -> Result<(Binding, Response), ProviderError> {
        if let Some(error) = self.lookup_error {
            return Err(error);
        }
        if let Some(db) = &self.advance_during_inspection {
            let mut changed = g.clone();
            changed.sequence += 1;
            changed.state = State::Running;
            db.append(&changed).await.unwrap();
        }
        self.observation.take().ok_or(ProviderError::Missing)
    }
}

#[tokio::test]
async fn release_the_only_slot_after_a_proven_model_rejection_but_not_an_uncertain_launch() {
    use axiom_engine::{
        catalog::Change,
        settings::{Limit, Overrides, Scope},
    };
    for result in [
        Ok(true),
        Ok(false),
        Err(ProviderError::Timeout),
        Err(ProviderError::ProjectAmbiguous),
    ] {
        let unsent = result == Err(ProviderError::ProjectAmbiguous);
        let dir = tempfile::tempdir().unwrap();
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        let project = db
            .change_catalog(0, Change::Create("Example".into(), None))
            .await
            .unwrap()
            .projects[0]
            .id;
        let mut cap = Overrides::default();
        cap.limits.insert(Limit::GlobalAgents, 1);
        db.save_settings(project, 0, Scope::Ceilings, cap)
            .await
            .unwrap();
        let mut planner = Planner {
            journal: db,
            threads: Fixture {
                rejected: Some(result),
                unsent,
                ..Fixture::default()
            },
        };
        let mut request = input();
        let original = request.run;
        let error = planner
            .start(request.clone(), project, Model::AstraHigh)
            .await
            .unwrap_err();
        let saved = planner.journal.generation(original).await.unwrap().unwrap();
        assert_eq!(planner.threads.launches.get(), usize::from(!unsent));
        planner.threads.unsent = false;
        request.run = RunId::new();
        planner.threads.rejected = None;
        let next = planner.start(request, project, Model::SolMedium).await;
        if unsent {
            assert_eq!(error, Error::Provider(ProviderError::ProjectAmbiguous));
            assert_eq!(saved.state, State::Failed);
            assert!(next.is_ok());
        } else if result == Ok(true) {
            assert_eq!(error, Error::Provider(ProviderError::ModelUnavailable));
            assert_eq!(saved.state, State::ModelRejected);
            assert!(next.is_ok());
        } else {
            assert_eq!(saved.state, State::Launching);
            assert_eq!(next, Err(Error::Limit));
            assert_eq!(planner.threads.launches.get(), 1);
        }
    }
}

#[tokio::test]
async fn race_lost_receipt_and_restart_only_inspect_the_original_operation() {
    let dir = tempfile::tempdir().unwrap();
    let input = input();
    let run = input.run;
    let project = input.project;
    let mut planner = Planner {
        journal: SqliteJournal::open(dir.path()).await.unwrap(),
        threads: Fixture {
            lose_receipt: true,
            ..Fixture::default()
        },
    };
    let start = || planner.start(input.clone(), project, Model::SolMedium);
    let (a, b) = tokio::join!(start(), start());
    let errors = [a, b];
    assert!(errors.contains(&Err(Error::Stale)));
    assert!(errors.contains(&Err(Error::Provider(ProviderError::Timeout))));
    let intent = planner.journal.generation(run).await.unwrap().unwrap();
    assert_eq!(intent.state, State::Launching);
    planner.journal.close().await;
    planner.journal = SqliteJournal::open(dir.path()).await.unwrap();
    assert_eq!(
        planner.start(input, project, Model::AstraHigh).await,
        Err(Error::Stale)
    );
    assert_eq!(
        planner.inspect(run).await,
        Err(Error::Provider(ProviderError::Missing))
    );
    for error in [ProviderError::Unavailable, ProviderError::Timeout] {
        planner.threads.lookup_error = Some(error);
        assert_eq!(
            planner.inspect_exact(&intent).await,
            Err(Error::Provider(error))
        );
        assert_eq!(
            planner.journal.generation(run).await.unwrap(),
            Some(intent.clone())
        );
    }
    planner.threads.lookup_error = None;
    for _ in 0..2 {
        planner
            .threads
            .observation
            .set(Some((binding(), Response::NativePending)));
        let pending = planner.inspect(run).await.unwrap();
        assert_eq!(pending.id, intent.id);
        assert_eq!(pending.sequence, 2);
        assert_eq!(pending.state, State::NativePending);
        assert_eq!(pending.binding, Some(binding()));
    }
    let mut stale = binding();
    stale.turn = TurnId("foreign".into());
    planner
        .threads
        .observation
        .set(Some((stale, Response::Failed)));
    assert_eq!(planner.inspect(run).await, Err(Error::Stale));
    let answer = Proposal::Clarify {
        question: "Which format?".into(),
        reason: "Two formats".into(),
    };
    planner
        .threads
        .observation
        .set(Some((binding(), Response::Proposed(answer))));
    let waiting = planner.inspect(run).await.unwrap();
    assert!(matches!(waiting.state, State::NeedsInput { .. }));
    assert_eq!(planner.inspect(run).await.unwrap(), waiting);
    assert_eq!(planner.threads.launches.get(), 1);
}

#[tokio::test]
async fn save_only_validated_non_executable_tasks_and_isolate_runs() {
    let dir = tempfile::tempdir().unwrap();
    let planner = Planner {
        journal: SqliteJournal::open(dir.path()).await.unwrap(),
        threads: Fixture::default(),
    };
    let mut input = input();
    let original = input.run;
    let scope = &input.repositories[0];
    let task = Task {
        id: "trim".to_owned().try_into().unwrap(),
        project: input.project,
        title: "Trim".into(),
        objective: input.brief.clone(),
        dependencies: vec![],
        target: scope.target,
        scopes: vec![Scope {
            repository: scope.id,
            read: scope.read.clone(),
            write: scope.write.clone(),
        }],
        role: Role::Developer,
        capabilities: scope.capabilities.clone(),
        outputs: vec!["Updated formatter and regression test".into()],
        checks: vec![Check {
            repository: scope.id,
            command: scope.commands[0].clone(),
            criterion: 1.try_into().unwrap(),
        }],
    };
    let mut invalid = task.clone();
    invalid.checks.clear();
    let proposed = |task| {
        Response::Proposed(Proposal::Plan {
            rationale: "One component".into(),
            tasks: vec![task],
        })
    };
    for reply in [
        proposed(task),
        proposed(invalid),
        Response::Malformed,
        Response::Interrupted,
        Response::Failed,
    ] {
        let expected = match &reply {
            Response::Proposed(Proposal::Plan { tasks, .. }) if tasks[0].checks.is_empty() => {
                State::Invalid(Invalid::Check(tasks[0].id.clone()))
            }
            Response::Proposed(Proposal::Plan { tasks, rationale }) => State::NonExecutable {
                tasks: tasks.clone(),
                rationale: rationale.clone(),
            },
            Response::Malformed => State::Malformed,
            Response::Interrupted => State::Interrupted,
            _ => State::Failed,
        };
        let started = planner
            .start(input.clone(), input.project, Model::SolMedium)
            .await
            .unwrap();
        planner.threads.observation.set(Some((binding(), reply)));
        let result = planner.inspect(input.run).await.unwrap();
        assert_eq!(result.state, expected);
        assert_eq!(result.id, started.id);
        assert_eq!(result.revision, Revision::FIRST);
        input.run = RunId::new();
    }
    planner.journal.close().await;
    let reopened = SqliteJournal::open(dir.path()).await.unwrap();
    let result = reopened.generation(original).await.unwrap().unwrap();
    assert!(matches!(result.state, State::NonExecutable { .. }));
    assert!(reopened.generation(input.run).await.unwrap().is_none());
    let latest = reopened.generations(input.project).await.unwrap();
    assert_eq!(latest.len(), 5);
    assert!(latest.contains(&result));
    let other =
        serde_json::from_str::<Input>(include_str!("../examples/planning/ambiguous.json")).unwrap();
    assert!(
        reopened
            .generations(other.project)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn dropping_a_launch_leaves_an_inspectable_intent() {
    let dir = tempfile::tempdir().unwrap();
    let planner = Planner {
        journal: SqliteJournal::open(dir.path()).await.unwrap(),
        threads: Fixture {
            launched: Some(tokio::sync::Notify::new()),
            ..Fixture::default()
        },
    };
    let input = input();
    tokio::select! {
        _ = planner.start(input.clone(), input.project, Model::SolMedium) => panic!("missing launch"),
        _ = planner.threads.launched.as_ref().unwrap().notified() => {}
    }
    assert_eq!(
        planner
            .start(input.clone(), input.project, Model::SolMedium)
            .await,
        Err(Error::Stale)
    );
    planner
        .threads
        .observation
        .set(Some((binding(), Response::Running)));
    assert_eq!(
        planner.inspect(input.run).await.unwrap().state,
        State::Running
    );
    assert_eq!(planner.threads.launches.get(), 1);
}

#[tokio::test]
async fn native_recheck_cannot_observe_a_replacement_or_revive_a_stale_prompt() {
    use axiom_engine::decisions::Error as DecisionError;
    let dir = tempfile::tempdir().unwrap();
    let mut planner = Planner {
        journal: SqliteJournal::open(dir.path()).await.unwrap(),
        threads: Fixture::default(),
    };
    let input = input();
    let run = input.run;
    planner
        .start(input.clone(), input.project, Model::SolMedium)
        .await
        .unwrap();
    planner
        .threads
        .observation
        .set(Some((binding(), Response::NativePending)));
    let first = planner
        .inspect(run)
        .await
        .unwrap()
        .decision()
        .unwrap()
        .unwrap()
        .context;
    // Another view refreshes before this one finishes discovery.
    planner
        .threads
        .observation
        .set(Some((binding(), Response::Running)));
    planner.inspect(run).await.unwrap();
    planner
        .threads
        .observation
        .set(Some((binding(), Response::NativePending)));
    let second = planner
        .inspect(run)
        .await
        .unwrap()
        .decision()
        .unwrap()
        .unwrap()
        .context;
    assert_ne!(first.id, second.id);
    // No observation is available. Inspecting the new turn would return Missing.
    assert_eq!(
        planner.inspect_decision(&first).await,
        Err(DecisionError::Replaced)
    );
    planner
        .threads
        .observation
        .set(Some((binding(), Response::NativePending)));
    assert_eq!(
        planner.inspect_decision(&second).await.unwrap().state,
        State::NativePending
    );
    // Another writer moves the state while the original provider call is pending.
    planner.threads.advance_during_inspection =
        Some(SqliteJournal::open(dir.path()).await.unwrap());
    planner
        .threads
        .observation
        .set(Some((binding(), Response::NativePending)));
    assert_eq!(
        planner.inspect_decision(&second).await,
        Err(DecisionError::Replaced)
    );
    // A provider error must not mask a concurrent replacement either.
    planner.threads.advance_during_inspection = None;
    planner
        .threads
        .observation
        .set(Some((binding(), Response::NativePending)));
    let last = planner
        .inspect(run)
        .await
        .unwrap()
        .decision()
        .unwrap()
        .unwrap()
        .context;
    planner.threads.advance_during_inspection =
        Some(SqliteJournal::open(dir.path()).await.unwrap());
    assert_eq!(
        planner.inspect_decision(&last).await,
        Err(DecisionError::Replaced)
    );
    assert!(planner.journal.inbox(None).await.unwrap().is_empty());
    assert_eq!(planner.threads.launches.get(), 1);
}

mod review_tests {
    mod analytics;
    mod graph;
    mod limits;
    mod profiles;
    mod quality;
    mod repair;
    mod routing;
    mod scheduler;
    mod worker;
    use super::*;
    use axiom_engine::{
        catalog::{Change, Project, Registration, Target},
        decisions::{self, Answer, Question},
        ids::RequestId,
        linked,
        settings::{Flag, Overrides, Scope as Layer},
    };
    use review::{Disposition, Edit, Impact, Request, edit};
    use std::{collections::BTreeSet, path::Path};

    async fn setup(dir: &Path) -> (Planner<SqliteJournal, Fixture>, Project, Request) {
        let local = dir.join("example");
        assert!(
            std::process::Command::new("git")
                .args(["init", "-b", "main", "--quiet"])
                .arg(&local)
                .status()
                .unwrap()
                .success()
        );
        let db = SqliteJournal::open(dir).await.unwrap();
        let id = db
            .change_catalog(0, Change::Create("Example".into(), Some(input().project)))
            .await
            .unwrap()
            .projects[0]
            .id;
        let project = db
            .change_catalog(
                1,
                Change::Attach(
                    id,
                    Registration {
                        profile: None,
                        target: Target::Local(local),
                        base: "main".into(),
                        checks: vec!["cargo test".into()],
                    },
                ),
            )
            .await
            .unwrap()
            .projects
            .remove(0);
        let request = Request {
            request: RequestId::new(),
            run: RunId::new(),
            brief: "Add filters".into(),
            criteria: vec!["Filter by date".into()],
            conventions: "Rust".into(),
            repositories: vec![Scope {
                repository: project.repositories[0].id,
                read: vec![".".into()],
                write: vec![".".into()],
            }],
            impacts: BTreeSet::new(),
        };
        (
            Planner {
                journal: db,
                threads: Fixture::default(),
            },
            project,
            request,
        )
    }

    fn task(g: &Generation, name: &str, deps: &[&str]) -> Task {
        let repo = g.input.repositories[0].id;
        Task {
            id: name.to_owned().try_into().unwrap(),
            title: name.into(),
            objective: format!("Implement {name}"),
            outputs: vec!["Updated".into()],
            dependencies: deps
                .iter()
                .map(|d| (*d).to_owned().try_into().unwrap())
                .collect(),
            project: g.input.project,
            target: linked::Target::Local,
            role: Role::Developer,
            capabilities: g.input.repositories[0].capabilities.clone(),
            scopes: vec![Scope {
                repository: repo,
                read: vec![name.into()],
                write: vec![name.into()],
            }],
            checks: vec![Check {
                criterion: 1.try_into().unwrap(),
                repository: repo,
                command: "cargo test".into(),
            }],
        }
    }

    async fn propose(
        p: &Planner<SqliteJournal, Fixture>,
        g: &Generation,
        tasks: Vec<Task>,
        impacts: &[Impact],
    ) -> Generation {
        let proposal = Proposal::Assessed {
            tasks,
            rationale: "Scoped changes".into(),
            impacts: impacts.iter().copied().collect(),
        };
        p.threads
            .observation
            .set(Some((binding(), Response::Proposed(proposal))));
        p.inspect(g.input.run).await.unwrap()
    }

    #[tokio::test]
    async fn simple_auto_review_and_scoped_answer_continue_once_in_the_same_run() {
        let dir = tempfile::tempdir().unwrap();
        let (p, project, req) = setup(dir.path()).await;
        let db = &p.journal;
        let frozen = db.settings(project.id).await.unwrap().effective().unwrap();
        let running = p
            .request(&project, req, Model::SolHigh, frozen.clone())
            .await
            .unwrap();
        let task = task(&running, "filter", &[]);
        let g = propose(&p, &running, vec![task.clone()], &[]).await;
        assert_eq!(g.plan().unwrap().disposition, Disposition::Automatic);
        let question = Question {
            question: "Apply to archived items?".into(),
            reason: "Storage cost".into(),
            choices: vec![],
            recommended: None,
        };
        let pending = edit(db, &g, Edit::Ask(task.id.clone(), question))
            .await
            .unwrap();
        assert_eq!(pending.plan().unwrap().tasks, std::slice::from_ref(&task));
        assert!(pending.plan().unwrap().endorsements.is_empty());
        let ctx = pending.decision().unwrap().unwrap().context;
        decisions::answer(
            db,
            &ctx,
            Answer {
                choice: None,
                text: "Include archived items".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(p.threads.last_model.get(), Some(Model::SolHigh));
        p.journal.close().await;
        let p = Planner {
            journal: SqliteJournal::open(dir.path()).await.unwrap(),
            threads: p.threads,
        };
        let db = &p.journal;
        let answered = db.generation(ctx.run).await.unwrap().unwrap();
        assert_eq!(answered.model, Model::SolHigh);
        assert_eq!(p.threads.launches.get(), 1);
        let resumed = p.continue_after_answer(&answered).await.unwrap();
        assert_eq!(p.continue_after_answer(&answered).await, Err(Error::Stale));
        assert_eq!(p.threads.launches.get(), 2);
        assert_eq!(p.threads.last_model.get(), Some(Model::SolHigh));
        assert_eq!(resumed.model, Model::SolHigh);
        assert_eq!(resumed.id, g.id);
        assert_eq!(resumed.revision.0.get(), 2);
        assert_eq!(resumed.input, g.input);
        assert_eq!(resumed.workspace.as_ref().unwrap().answers.len(), 1);
        let reviewed = propose(&p, &resumed, vec![task], &[Impact::ConsequentialData]).await;
        assert_eq!(reviewed.plan().unwrap().disposition, Disposition::Awaiting);
        let report = db.analytics(project.id).await.unwrap();
        assert_eq!(report.totals().providers[0].confirmed_turns, 2);
        assert_eq!(
            (report.totals().interventions, report.totals().approvals),
            (1, 0)
        );
        assert!(!report.export_json().unwrap().contains("archived items"));
        let declined = edit(db, &reviewed, Edit::Decline).await.unwrap();
        assert_eq!(declined.plan().unwrap().disposition, Disposition::Declined);
        assert_eq!(edit(db, &declined, Edit::Approve).await, Err(Error::Stale));
        assert_eq!(db.run_settings(ctx.run).await.unwrap(), Some(frozen));
    }

    #[tokio::test]
    async fn validate_dependencies_invalidate_descendants_and_restore_only_current_approval() {
        let dir = tempfile::tempdir().unwrap();
        let (p, project, mut req) = setup(dir.path()).await;
        let db = &p.journal;
        req.impacts.insert(Impact::SharedContract);
        let settings = db.settings(project.id).await.unwrap().effective().unwrap();
        let g = p
            .request(&project, req, Model::AstraHigh, settings.clone())
            .await
            .unwrap();
        let mut b = task(&g, "b", &[]);
        let tasks = vec![
            task(&g, "a", &[]),
            b.clone(),
            task(&g, "c", &["b"]),
            task(&g, "join", &["a", "c"]),
        ];
        let g = propose(&p, &g, tasks, &[]).await;
        assert_eq!(g.plan().unwrap().disposition, Disposition::Awaiting);
        let approved = edit(db, &g, Edit::Approve).await.unwrap();
        assert_eq!(edit(db, &g, Edit::Decline).await, Err(Error::Stale));
        b.dependencies = task(&g, "copy", &["join"]).dependencies;
        assert_eq!(
            edit(db, &approved, Edit::Replace(b.clone())).await,
            Err(Error::Invalid(Invalid::Cycle))
        );
        assert_eq!(
            db.generation(g.input.run).await.unwrap(),
            Some(approved.clone())
        );
        b.dependencies = task(&g, "copy", &["a"]).dependencies;
        let changed = edit(db, &approved, Edit::Replace(b)).await.unwrap();
        assert_eq!(changed.revision.0.get(), 2);
        assert_eq!(changed.plan().unwrap().disposition, Disposition::Awaiting);
        let remaining = &changed.plan().unwrap().endorsements;
        assert_eq!(remaining.len(), 1);
        assert!(remaining.contains_key(&task(&g, "a", &[]).id));
        assert_eq!(edit(db, &approved, Edit::Approve).await, Err(Error::Stale));
        let current = edit(db, &changed, Edit::Approve).await.unwrap();
        assert_eq!(current.plan().unwrap().endorsements.len(), 4);
        p.journal.close().await;
        let reopened = SqliteJournal::open(dir.path()).await.unwrap();
        assert_eq!(
            reopened.generation(g.input.run).await.unwrap(),
            Some(current.clone())
        );
        assert_eq!(current.plan().unwrap().disposition, Disposition::Approved);
        assert_eq!(
            reopened.run_settings(g.input.run).await.unwrap(),
            Some(settings)
        );
    }

    #[tokio::test]
    async fn reject_stale_settings_and_reused_catalog_targets_before_launch() {
        let dir = tempfile::tempdir().unwrap();
        let (p, mut project, req) = setup(dir.path()).await;
        let db = &p.journal;
        let stale = db.settings(project.id).await.unwrap().effective().unwrap();
        let mut prefs = Overrides::default();
        prefs.flags.insert(Flag::ConfirmEveryPlan, true);
        let current = db
            .save_settings(project.id, 0, Layer::NextRun, prefs.clone())
            .await
            .unwrap()
            .effective()
            .unwrap();
        assert_eq!(
            p.request(&project, req.clone(), Model::SolMedium, stale)
                .await,
            Err(Error::Stale)
        );
        project.repositories[0].registration.base = "stale".into();
        assert_eq!(
            p.request(&project, req.clone(), Model::SolMedium, current.clone())
                .await,
            Err(Error::Stale)
        );
        project.repositories[0].registration.base = "main".into();
        assert_eq!(db.settings(project.id).await.unwrap().next_run, prefs);
        assert_eq!(p.threads.launches.get(), 0);
        let g = p
            .request(&project, req.clone(), Model::SolMedium, current.clone())
            .await
            .unwrap();
        let reviewed = propose(&p, &g, vec![task(&g, "one", &[])], &[]).await;
        assert_eq!(reviewed.plan().unwrap().disposition, Disposition::Awaiting);
        assert_eq!(db.run_settings(req.run).await.unwrap(), Some(current));
        db.change_catalog(
            2,
            Change::Detach(project.id, req.repositories[0].repository),
        )
        .await
        .unwrap();
        assert_eq!(edit(db, &reviewed, Edit::Approve).await, Err(Error::Stale));
    }
    #[tokio::test]
    async fn replan_preserves_only_identical_independent_task_evidence() {
        let dir = tempfile::tempdir().unwrap();
        let (p, project, req) = setup(dir.path()).await;
        let db = &p.journal;
        let settings = db.settings(project.id).await.unwrap().effective().unwrap();
        let g = p
            .request(&project, req, Model::SolMedium, settings)
            .await
            .unwrap();
        let mut tasks = vec![
            task(&g, "a", &[]),
            task(&g, "b", &["a"]),
            task(&g, "other", &[]),
            task(&g, "asked", &[]),
            task(&g, "join", &["b", "other", "asked"]),
        ];
        let mut approved = propose(&p, &g, tasks.clone(), &[]).await;
        // A simulated previously verified revision exercises invalidation.
        // Planning itself has no verifier and cannot produce this evidence.
        let head = axiom_engine::implementation::CommitId::try_from("b".repeat(40)).unwrap();
        for mark in approved
            .workspace
            .as_mut()
            .unwrap()
            .plan
            .as_mut()
            .unwrap()
            .endorsements
            .values_mut()
        {
            mark.verified_head = Some(head.clone());
        }
        approved.sequence += 1;
        db.append(&approved).await.unwrap();
        let question = Question {
            question: "Which label?".into(),
            reason: "Copy unclear".into(),
            choices: vec![],
            recommended: None,
        };
        let pending = edit(db, &approved, Edit::Ask(tasks[3].id.clone(), question))
            .await
            .unwrap();
        assert_eq!(pending.plan().unwrap().endorsements.len(), 3);
        let ctx = pending.decision().unwrap().unwrap().context;
        decisions::answer(
            db,
            &ctx,
            Answer {
                choice: None,
                text: "Include".into(),
            },
        )
        .await
        .unwrap();
        let answered = db.generation(ctx.run).await.unwrap().unwrap();
        assert_eq!(answered.plan().unwrap().tasks, tasks);
        let resumed = p.continue_after_answer(&answered).await.unwrap();
        tasks[0].title = "Changed ancestor".into();
        let unchanged = tasks[2].id.clone();
        let reviewed = propose(&p, &resumed, tasks, &[]).await;
        let plan = reviewed.plan().unwrap();
        assert_eq!(plan.disposition, Disposition::Awaiting);
        assert_eq!(plan.endorsements.len(), 1);
        assert_eq!(plan.endorsements[&unchanged].verified_head, Some(head));
        assert_eq!(plan.endorsements[&unchanged].revision, Revision::FIRST);
    }

    #[tokio::test]
    async fn current_ceiling_blocks_a_second_launch_without_claiming_its_request() {
        let dir = tempfile::tempdir().unwrap();
        let (p, project, mut req) = setup(dir.path()).await;
        let db = &p.journal;
        let mut ceiling = Overrides::default();
        ceiling
            .limits
            .insert(axiom_engine::settings::Limit::GlobalAgents, 1);
        let settings = db
            .save_settings(project.id, 0, Layer::Ceilings, ceiling)
            .await
            .unwrap()
            .effective()
            .unwrap();
        let first = p
            .request(&project, req.clone(), Model::SolMedium, settings.clone())
            .await
            .unwrap();
        req.run = RunId::new();
        req.request = RequestId::new();
        assert_eq!(
            p.request(&project, req.clone(), Model::SolMedium, settings.clone())
                .await,
            Err(Error::Limit)
        );
        assert!(db.generation(req.run).await.unwrap().is_none());
        assert_eq!(p.threads.launches.get(), 1);
        let completed = propose(
            &p,
            &first,
            vec![task(&first, "a", &[])],
            &[Impact::NewProduct],
        )
        .await;
        assert_eq!(completed.plan().unwrap().disposition, Disposition::Awaiting);
        assert!(
            p.request(&project, req, Model::SolMedium, settings)
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn count_repositories_in_the_graph_and_preserve_distinct_operator_grants() {
        let dir = tempfile::tempdir().unwrap();
        let (p, project, mut req) = setup(dir.path()).await;
        let db = &p.journal;
        let other = dir.path().join("reference");
        assert!(
            std::process::Command::new("git")
                .args(["init", "-b", "main", "--quiet"])
                .arg(&other)
                .status()
                .unwrap()
                .success()
        );
        let project = db
            .change_catalog(
                2,
                Change::Attach(
                    project.id,
                    Registration {
                        profile: None,
                        target: Target::Local(other),
                        base: "main".into(),
                        checks: vec!["cargo check".into()],
                    },
                ),
            )
            .await
            .unwrap()
            .projects
            .remove(0);
        let reference = project.repositories[1].id;
        req.repositories[0].read = vec!["src".into()];
        req.repositories[0].write = vec!["src/filters".into()];
        req.repositories.push(Scope {
            repository: reference,
            read: vec!["contracts".into()],
            write: vec![],
        });
        let settings = db.settings(project.id).await.unwrap().effective().unwrap();
        let mut invalid = req.clone();
        invalid.repositories[0].write = vec![".".into()];
        assert!(matches!(
            p.request(&project, invalid, Model::SolMedium, settings.clone())
                .await,
            Err(Error::Invalid(Invalid::Scope(_)))
        ));
        assert_eq!(p.threads.launches.get(), 0);
        let running = p
            .request(&project, req.clone(), Model::SolMedium, settings.clone())
            .await
            .unwrap();
        let grants = &running.input.repositories;
        assert_eq!(grants[0].write, ["src/filters"]);
        assert_eq!(grants[1].read, ["contracts"]);
        assert!(grants[1].write.is_empty());
        assert!(!grants[1].capabilities.contains(&Capability::Write));
        let mut one = task(&running, "filter", &[]);
        one.scopes[0] = req.repositories[0].clone();
        let simple = propose(&p, &running, vec![one.clone()], &[]).await;
        let plan = simple.plan().unwrap();
        assert_eq!(plan.disposition, Disposition::Automatic);
        assert!(plan.impacts.is_empty());

        let mut joined = one.clone();
        joined.scopes.push(req.repositories[1].clone());
        let mut widened = joined.clone();
        widened.scopes[1].write = vec!["contracts".into()];
        assert_eq!(
            edit(db, &simple, Edit::Replace(widened)).await,
            Err(Error::Invalid(Invalid::Scope(reference)))
        );
        let broadened = edit(db, &simple, Edit::Replace(joined.clone()))
            .await
            .unwrap();
        assert_eq!(
            broadened.plan().unwrap().impacts,
            BTreeSet::from([Impact::MultipleRepositories])
        );
        let narrowed = edit(db, &broadened, Edit::Replace(one.clone()))
            .await
            .unwrap();
        assert!(narrowed.plan().unwrap().impacts.is_empty());
        req.request = RequestId::new();
        req.run = RunId::new();
        let second = p
            .request(&project, req.clone(), Model::SolMedium, settings.clone())
            .await
            .unwrap();
        let multiple = propose(&p, &second, vec![joined.clone()], &[]).await;
        assert_eq!(multiple.plan().unwrap().disposition, Disposition::Awaiting);
        assert_eq!(
            multiple.plan().unwrap().impacts,
            BTreeSet::from([Impact::MultipleRepositories])
        );
        req.request = RequestId::new();
        req.run = RunId::new();
        req.impacts.insert(Impact::NewProduct);
        let third = p
            .request(&project, req, Model::SolMedium, settings)
            .await
            .unwrap();
        let reported = propose(
            &p,
            &third,
            vec![joined],
            &[Impact::MultipleRepositories, Impact::SharedContract],
        )
        .await;
        let narrowed = edit(db, &reported, Edit::Replace(one)).await.unwrap();
        assert_eq!(
            narrowed.plan().unwrap().impacts,
            BTreeSet::from([
                Impact::MultipleRepositories,
                Impact::NewProduct,
                Impact::SharedContract
            ])
        );
    }

    #[tokio::test]
    async fn reopened_approval_becomes_read_only_when_its_registration_or_t3_binding_changes() {
        let dir = tempfile::tempdir().unwrap();
        let (p, project, req) = setup(dir.path()).await;
        let db = &p.journal;
        let settings = db.settings(project.id).await.unwrap().effective().unwrap();
        let g = p
            .request(&project, req, Model::SolMedium, settings)
            .await
            .unwrap();
        let approved = propose(&p, &g, vec![task(&g, "one", &[])], &[]).await;
        assert!(approved.current_grants(&db.catalog().await.unwrap()));
        let mut catalog = db
            .change_catalog(2, Change::Archive(project.id))
            .await
            .unwrap();
        assert!(!approved.current_grants(&catalog));
        assert!(
            approved.current_grants(
                &db.change_catalog(3, Change::Restore(project.id))
                    .await
                    .unwrap()
            )
        );
        catalog = db
            .change_catalog(4, Change::Edit(project.id, "Example".into(), None))
            .await
            .unwrap();
        assert!(!approved.current_grants(&catalog));
        db.change_catalog(
            5,
            Change::Edit(project.id, "Example".into(), project.local_t3),
        )
        .await
        .unwrap();
        let mut registration = project.repositories[0].registration.clone();
        registration.checks = vec!["other test".into()];
        db.change_catalog(
            6,
            Change::Update(project.id, project.repositories[0].id, registration),
        )
        .await
        .unwrap();
        p.journal.close().await;
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        let saved = db.generation(g.input.run).await.unwrap().unwrap();
        assert_eq!(saved, approved);
        assert!(!saved.current_grants(&db.catalog().await.unwrap()));
        assert_eq!(edit(&db, &saved, Edit::Decline).await, Err(Error::Stale));
    }
}

#[tokio::test]
async fn v12_planning_sessions_keep_their_original_route_after_upgrade() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let dir = tempfile::tempdir().unwrap();
    let planner = Planner {
        journal: SqliteJournal::open(dir.path()).await.unwrap(),
        threads: Fixture::default(),
    };
    let mut originals = Vec::new();
    for model in [Model::AstraHigh, Model::SolMedium] {
        let mut request = input();
        request.run = RunId::new();
        request.request = axiom_engine::ids::RequestId::new();
        let project = request.project;
        originals.push(planner.start(request, project, model).await.unwrap());
    }
    planner.journal.close().await;
    let mut db = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    // v13 is a reader fence only. Both tables and legacy payloads are identical.
    sqlx::query("PRAGMA user_version=12")
        .execute(&mut db)
        .await
        .unwrap();
    db.close().await.unwrap();
    let journal = SqliteJournal::open(dir.path()).await.unwrap();
    for original in originals {
        assert_eq!(
            journal.generation(original.input.run).await.unwrap(),
            Some(original)
        );
    }
}

#[tokio::test]
async fn enrich_running_turn_once_and_retain_it_after_restart() {
    use axiom_engine::analytics::Measurement;
    let dir = tempfile::tempdir().unwrap();
    let mut planner = Planner {
        journal: SqliteJournal::open(dir.path()).await.unwrap(),
        threads: Fixture::default(),
    };
    let request = input();
    let (run, project) = (request.run, request.project);
    let initial = planner
        .start(request, project, Model::SolMedium)
        .await
        .unwrap();
    let mut enriched = binding();
    enriched.measurement = Some(Measurement {
        input: Some(20),
        simulated: true,
        ..Default::default()
    });
    for _ in 0..2 {
        planner
            .threads
            .observation
            .set(Some((enriched.clone(), Response::Running)));
        let current = planner.inspect(run).await.unwrap();
        assert_eq!(current.sequence, initial.sequence + 1);
    }
    planner
        .threads
        .observation
        .set(Some((enriched.clone(), Response::NativePending)));
    let pending = planner.inspect(run).await.unwrap();
    enriched.measurement.as_mut().unwrap().input = Some(25);
    planner
        .threads
        .observation
        .set(Some((enriched, Response::NativePending)));
    let updated = planner
        .inspect_decision(&pending.decision().unwrap().unwrap().context)
        .await
        .unwrap();
    assert_eq!(updated.sequence, pending.sequence + 1);
    planner.journal.close().await;
    planner.journal = SqliteJournal::open(dir.path()).await.unwrap();
    let mut late = binding();
    late.measurement = Some(Measurement {
        output: Some(3),
        simulated: true,
        ..Default::default()
    });
    planner
        .threads
        .observation
        .set(Some((late, Response::Interrupted)));
    let last = planner.inspect(run).await.unwrap();
    assert_eq!(
        last.binding.unwrap().measurement.unwrap().tokens(),
        Some(28)
    );
    assert_eq!(planner.threads.launches.get(), 1);
}
