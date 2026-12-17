use axiom_engine::{
    clarification::{Error as ProviderError, ThreadId, TurnId},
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
        thread: ThreadId::try_from("mcp:82f3adb5-10a2-4aa3-88dc-cfe364151c28".to_owned()).unwrap(),
        turn: TurnId("turn-1".into()),
    }
}

#[derive(Default)]
struct Fixture {
    launches: Cell<usize>,
    lose_receipt: bool,
    launched: Option<tokio::sync::Notify>,
    observation: Cell<Option<(Binding, Response)>>,
    advance_during_inspection: Option<SqliteJournal>,
}

impl PlanningThreads for Fixture {
    async fn preflight(&self, _: &Generation) -> Result<(), ProviderError> {
        Ok(())
    }

    async fn launch(&self, _: &Generation) -> Result<Binding, ProviderError> {
        self.launches.set(self.launches.get() + 1);
        if let Some(notify) = &self.launched {
            notify.notify_one();
            return std::future::pending().await;
        }
        if self.lose_receipt {
            return Err(ProviderError::Timeout);
        }
        Ok(binding())
    }

    async fn inspect(&self, g: &Generation) -> Result<(Binding, Response), ProviderError> {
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
