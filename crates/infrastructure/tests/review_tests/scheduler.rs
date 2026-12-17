//! Exercise the real planning journal and approved M4 fixture. No live T3.
use super::*;
use axiom_engine::{
    catalog,
    clarification::ProjectId,
    decisions::Autonomy,
    history::Status,
    scheduler::{
        Blocked, Control, Delegation, Error as ScheduleError, Observation, Provider, Requirements,
        Schedule, TaskState,
    },
    settings::Limit,
};
use std::collections::BTreeMap;

pub(super) fn provider() -> Provider {
    Provider {
        capacity: 8,
        instance: None,
        capabilities: [Capability::Read, Capability::Write, Capability::Check].into(),
        permitted: true,
        paid_usage_allowed_or_unused: true,
        controlled: true,
    }
}

pub(super) async fn project(dir: &Path, db: &SqliteJournal, name: &str) -> Project {
    let path = dir.join(name);
    assert!(
        std::process::Command::new("git")
            .args(["init", "-b", "main", "--quiet"])
            .arg(&path)
            .status()
            .unwrap()
            .success()
    );
    let t3 = ProjectId::parse(&RunId::new().to_string()).unwrap();
    let revision = db.catalog().await.unwrap().revision;
    let id = db
        .change_catalog(revision, Change::Create(name.into(), Some(t3)))
        .await
        .unwrap()
        .projects
        .last()
        .unwrap()
        .id;
    db.change_catalog(
        revision + 1,
        Change::Attach(
            id,
            Registration {
                target: Target::Local(path),
                base: "main".into(),
                checks: vec!["cargo test".into()],
            },
        ),
    )
    .await
    .unwrap()
    .projects
    .pop()
    .unwrap()
}

pub(super) async fn graph(
    planner: &Planner<SqliteJournal, Fixture>,
    p: &Project,
    request: &Request,
    names: &[&str],
) -> Generation {
    let mut request = request.clone();
    request.run = RunId::new();
    request.request = RequestId::new();
    request.repositories[0].repository = p.repositories[0].id;
    let frozen = planner
        .journal
        .settings(p.id)
        .await
        .unwrap()
        .effective()
        .unwrap();
    let g = planner
        .request(p, request, Model::SolMedium, frozen)
        .await
        .unwrap();
    let mut tasks: Vec<_> = names.iter().map(|name| task(&g, name, &[])).collect();
    if tasks.len() > 1 {
        tasks.push(task(&g, "join", names));
    }
    propose(planner, &g, tasks, &[]).await
}

pub(super) async fn view(db: &SqliteJournal, g: &Generation) -> Schedule {
    db.schedule(g.input.run, &provider())
        .await
        .unwrap()
        .unwrap()
}

pub(super) async fn set(db: &SqliteJournal, id: ProjectId, layer: Layer, changes: &[(Limit, u16)]) {
    let current = db.settings(id).await.unwrap();
    let mut prefs = current.layer(layer).clone();
    prefs.limits.extend(changes.iter().copied());
    db.save_settings(id, current.revision, layer, prefs)
        .await
        .unwrap();
}

fn delegation(g: &Generation, index: usize, delegation: Delegation) -> (TaskId, Requirements) {
    (
        g.plan().unwrap().tasks[index].id.clone(),
        Requirements {
            delegation,
            ..Default::default()
        },
    )
}

#[tokio::test]
async fn five_global_three_per_project_then_a_new_project_gets_one_turn_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let b = project(dir.path(), db, "B two").await;
    let c = project(dir.path(), db, "C è").await;
    let ga = graph(&p, &a, &request, &["first", "second", "third", "fourth"]).await;
    let gb = graph(&p, &b, &request, &["first", "second", "third", "fourth"]).await;
    let gc = graph(&p, &c, &request, &["one"]).await;
    for g in [&ga, &gb] {
        db.enqueue(RequestId::new(), g, BTreeMap::new(), false)
            .await
            .unwrap();
    }
    let mut launches = Vec::new();
    for expected in [a.id, b.id, a.id, b.id, a.id] {
        let launch = db.reserve(&provider()).await.unwrap().unwrap();
        assert_eq!(launch.task.project, expected);
        launches.push(launch);
    }
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(
        view(db, &ga).await.tasks[3].state,
        TaskState::Queued(Some(Blocked::Project))
    );
    assert_eq!(
        view(db, &gb).await.tasks[2].state,
        TaskState::Queued(Some(Blocked::Global))
    );
    db.enqueue(RequestId::new(), &gc, BTreeMap::new(), false)
        .await
        .unwrap();
    p.journal.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert_eq!(db.active().await.unwrap().len(), 5);
    db.observe(launches[0].lease.operation, Observation::Succeeded)
        .await
        .unwrap();
    assert_eq!(
        db.reserve(&provider()).await.unwrap().unwrap().task.project,
        b.id
    );
    db.observe(launches[1].lease.operation, Observation::Succeeded)
        .await
        .unwrap();
    assert_eq!(
        db.reserve(&provider()).await.unwrap().unwrap().task.project,
        c.id
    );
    // A lower live preference never kills already admitted workers.
    set(&db, a.id, Layer::User, &[(Limit::GlobalAgents, 4)]).await;
    set(&db, a.id, Layer::Project, &[(Limit::ProjectAgents, 1)]).await;
    assert_eq!(db.active().await.unwrap().len(), 5);
    db.observe(launches[3].lease.operation, Observation::Succeeded)
        .await
        .unwrap();
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    db.observe(launches[2].lease.operation, Observation::Succeeded)
        .await
        .unwrap();
    assert_eq!(
        db.reserve(&provider()).await.unwrap().unwrap().task.project,
        b.id
    );
    assert_eq!(
        view(&db, &ga).await.tasks[3].state,
        TaskState::Queued(Some(Blocked::Project))
    );
}

#[tokio::test]
async fn reserve_descendants_as_one_group_and_share_provider_slots_with_planning() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let g = graph(&p, &a, &request, &["opaque", "deep", "group", "single"]).await;
    let reqs = BTreeMap::from([
        delegation(&g, 0, Delegation::Opaque),
        delegation(
            &g,
            1,
            Delegation::Managed {
                descendants: 3,
                depth: 3,
            },
        ),
        delegation(
            &g,
            2,
            Delegation::Managed {
                descendants: 2,
                depth: 2,
            },
        ),
    ]);
    db.enqueue(RequestId::new(), &g, reqs, false).await.unwrap();
    let mut pool = provider();
    pool.capacity = 3;
    let launch = db.reserve(&pool).await.unwrap().unwrap();
    assert_eq!(launch.task.id.to_string(), "group");
    assert_eq!(launch.lease.slots, 3);
    let status = view(db, &g).await;
    for (i, reason) in [
        (0, Blocked::Opaque),
        (1, Blocked::Depth),
        (3, Blocked::Project),
        (4, Blocked::Dependency),
    ] {
        assert_eq!(status.tasks[i].state, TaskState::Queued(Some(reason)));
    }
    let mut legacy = input();
    legacy.run = RunId::new();
    let other = legacy.project;
    assert_eq!(
        p.start(legacy.clone(), other, Model::SolMedium).await,
        Err(Error::Limit)
    );
    db.observe(launch.lease.operation, Observation::Succeeded)
        .await
        .unwrap();
    p.start(legacy, other, Model::SolMedium).await.unwrap();
    pool.capacity = 1;
    assert!(db.reserve(&pool).await.unwrap().is_none());
    pool.capacity = 2;
    assert_eq!(
        db.reserve(&pool)
            .await
            .unwrap()
            .unwrap()
            .task
            .id
            .to_string(),
        "single"
    );
    assert!(db.reserve(&pool).await.unwrap().is_none());
}

#[tokio::test]
async fn pause_cancel_and_unknown_keep_file_and_resource_ownership_until_observed_stop() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let ga = graph(&p, &a, &request, &["src"]).await;
    let gb = graph(&p, &a, &request, &["SRC", "sql", "independent"]).await;
    let resource = Requirements {
        resources: ["test-db".into()].into(),
        ..Default::default()
    };
    let first = db
        .enqueue(
            RequestId::new(),
            &ga,
            [(ga.plan().unwrap().tasks[0].id.clone(), resource.clone())].into(),
            false,
        )
        .await
        .unwrap();
    db.control(RequestId::new(), &first, Control::Pause)
        .await
        .unwrap();
    assert!(!db.waiting_for_capacity(&provider()).await.unwrap());
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(
        db.control(RequestId::new(), &first, Control::Resume).await,
        Err(ScheduleError::Stale)
    );
    db.control(RequestId::new(), &view(db, &ga).await, Control::Resume)
        .await
        .unwrap();
    let op = db
        .reserve(&provider())
        .await
        .unwrap()
        .unwrap()
        .lease
        .operation;
    db.observe(op, Observation::Running).await.unwrap();
    db.enqueue(
        RequestId::new(),
        &gb,
        [(gb.plan().unwrap().tasks[1].id.clone(), resource)].into(),
        false,
    )
    .await
    .unwrap();
    db.control(RequestId::new(), &view(db, &ga).await, Control::Cancel)
        .await
        .unwrap();
    db.observe(op, Observation::Unknown).await.unwrap();
    let catalog = db.catalog().await.unwrap();
    assert_eq!(
        db.change_catalog(catalog.revision, Change::Archive(a.id))
            .await,
        Err(catalog::Error::Busy)
    );
    p.journal.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let held = db.active().await.unwrap();
    assert_eq!(held.len(), 1);
    assert!(held[0].lease.unknown && held[0].lease.cancel_requested);
    assert_eq!(held[0].lease.operation, op);
    let waiting = view(&db, &gb).await;
    assert_eq!(
        waiting.tasks[0].state,
        TaskState::Queued(Some(Blocked::Files))
    );
    assert_eq!(
        waiting.tasks[1].state,
        TaskState::Queued(Some(Blocked::Resource))
    );
    assert_eq!(
        db.reserve(&provider())
            .await
            .unwrap()
            .unwrap()
            .task
            .id
            .to_string(),
        "independent"
    );
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    assert!(db.waiting_for_capacity(&provider()).await.unwrap());
    db.observe(op, Observation::Cancelled).await.unwrap();
    assert_eq!(
        db.observe(op, Observation::Succeeded).await,
        Err(ScheduleError::Stale)
    );
    assert_eq!(view(&db, &ga).await.tasks[0].state, TaskState::Cancelled);
    for expected in ["SRC", "sql"] {
        assert_eq!(
            db.reserve(&provider())
                .await
                .unwrap()
                .unwrap()
                .task
                .id
                .to_string(),
            expected
        );
    }
}

#[tokio::test]
async fn race_has_one_intent_and_retries_only_known_failure_within_the_original_budget() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let other = SqliteJournal::open(dir.path()).await.unwrap();
    let g = graph(&p, &a, &request, &["one"]).await;
    let (x, y) = tokio::join!(
        db.enqueue(RequestId::new(), &g, BTreeMap::new(), false),
        other.enqueue(RequestId::new(), &g, BTreeMap::new(), false)
    );
    assert!(matches!(
        (x, y),
        (Ok(_), Err(ScheduleError::Stale)) | (Err(ScheduleError::Stale), Ok(_))
    ));
    assert_eq!(edit(db, &g, Edit::Decline).await, Err(Error::Stale));
    let pool = provider();
    let (x, y) = tokio::join!(db.reserve(&pool), other.reserve(&pool));
    let choices = [x.unwrap(), y.unwrap()];
    assert_eq!(choices.iter().flatten().count(), 1);
    let op = choices
        .into_iter()
        .flatten()
        .next()
        .unwrap()
        .lease
        .operation;
    let retry = Control::Retry(g.plan().unwrap().tasks[0].id.clone());
    assert_eq!(
        other
            .control(RequestId::new(), &view(db, &g).await, retry.clone())
            .await,
        Err(ScheduleError::Stale)
    );
    assert_eq!(
        db.history(a.id).await.unwrap().entries[0].status,
        Status::Active
    );
    db.observe(op, Observation::Failed).await.unwrap();
    let failed = view(db, &g).await;
    assert_eq!(failed.tasks[0].operation, Some(op));
    db.control(RequestId::new(), &failed, retry.clone())
        .await
        .unwrap();
    other.close().await;
    p.journal.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let next = db.reserve(&pool).await.unwrap().unwrap();
    assert_ne!(op, next.lease.operation);
    assert_eq!(
        db.observe(op, Observation::Succeeded).await,
        Err(ScheduleError::Stale)
    );
    db.observe(next.lease.operation, Observation::Failed)
        .await
        .unwrap();
    let failed = view(&db, &g).await;
    assert_eq!(failed.tasks[0].attempts, 2);
    assert_eq!(
        db.control(RequestId::new(), &failed, retry).await,
        Err(ScheduleError::Limit)
    );
    assert_eq!(
        db.history(a.id).await.unwrap().entries[0].status,
        Status::Failed
    );
}

#[tokio::test]
async fn linked_routes_cannot_acquire_a_local_lease_even_after_reload() {
    use axiom_engine::ids::RepositoryId;
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};

    let dir = tempfile::tempdir().unwrap();
    let (p, project, request) = setup(dir.path()).await;
    let approved = graph(&p, &project, &request, &["one"]).await;
    let run = approved.input.run;
    let id =
        linked::EnvironmentId::try_from("11111111-1111-4111-8111-111111111111".to_owned()).unwrap();
    let mut task = approved.clone();
    task.workspace
        .as_mut()
        .unwrap()
        .plan
        .as_mut()
        .unwrap()
        .tasks[0]
        .target = linked::Target::Linked(Some(id));
    let mut input = approved.clone();
    input.input.repositories[0].target = linked::Target::Linked(None);
    let mut linked_grant = approved.clone();
    linked_grant.input.repositories[0].target = linked::Target::Linked(Some(id));
    let local_task = &approved.plan().unwrap().tasks[0];
    assert!(input.saved_environments(local_task).is_empty());
    assert_eq!(linked_grant.saved_environments(local_task), [id].into());
    assert_eq!(
        task.saved_environments(&task.plan().unwrap().tasks[0]),
        [id].into()
    );
    let mut unrelated = linked_grant.clone();
    unrelated.input.repositories[0].id = RepositoryId::new();
    assert!(unrelated.saved_environments(local_task).is_empty());
    let mut registration = approved.clone();
    registration.workspace.as_mut().unwrap().registrations[0]
        .registration
        .target = Target::T3("fixture/remote".into());
    let mut mismatch = approved.clone();
    mismatch.workspace.as_mut().unwrap().registrations[0].id = RepositoryId::new();
    let invalid = [task, input, linked_grant, registration, mismatch];
    for g in &invalid {
        assert_eq!(
            p.journal
                .enqueue(RequestId::new(), g, BTreeMap::new(), true)
                .await,
            Err(ScheduleError::Invalid)
        );
    }
    assert!(
        p.journal
            .schedule(run, &provider())
            .await
            .unwrap()
            .is_none()
    );

    let schedule = p
        .journal
        .enqueue(RequestId::new(), &approved, BTreeMap::new(), true)
        .await
        .unwrap();
    drop(p);
    // Simulate a saved snapshot from a client that did not enforce local routes.
    let mut db = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    for snapshot in invalid.iter().chain([&approved]) {
        sqlx::query("UPDATE planning SET state=? WHERE run_id=? AND sequence=?")
            .bind(serde_json::to_string(snapshot).unwrap())
            .bind(run.to_string())
            .bind(approved.sequence)
            .execute(&mut db)
            .await
            .unwrap();
        let reopened = SqliteJournal::open(dir.path()).await.unwrap();
        if snapshot == &approved {
            // The original local graph still gets its first and only grant.
            let launch = reopened.reserve(&provider()).await.unwrap().unwrap();
            for g in &invalid {
                assert_eq!(
                    schedule.launch(g, &schedule.tasks[0], launch.lease),
                    Err(ScheduleError::Invalid)
                );
            }
        } else {
            assert!(reopened.reserve(&provider()).await.unwrap().is_none());
            assert!(reopened.active().await.unwrap().is_empty());
            assert!(!reopened.waiting_for_capacity(&provider()).await.unwrap());
            let saved = view(&reopened, snapshot).await;
            assert_eq!(saved.sequence, schedule.sequence);
            assert_eq!(
                saved.tasks[0].state,
                TaskState::Queued(Some(Blocked::Capability))
            );
            assert_eq!(saved.tasks[0].attempts, 0);
            assert_eq!(saved.tasks[0].operation, None);
        }
    }
}

#[tokio::test]
async fn stage_approval_provider_and_catalog_are_independent_gates() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    db.save_settings(
        a.id,
        0,
        Layer::Project,
        Overrides {
            autonomy: Some(Autonomy::Assisted),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let awaiting = graph(&p, &a, &request, &["one"]).await;
    assert_eq!(
        db.enqueue(RequestId::new(), &awaiting, BTreeMap::new(), true)
            .await,
        Err(ScheduleError::Unapproved)
    );
    let g = edit(db, &awaiting, Edit::Approve).await.unwrap();
    assert_eq!(
        db.enqueue(RequestId::new(), &g, BTreeMap::new(), false)
            .await,
        Err(ScheduleError::Confirmation)
    );
    db.enqueue(RequestId::new(), &g, BTreeMap::new(), true)
        .await
        .unwrap();
    for (pool, reason) in [
        (Provider::default(), Blocked::Unavailable),
        (
            Provider {
                permitted: false,
                ..provider()
            },
            Blocked::Permission,
        ),
        (
            Provider {
                paid_usage_allowed_or_unused: false,
                ..provider()
            },
            Blocked::PaidUsage,
        ),
        (
            Provider {
                controlled: false,
                ..provider()
            },
            Blocked::Opaque,
        ),
        (
            Provider {
                capabilities: [Capability::Read].into(),
                ..provider()
            },
            Blocked::Capability,
        ),
        (
            Provider {
                capacity: 0,
                ..provider()
            },
            Blocked::Provider,
        ),
    ] {
        assert!(db.reserve(&pool).await.unwrap().is_none());
        assert!(!db.waiting_for_capacity(&pool).await.unwrap());
        let shown = db.schedule(g.input.run, &pool).await.unwrap().unwrap();
        assert_eq!(shown.tasks[0].state, TaskState::Queued(Some(reason)));
    }
    db.change_catalog(2, Change::Archive(a.id)).await.unwrap();
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(
        view(db, &g).await.tasks[0].state,
        TaskState::Queued(Some(Blocked::Permission))
    );
    assert!(db.active().await.unwrap().is_empty());
}

#[tokio::test]
async fn weighted_waiter_drains_its_own_slots_then_gets_the_pool_before_new_single_workers() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let b = project(dir.path(), db, "B two").await;
    let ga = graph(&p, &a, &request, &["first", "group", "single"]).await;
    let gb = graph(&p, &b, &request, &["x", "y", "z"]).await;
    let reqs = BTreeMap::from([delegation(
        &ga,
        1,
        Delegation::Managed {
            descendants: 2,
            depth: 2,
        },
    )]);
    db.enqueue(RequestId::new(), &ga, reqs, false)
        .await
        .unwrap();
    db.enqueue(RequestId::new(), &gb, BTreeMap::new(), false)
        .await
        .unwrap();
    let pool = Provider {
        capacity: 3,
        ..provider()
    };
    let mut keys = Vec::new();
    for expected in ["first", "x", "y"] {
        let launch = db.reserve(&pool).await.unwrap().unwrap();
        assert_eq!(launch.task.id.to_string(), expected);
        db.observe(launch.lease.operation, Observation::Running)
            .await
            .unwrap();
        keys.push(launch.lease.operation);
    }
    for key in keys {
        assert!(db.reserve(&pool).await.unwrap().is_none());
        db.observe(key, Observation::Succeeded).await.unwrap();
    }
    let next = db.reserve(&pool).await.unwrap().unwrap();
    assert_eq!(next.task.id.to_string(), "group");
    assert_eq!(next.lease.slots, 3);
}

#[tokio::test]
async fn v9_approval_survives_without_worker_intent_and_join_requires_every_success() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    set(&p.journal, a.id, Layer::NextRun, &[(Limit::Attempts, 0)]).await;
    let g = graph(&p, &a, &request, &["first", "second"]).await;
    p.journal.close().await;
    let mut connection = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::raw_sql(
        "DROP VIEW active_leases; DROP VIEW current_schedules; DROP TABLE worker_steps;
         DROP TABLE turn_observations; DROP TABLE schedules; PRAGMA user_version=9",
    )
    .execute(&mut connection)
    .await
    .unwrap();
    connection.close().await.unwrap();
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert_eq!(db.generation(g.input.run).await.unwrap(), Some(g.clone()));
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    db.enqueue(RequestId::new(), &g, BTreeMap::new(), false)
        .await
        .unwrap();
    let first = db.reserve(&provider()).await.unwrap().unwrap();
    let second = db.reserve(&provider()).await.unwrap().unwrap();
    db.observe(first.lease.operation, Observation::Succeeded)
        .await
        .unwrap();
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    db.observe(second.lease.operation, Observation::Succeeded)
        .await
        .unwrap();
    let join = db.reserve(&provider()).await.unwrap().unwrap();
    assert_eq!(join.task.id.to_string(), "join");
    db.observe(join.lease.operation, Observation::Failed)
        .await
        .unwrap();
    assert_eq!(
        db.control(
            RequestId::new(),
            &view(&db, &g).await,
            Control::Retry(join.task.id)
        )
        .await,
        Err(ScheduleError::Limit)
    );
}

#[tokio::test]
async fn inherited_limits_do_not_revoke_a_frozen_override_until_a_relevant_tightening() {
    use Limit::{Attempts, Depth, ProjectAgents, RepairCycles};
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    set(
        db,
        a.id,
        Layer::Project,
        &[(ProjectAgents, 2), (Depth, 1), (Attempts, 1)],
    )
    .await;
    set(
        db,
        a.id,
        Layer::NextRun,
        &[(ProjectAgents, 4), (Depth, 3), (Attempts, 3)],
    )
    .await;
    let g = graph(&p, &a, &request, &["group"]).await;
    let requirements = [delegation(
        &g,
        0,
        Delegation::Managed {
            descendants: 3,
            depth: 3,
        },
    )]
    .into();
    db.enqueue(RequestId::new(), &g, requirements, false)
        .await
        .unwrap();
    assert!(db.settings(a.id).await.unwrap().next_run.limits.is_empty());
    assert_eq!(view(db, &g).await.tasks[0].state, TaskState::Queued(None));
    set(db, a.id, Layer::Project, &[(RepairCycles, 1)]).await;
    set(db, a.id, Layer::NextRun, &[(ProjectAgents, 1)]).await;
    let first = db.reserve(&provider()).await.unwrap().unwrap();
    assert_eq!(first.lease.slots, 4);
    db.observe(first.lease.operation, Observation::Failed)
        .await
        .unwrap();
    db.control(
        RequestId::new(),
        &view(db, &g).await,
        Control::Retry(first.task.id),
    )
    .await
    .unwrap();
    assert!(db.waiting_for_capacity(&provider()).await.unwrap());
    set(db, a.id, Layer::Project, &[(ProjectAgents, 1)]).await;
    assert_eq!(
        view(db, &g).await.tasks[0].state,
        TaskState::Queued(Some(Blocked::Project))
    );
    // No release can make this group fit. An operator must change its limit.
    assert!(!db.waiting_for_capacity(&provider()).await.unwrap());
    set(db, a.id, Layer::Ceilings, &[(Depth, 2)]).await;
    assert_eq!(
        view(db, &g).await.tasks[0].state,
        TaskState::Queued(Some(Blocked::Depth))
    );
    assert!(db.reserve(&provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn wait_for_an_external_workflow_to_release_capacity_even_if_the_driver_has_no_jobs() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let other = SqliteJournal::open(dir.path()).await.unwrap();
    let g = graph(&p, &a, &request, &["one"]).await;
    let pool = Provider {
        capacity: 1,
        ..provider()
    };
    let mut existing = input();
    existing.run = RunId::new();
    let id = existing.project;
    let mut launch = p.start(existing, id, Model::SolMedium).await.unwrap();
    db.enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    assert!(db.active().await.unwrap().is_empty());
    assert!(db.reserve(&pool).await.unwrap().is_none());
    assert!(db.waiting_for_capacity(&pool).await.unwrap());
    launch.sequence += 1;
    launch.state = State::Failed;
    other.append(&launch).await.unwrap();
    // Closing the race between a failed reserve and checking the wait state.
    assert!(db.waiting_for_capacity(&pool).await.unwrap());
    let worker = db.reserve(&pool).await.unwrap().unwrap();
    assert!(worker.may_start());
    assert!(!other.active().await.unwrap()[0].may_start());
    assert!(!db.waiting_for_capacity(&pool).await.unwrap());
    let mut substituted = worker.clone();
    substituted.lease.operation = Default::default();
    assert!(!substituted.may_start());
}

#[tokio::test]
async fn only_the_last_safe_phase_can_fence_a_worker_and_only_one_recovery_wins() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let other = SqliteJournal::open(dir.path()).await.unwrap();
    let mut connection = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    let phases = [
        "Preparing",
        "Prepared",
        "Registering",
        "Registered",
        "Collision",
        "Rejected",
        "Launching",
        "Bound",
    ];
    let g = graph(&p, &a, &request, &phases).await;
    db.enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    for phase in phases {
        let launch = db.reserve(&provider()).await.unwrap().unwrap();
        assert_eq!(launch.task.id.to_string(), phase);
        let op = launch.lease.operation;
        sqlx::query(
            "INSERT INTO worker_steps(operation,revision,state)
            VALUES(?1,1,json_object('phase','Preparing')),(?1,2,json_object('phase',?2))",
        )
        .bind(op.to_string())
        .bind(phase)
        .execute(&mut connection)
        .await
        .unwrap();
        let (x, y) = tokio::join!(
            db.recover_prelaunch(RequestId::new(), op),
            other.recover_prelaunch(RequestId::new(), op)
        );
        let outcomes = [x.unwrap(), y.unwrap()];
        if matches!(phase, "Launching" | "Bound") {
            assert_eq!(outcomes, [false, false]);
            assert_eq!(db.active().await.unwrap().len(), 1);
            db.observe(op, Observation::Failed).await.unwrap();
        } else {
            assert_eq!(outcomes.iter().filter(|&&b| b).count(), 1);
        }
        assert!(db.active().await.unwrap().is_empty());
    }
    assert!(!db.waiting_for_capacity(&provider()).await.unwrap());
}

#[tokio::test]
async fn observations_and_invalidation_reference_one_grant_without_advancing_fairness() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let g = graph(&p, &a, &request, &["one"]).await;
    db.enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    let launch = db.reserve(&provider()).await.unwrap().unwrap();
    let op = launch.lease.operation;
    db.observe(op, Observation::Running).await.unwrap();
    assert_eq!(
        db.invalidate_worker(g.input.run, op).await,
        Err(ScheduleError::Stale)
    );
    db.observe(op, Observation::Succeeded).await.unwrap();
    db.invalidate_worker(g.input.run, op).await.unwrap();
    let failed = view(db, &g).await;
    let retry = RequestId::new();
    db.control(retry, &failed, Control::Retry(launch.task.id))
        .await
        .unwrap();
    let second = db.reserve(&provider()).await.unwrap().unwrap();
    assert_eq!(
        db.invalidate_worker(g.input.run, op).await,
        Err(ScheduleError::Stale)
    );
    db.control(RequestId::new(), &view(db, &g).await, Control::Cancel)
        .await
        .unwrap();
    assert!(
        db.recover_prelaunch(RequestId::new(), second.lease.operation)
            .await
            .unwrap()
    );
    assert_eq!(view(db, &g).await.tasks[0].state, TaskState::Cancelled);
    let mut connection = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT count(*), count(DISTINCT command_id), count(operation) FROM schedules",
    )
    .fetch_one(&mut connection)
    .await
    .unwrap();
    assert_eq!(counts, (9, 9, 2));
    let recorded: String =
        sqlx::query_scalar("SELECT command_id FROM schedules WHERE kind='Retry'")
            .fetch_one(&mut connection)
            .await
            .unwrap();
    assert_eq!(recorded, retry.to_string());
    let events: Vec<String> = sqlx::query_scalar(
        "SELECT kind FROM schedules WHERE related_operation=? ORDER BY sequence",
    )
    .bind(op.to_string())
    .fetch_all(&mut connection)
    .await
    .unwrap();
    assert_eq!(
        events,
        ["Grant", "Running", "Succeeded", "InvalidateWorker", "Retry"]
    );
}

#[tokio::test]
async fn same_value_from_a_different_layer_is_not_a_tightening() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    set(db, a.id, Layer::NextRun, &[(Limit::ProjectAgents, 4)]).await;
    let g = graph(&p, &a, &request, &["group"]).await;
    let reqs = [delegation(
        &g,
        0,
        Delegation::Managed {
            descendants: 3,
            depth: 2,
        },
    )]
    .into();
    db.enqueue(RequestId::new(), &g, reqs, false).await.unwrap();
    set(db, a.id, Layer::Project, &[(Limit::ProjectAgents, 3)]).await;
    let s = view(db, &g).await;
    assert_eq!(s.tasks[0].state, TaskState::Queued(None));
    db.control(RequestId::new(), &s, Control::Pause)
        .await
        .unwrap();
    set(db, a.id, Layer::Project, &[(Limit::ProjectAgents, 1)]).await;
    set(db, a.id, Layer::Project, &[(Limit::ProjectAgents, 4)]).await;
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    db.control(RequestId::new(), &view(db, &g).await, Control::Resume)
        .await
        .unwrap();
    assert_eq!(
        db.reserve(&provider()).await.unwrap().unwrap().lease.slots,
        4
    );
}

#[tokio::test]
async fn uncertain_lease_cannot_starve_small_work_behind_a_weighted_waiter() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let b = project(dir.path(), db, "Pool B").await;
    let c = project(dir.path(), db, "Pool C").await;
    let ga = graph(&p, &a, &request, &["group"]).await;
    let gb = graph(&p, &b, &request, &["unknown"]).await;
    let gc = graph(&p, &c, &request, &["small"]).await;
    let pool = Provider {
        capacity: 3,
        ..provider()
    };
    db.enqueue(RequestId::new(), &gb, Default::default(), false)
        .await
        .unwrap();
    let pending = db.reserve(&pool).await.unwrap().unwrap();
    db.observe(pending.lease.operation, Observation::Unknown)
        .await
        .unwrap();
    db.enqueue(
        RequestId::new(),
        &ga,
        [delegation(
            &ga,
            0,
            Delegation::Managed {
                descendants: 2,
                depth: 2,
            },
        )]
        .into(),
        false,
    )
    .await
    .unwrap();
    db.enqueue(RequestId::new(), &gc, Default::default(), false)
        .await
        .unwrap();
    let small = db.reserve(&pool).await.unwrap().unwrap();
    assert_eq!(small.task.project, c.id);
    db.observe(small.lease.operation, Observation::Succeeded)
        .await
        .unwrap();
    db.observe(pending.lease.operation, Observation::Succeeded)
        .await
        .unwrap();
    assert_eq!(db.reserve(&pool).await.unwrap().unwrap().task.project, a.id);
}

#[tokio::test]
async fn dedicated_provider_limit_is_enforced_before_any_worker_lease() {
    let dir = tempfile::tempdir().unwrap();
    let (mut p, _, _) = setup(dir.path()).await;
    p.journal = p
        .journal
        .with_start_profile(|| Box::pin(async { Provider::local(1) }));
    let mut launch = input();
    launch.run = RunId::new();
    p.start(launch.clone(), launch.project, Model::SolMedium)
        .await
        .unwrap();
    let mut other = input();
    other.run = RunId::new();
    other.request = RequestId::new();
    assert_eq!(
        p.start(other.clone(), other.project, Model::SolMedium)
            .await,
        Err(Error::Limit)
    );
    assert!(p.journal.active().await.unwrap().is_empty());
}

#[tokio::test]
async fn narrower_frozen_global_budget_drains_for_a_single_slot() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let b = project(dir.path(), db, "Wider").await;
    set(db, a.id, Layer::NextRun, &[(Limit::GlobalAgents, 1)]).await;
    let ga = graph(&p, &a, &request, &["narrow"]).await;
    let gb = graph(&p, &b, &request, &["b1", "b2", "b3"]).await;
    db.enqueue(RequestId::new(), &gb, Default::default(), false)
        .await
        .unwrap();
    let mut keys = vec![];
    for _ in 0..2 {
        let active = db.reserve(&provider()).await.unwrap().unwrap();
        db.observe(active.lease.operation, Observation::Running)
            .await
            .unwrap();
        keys.push(active.lease.operation);
    }
    db.enqueue(RequestId::new(), &ga, Default::default(), false)
        .await
        .unwrap();
    for op in keys {
        assert_eq!(
            view(db, &gb).await.tasks[2].state,
            TaskState::Queued(Some(Blocked::Priority))
        );
        assert!(db.reserve(&provider()).await.unwrap().is_none());
        db.observe(op, Observation::Succeeded).await.unwrap();
    }
    assert_eq!(
        db.reserve(&provider()).await.unwrap().unwrap().task.project,
        a.id
    );
}

#[tokio::test]
async fn older_waiter_gets_both_shared_resources_without_blocking_disjoint_work() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let b = project(dir.path(), db, "Resource B").await;
    let c = project(dir.path(), db, "Resource C").await;
    let ga = graph(&p, &a, &request, &["needs-both"]).await;
    let gb = graph(&p, &b, &request, &["left", "left2", "independent"]).await;
    let gc = graph(&p, &c, &request, &["right", "right2"]).await;
    let resources = |g: &Generation, n: usize, keys: &[&str]| {
        (
            g.plan().unwrap().tasks[n].id.clone(),
            Requirements {
                resources: keys.iter().copied().map(String::from).collect(),
                ..Default::default()
            },
        )
    };
    for (g, key) in [(&gb, "r1"), (&gc, "r2")] {
        db.enqueue(
            RequestId::new(),
            g,
            [resources(g, 0, &[key]), resources(g, 1, &[key])].into(),
            false,
        )
        .await
        .unwrap();
    }
    let left = db.reserve(&provider()).await.unwrap().unwrap();
    // Join before the second grant. While the first start is still
    // uncertain, it cannot stop another project from taking r2.
    db.enqueue(
        RequestId::new(),
        &ga,
        [resources(&ga, 0, &["r1", "r2"])].into(),
        false,
    )
    .await
    .unwrap();
    let right = db.reserve(&provider()).await.unwrap().unwrap();
    for l in [&left, &right] {
        db.observe(l.lease.operation, Observation::Running)
            .await
            .unwrap();
    }
    assert_eq!(left.task.project, b.id);
    assert_eq!(right.task.project, c.id);
    db.observe(left.lease.operation, Observation::Succeeded)
        .await
        .unwrap();
    let disjoint = db.reserve(&provider()).await.unwrap().unwrap();
    assert_eq!(disjoint.task.id.to_string(), "independent");
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    db.observe(right.lease.operation, Observation::Succeeded)
        .await
        .unwrap();
    assert_eq!(
        db.reserve(&provider()).await.unwrap().unwrap().task.project,
        a.id
    );
}

#[tokio::test]
async fn stale_reconcile_after_a_pause_cannot_fence_original_grants() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let other = SqliteJournal::open(dir.path()).await.unwrap();
    let g = graph(&p, &a, &request, &["first", "second"]).await;
    db.enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    let op = db
        .reserve(&provider())
        .await
        .unwrap()
        .unwrap()
        .lease
        .operation;
    let second = db
        .reserve(&provider())
        .await
        .unwrap()
        .unwrap()
        .lease
        .operation;
    let before = view(db, &g).await;
    other
        .control(RequestId::new(), &before, Control::Pause)
        .await
        .unwrap();
    assert_eq!(
        db.reconcile_prelaunch(RequestId::new(), &before, &[op, second])
            .await,
        Err(ScheduleError::Stale)
    );
    assert_eq!(db.active().await.unwrap().len(), 2);
    let recovered = db
        .reconcile_prelaunch(RequestId::new(), &view(db, &g).await, &[op, second])
        .await
        .unwrap();
    assert_eq!(recovered, [op, second]);
    assert!(db.active().await.unwrap().is_empty());
}

#[tokio::test]
async fn disjoint_sibling_does_not_forfeit_an_older_runs_resource_priority() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let b = project(dir.path(), db, "Resource B").await;
    let c = project(dir.path(), db, "Resource C").await;
    let ga = graph(&p, &a, &request, &["needs-both"]).await;
    let gb = graph(&p, &b, &request, &["left"]).await;
    let gc = graph(&p, &c, &request, &["right"]).await;
    let resources = |g: &Generation, n: usize, keys: &[&str]| {
        (
            g.plan().unwrap().tasks[n].id.clone(),
            Requirements {
                resources: keys.iter().copied().map(String::from).collect(),
                ..Default::default()
            },
        )
    };
    for (g, key) in [(&gb, "r1"), (&gc, "r2")] {
        db.enqueue(RequestId::new(), g, [resources(g, 0, &[key])].into(), false)
            .await
            .unwrap();
    }
    let left = db.reserve(&provider()).await.unwrap().unwrap();
    // Join before the second grant. While the first start is still
    // uncertain, it cannot stop another project from taking r2.
    db.enqueue(
        RequestId::new(),
        &ga,
        [resources(&ga, 0, &["r1", "r2"])].into(),
        false,
    )
    .await
    .unwrap();
    let right = db.reserve(&provider()).await.unwrap().unwrap();
    for l in [&left, &right] {
        db.observe(l.lease.operation, Observation::Running)
            .await
            .unwrap();
    }
    assert_eq!(left.task.project, b.id);
    assert_eq!(right.task.project, c.id);

    let x = left.lease.operation;
    let y = right.lease.operation;
    for (pr, name, key) in [(&a, "sibling", ""), (&b, "left", "r1"), (&c, "right", "r2")] {
        let g = graph(&p, pr, &request, &[name]).await;
        let reqs = if key.is_empty() {
            BTreeMap::new()
        } else {
            [resources(&g, 0, &[key])].into()
        };
        db.enqueue(RequestId::new(), &g, reqs, false).await.unwrap();
    }
    db.observe(x, Observation::Succeeded).await.unwrap();
    let other = db
        .reserve(&provider())
        .await
        .unwrap()
        .expect("expected unrelated work");
    assert_eq!(other.task.id.to_string(), "sibling");
    db.observe(other.lease.operation, Observation::Running)
        .await
        .unwrap();

    // Serving a disjoint run in A changes its project cursor, not the
    // older request's priority for r1. The next scan still protects it.
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    db.observe(y, Observation::Succeeded).await.unwrap();
    let after = SqliteJournal::open(dir.path()).await.unwrap();
    let first = after.reserve(&provider()).await.unwrap().unwrap();
    assert_eq!(first.task.id.to_string(), "needs-both");
    assert_eq!(first.task.project, a.id);
}
#[tokio::test]
async fn new_planning_turns_cannot_repeatedly_take_the_last_released_slot() {
    let dir = tempfile::tempdir().unwrap();
    let (mut p, a, request) = setup(dir.path()).await;
    p.journal = p
        .journal
        .with_start_profile(|| Box::pin(async { Provider::local(1) }));
    let db = &p.journal;
    let g = graph(&p, &a, &request, &["old"]).await;
    let mut first = input();
    first.run = RunId::new();
    let project = first.project;
    let mut running = p.start(first, project, Model::SolMedium).await.unwrap();
    db.enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    let pool = Provider {
        capacity: 1,
        ..provider()
    };

    running.sequence += 1;
    running.state = State::Failed;
    db.append(&running).await.unwrap();
    for _ in 0..8 {
        let mut next = input();
        next.project = project;
        next.run = RunId::new();
        next.request = RequestId::new();
        assert_eq!(
            p.start(next.clone(), project, Model::SolMedium).await,
            Err(Error::Limit)
        );
        assert!(db.generation(next.run).await.unwrap().is_none());
    }
    let first = db.reserve(&pool).await.unwrap().unwrap();
    assert_eq!(first.task.project, a.id);
    db.observe(first.lease.operation, Observation::Succeeded)
        .await
        .unwrap();
    let mut next = input();
    next.project = project;
    next.run = RunId::new();
    next.request = RequestId::new();
    p.start(next, project, Model::SolMedium).await.unwrap();
}

#[tokio::test]
async fn confirmed_standalone_turns_yield_to_an_older_one_slot_budget() {
    use axiom_engine::{clarification as c, feature as f};
    for finish_question in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let (mut p, a, request) = setup(dir.path()).await;
        p.journal = p
            .journal
            .with_start_profile(|| Box::pin(async { Provider::local(2) }));
        let db = &p.journal;
        set(db, a.id, Layer::NextRun, &[(Limit::GlobalAgents, 1)]).await;
        let g = graph(&p, &a, &request, &["old"]).await;
        let mut old: serde_json::Value =
            serde_json::from_str(include_str!("../fixtures/m2-v4.json")).unwrap();
        let mut question: c::Run = serde_json::from_value(old["clarifications"].take()).unwrap();
        let mut feature: f::Run = serde_json::from_value(old["features"].take()).unwrap();
        feature.implementation = None;
        feature.delivery = None;
        let mut binding = feature.binding.take().unwrap();
        binding.status = f::AgentStatus::Running;
        feature.revision = 1;
        feature.phase = f::Phase::Preparing;
        f::Journal::append(db, &feature).await.unwrap();
        feature.revision += 1;
        feature.phase = f::Phase::Bound;
        feature.binding = Some(binding);
        f::Journal::append(db, &feature).await.unwrap();
        question.revision = 1;
        question.phase = c::Phase::Launching;
        c::Journal::append(db, &question).await.unwrap();
        question.revision += 1;
        question.phase = c::Phase::Asking;
        c::Journal::append(db, &question).await.unwrap();
        db.enqueue(RequestId::new(), &g, Default::default(), false)
            .await
            .unwrap();
        let pool = Provider::local(2);
        assert!(db.reserve(&pool).await.unwrap().is_none());

        // Either order must protect the next release from being refilled.
        feature.revision += 1;
        feature.binding.as_mut().unwrap().status = f::AgentStatus::Completed;
        question.revision += 1;
        question.phase = c::Phase::Completed;
        if finish_question {
            c::Journal::append(db, &question).await.unwrap();
            let mut other = question.clone();
            other.revision += 1;
            other.id = RunId::new().to_string().parse().unwrap();
            other.phase = c::Phase::Launching;
            assert_eq!(c::Journal::append(db, &other).await, Err(c::Error::Limit));
            assert!(db.reserve(&pool).await.unwrap().is_none());
            f::Journal::append(db, &feature).await.unwrap();
        } else {
            f::Journal::append(db, &feature).await.unwrap();
            let mut other = feature.clone();
            other.revision += 1;
            other.id = RunId::new().to_string().parse().unwrap();
            other.phase = f::Phase::Preparing;
            other.binding = None;
            assert_eq!(
                f::Journal::append(db, &other).await,
                Err(f::Error::Provider(c::Error::Limit))
            );
            assert!(db.reserve(&pool).await.unwrap().is_none());
            c::Journal::append(db, &question).await.unwrap();
        }
        assert_eq!(db.reserve(&pool).await.unwrap().unwrap().task.project, a.id);
    }
}

#[tokio::test]
async fn stale_worker_identity_retains_the_ceiling_without_vetoing_a_planning_turn() {
    let dir = tempfile::tempdir().unwrap();
    let (mut p, a, request) = setup(dir.path()).await;
    p.journal = p
        .journal
        .with_start_profile(|| Box::pin(async { Provider::local(1) }));
    let g = graph(&p, &a, &request, &["old"]).await;
    p.journal
        .enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    // A restart left a one-slot receipt, but the live server no longer matches.
    p.journal = SqliteJournal::open(dir.path())
        .await
        .unwrap()
        .with_start_profile(|| {
            Box::pin(async {
                Provider {
                    capacity: 1,
                    ..Default::default()
                }
            })
        });
    let db = &p.journal;
    assert!(db.reserve(&Provider::default()).await.unwrap().is_none());
    let mut next = input();
    next.run = RunId::new();
    let id = next.project;
    let mut turn = p.start(next.clone(), id, Model::SolMedium).await.unwrap();
    next.run = RunId::new();
    next.request = RequestId::new();
    assert_eq!(p.start(next, id, Model::SolMedium).await, Err(Error::Limit));
    turn.sequence += 1;
    turn.state = State::Failed;
    db.append(&turn).await.unwrap();
    assert_eq!(
        db.reserve(&Provider::local(1))
            .await
            .unwrap()
            .unwrap()
            .task
            .project,
        a.id
    );
}

#[tokio::test]
async fn resource_priority_is_shared_with_standalone_admission() {
    let dir = tempfile::tempdir().unwrap();
    let (mut p, a, request) = setup(dir.path()).await;
    p.journal = p
        .journal
        .with_start_profile(|| Box::pin(async { Provider::local(2) }));
    let db = &p.journal;
    let b = project(dir.path(), db, "W").await;
    let c = project(dir.path(), db, "Y").await;
    let holder = graph(&p, &a, &request, &["holder"]).await;
    let older = graph(&p, &b, &request, &["older"]).await;
    let younger = graph(&p, &c, &request, &["younger"]).await;
    let requirements = |g: &Generation, names: &[&str]| {
        BTreeMap::from([(
            g.plan().unwrap().tasks[0].id.clone(),
            Requirements {
                resources: names.iter().copied().map(String::from).collect(),
                ..Default::default()
            },
        )])
    };
    let pool = Provider::local(2);
    db.enqueue(
        RequestId::new(),
        &holder,
        requirements(&holder, &["x"]),
        false,
    )
    .await
    .unwrap();
    let h = db.reserve(&pool).await.unwrap().unwrap();
    db.observe(h.lease.operation, Observation::Running)
        .await
        .unwrap();
    db.enqueue(
        RequestId::new(),
        &older,
        requirements(&older, &["x", "y"]),
        false,
    )
    .await
    .unwrap();
    db.enqueue(
        RequestId::new(),
        &younger,
        requirements(&younger, &["y"]),
        false,
    )
    .await
    .unwrap();
    assert!(db.reserve(&pool).await.unwrap().is_none());
    assert_eq!(
        db.schedule(younger.input.run, &pool)
            .await
            .unwrap()
            .unwrap()
            .tasks[0]
            .state,
        TaskState::Queued(Some(Blocked::Priority))
    );
    let mut next = input();
    next.run = RunId::new();
    let id = next.project;
    p.start(next, id, Model::SolMedium)
        .await
        .expect("younger priority-blocked turn vetoed a standalone start");
    db.observe(h.lease.operation, Observation::Succeeded)
        .await
        .unwrap();
    assert_eq!(db.reserve(&pool).await.unwrap().unwrap().task.project, b.id);
}

#[tokio::test]
async fn lost_standalone_observation_cannot_drain_a_compatible_spare_slot() {
    let dir = tempfile::tempdir().unwrap();
    let (mut p, a, request) = setup(dir.path()).await;
    p.journal = p
        .journal
        .with_start_profile(|| Box::pin(async { Provider::local(2) }));
    let db = &p.journal;
    let b = project(dir.path(), db, "Other").await;
    set(db, a.id, Layer::NextRun, &[(Limit::GlobalAgents, 1)]).await;
    let older = graph(&p, &a, &request, &["older"]).await;
    let younger = graph(&p, &b, &request, &["first", "second"]).await;
    let mut existing = input();
    existing.run = RunId::new();
    let running = p
        .start(existing.clone(), existing.project, Model::SolMedium)
        .await
        .unwrap();
    db.enqueue(RequestId::new(), &older, Default::default(), false)
        .await
        .unwrap();
    db.enqueue(RequestId::new(), &younger, Default::default(), false)
        .await
        .unwrap();
    let pool = Provider::local(2);
    assert!(db.reserve(&pool).await.unwrap().is_none());
    assert_eq!(
        p.inspect_exact(&running).await,
        Err(Error::Provider(ProviderError::Missing))
    );
    let after = SqliteJournal::open(dir.path()).await.unwrap();
    let first = after
        .reserve(&pool)
        .await
        .unwrap()
        .expect("spare slot after lost inspection");
    assert_eq!(first.task.project, b.id);
    assert!(after.reserve(&pool).await.unwrap().is_none());
    after
        .observe(first.lease.operation, Observation::Succeeded)
        .await
        .unwrap();

    p.threads
        .observation
        .set(Some((binding(), Response::Running)));
    assert_eq!(p.inspect_exact(&running).await.unwrap(), running);
    assert!(after.reserve(&pool).await.unwrap().is_none());
    p.threads
        .observation
        .set(Some((binding(), Response::Failed)));
    p.inspect_exact(&running).await.unwrap();
    assert_eq!(
        after.reserve(&pool).await.unwrap().unwrap().task.project,
        a.id
    );
}

#[tokio::test]
async fn v10_upgrade_keeps_the_existing_grant_and_fences_old_capacity_readers() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let g = graph(&p, &a, &request, &["old"]).await;
    p.journal
        .enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    let original = p.journal.reserve(&provider()).await.unwrap().unwrap();
    p.journal.close().await;
    let options = SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3"));
    let mut before = SqliteConnection::connect_with(&options).await.unwrap();
    sqlx::raw_sql("DROP TABLE turn_observations; PRAGMA user_version=10")
        .execute(&mut before)
        .await
        .unwrap();
    before.close().await.unwrap();
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let active = db.active().await.unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].lease, original.lease);
    assert!(!active[0].may_start());
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    let mut after = SqliteConnection::connect_with(&options).await.unwrap();
    let version: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(&mut after)
        .await
        .unwrap();
    assert_eq!(version, 12);
}

#[tokio::test]
async fn v11_upgrade_preserves_unpinned_workers_without_authorizing_another_start() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let dir = tempfile::tempdir().unwrap();
    let (p, project, request) = setup(dir.path()).await;
    let g = graph(&p, &project, &request, &["old"]).await;
    p.journal
        .enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    let grant = p.journal.reserve(&provider()).await.unwrap().unwrap();
    p.journal.close().await;
    let options = SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3"));
    let mut previous = SqliteConnection::connect_with(&options).await.unwrap();
    sqlx::raw_sql(
        "DROP VIEW stale_integration_inputs; DROP VIEW current_integrations;
         DROP TABLE integration_steps; DROP TABLE schedule_pins; PRAGMA user_version=11",
    )
    .execute(&mut previous)
    .await
    .unwrap();
    previous.close().await.unwrap();
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert!(db.pins(g.input.run).await.unwrap().is_none());
    assert!(
        db.integration(grant.lease.operation)
            .await
            .unwrap()
            .is_none()
    );
    let active = db.active().await.unwrap().pop().unwrap();
    assert_eq!(active.lease, grant.lease);
    assert!(!active.may_start());
    assert_eq!(
        db.begin_integration(&grant).await,
        Err(axiom_engine::feature::Error::Stale)
    );
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    db.observe(active.lease.operation, Observation::Succeeded)
        .await
        .unwrap();
    assert_eq!(view(&db, &g).await.tasks[0].state, TaskState::Succeeded);
}

mod integration {
    use super::super::worker::git;
    use super::*;
    use axiom_engine::{
        feature::Error, implementation::Evidence, parallel::Suite, scheduler::Launch,
    };
    use axiom_infrastructure::integration::{Phase, Record};

    #[tokio::test]
    async fn pin_failure_and_transaction_rollback_never_leave_an_unpinned_schedule() {
        use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
        let dir = tempfile::tempdir().unwrap();
        let (p, project, request) = setup(dir.path()).await;
        let db = &p.journal;
        let g = graph(&p, &project, &request, &["writer"]).await;
        let enqueue = || db.enqueue_local(RequestId::new(), &g, Default::default(), false);
        assert_eq!(enqueue().await, Err(ScheduleError::Worker));
        assert!(
            db.schedule(g.input.run, &provider())
                .await
                .unwrap()
                .is_none()
        );

        let Target::Local(source) = &project.repositories[0].registration.target else {
            unreachable!()
        };
        git(source, &["commit", "--allow-empty", "-m", "base"]);
        let base = git(source, &["rev-parse", "HEAD"]);
        let options =
            SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3"));
        let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
        sqlx::query(
            "CREATE TRIGGER reject_pins BEFORE INSERT ON schedule_pins
             BEGIN SELECT RAISE(FAIL, 'test write failure'); END",
        )
        .execute(&mut connection)
        .await
        .unwrap();
        assert_eq!(enqueue().await, Err(ScheduleError::Storage));
        assert!(
            db.schedule(g.input.run, &provider())
                .await
                .unwrap()
                .is_none()
        );
        assert!(db.pins(g.input.run).await.unwrap().is_none());
        sqlx::query("DROP TRIGGER reject_pins")
            .execute(&mut connection)
            .await
            .unwrap();

        enqueue().await.unwrap();
        git(source, &["commit", "--allow-empty", "-m", "new source"]);
        assert_eq!(enqueue().await, Err(ScheduleError::Stale));
        let pins = db.pins(g.input.run).await.unwrap().unwrap();
        assert_eq!(pins.len(), 1);
        assert_eq!(pins[&project.repositories[0].id].base.as_str(), base);
    }

    async fn local(dir: &Path) -> (SqliteJournal, Generation) {
        let (p, project, request) = setup(dir).await;
        let db = &p.journal;
        let Target::Local(source) = &project.repositories[0].registration.target else {
            unreachable!()
        };
        git(source, &["commit", "--allow-empty", "-m", "base"]);
        let settings = db.settings(project.id).await.unwrap().effective().unwrap();
        let g = p
            .request(&project, request, Model::SolMedium, settings)
            .await
            .unwrap();
        let tasks = [("a", &[][..]), ("b", &["a"][..]), ("c", &["b"][..])].map(|(name, deps)| {
            let mut t = task(&g, name, deps);
            t.role = Role::Verifier;
            t.scopes[0].write.clear();
            t.capabilities.retain(|cap| *cap != Capability::Write);
            t
        });
        let g = propose(&p, &g, tasks.into(), &[]).await;
        db.enqueue_local(RequestId::new(), &g, Default::default(), false)
            .await
            .unwrap();
        (p.journal, g)
    }

    async fn prepare(db: &SqliteJournal, grant: &Launch, root: &Path) -> Record {
        let record = db.begin_integration(grant).await.unwrap();
        let pins = db.pins(grant.generation.input.run).await.unwrap().unwrap();
        let vector = pins
            .iter()
            .map(|(id, pin)| (*id, pin.base.clone()))
            .collect();
        let commands = if axiom_engine::execution::writer(&grant.task).is_some() {
            vec![]
        } else {
            grant.task.checks.clone()
        };
        let suite = Suite::prepare(root, &pins, vector, &[], commands, None).unwrap();
        let prepared = Record {
            phase: Phase::Preparing,
            suite: Some(suite),
            ..record.clone()
        };
        db.save_integration(grant, &record, &prepared)
            .await
            .unwrap();
        prepared
    }

    fn check(record: &Record) -> Record {
        Record {
            phase: Phase::Checking,
            ..record.clone()
        }
    }

    fn receipt(record: &Record) -> Record {
        let mut next = Record {
            phase: Phase::Passed,
            ..record.clone()
        };
        let suite = next.suite.as_mut().unwrap();
        suite.evidence.push(Evidence {
            directory: suite.copies[&suite.commands[0].repository].check_path(),
            exit: Some(0),
            checkout_changed: false,
            duration_ms: 1,
            output: String::new(),
        });
        next
    }

    async fn checked(db: &SqliteJournal, root: &Path) -> Record {
        let grant = db.reserve(&provider()).await.unwrap().unwrap();
        let prepared = prepare(db, &grant, root).await;
        let checking = check(&prepared);
        db.save_integration(&grant, &prepared, &checking)
            .await
            .unwrap();
        let passed = receipt(&checking);
        db.save_integration(&grant, &checking, &passed)
            .await
            .unwrap();
        passed
    }

    #[tokio::test]
    async fn writing_alone_cannot_pass_or_release_an_unacknowledged_writer_check() {
        use axiom_engine::{
            execution,
            feature::{self, AgentStatus},
            implementation::{Candidate, Implementation, Stage},
        };
        use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
        let dir = tempfile::tempdir().unwrap();
        let (p, project, request) = setup(dir.path()).await;
        let db = &p.journal;
        let Target::Local(source) = &project.repositories[0].registration.target else {
            unreachable!()
        };
        git(source, &["commit", "--allow-empty", "-m", "base"]);
        let g = graph(&p, &project, &request, &["writer"]).await;
        db.enqueue_local(RequestId::new(), &g, Default::default(), false)
            .await
            .unwrap();
        let grant = db.reserve(&provider()).await.unwrap().unwrap();
        let op = grant.lease.operation;
        let prepared = prepare(db, &grant, dir.path()).await;
        let writing = Record {
            phase: Phase::Writing,
            ..prepared.clone()
        };
        db.save_integration(&grant, &prepared, &writing)
            .await
            .unwrap();
        assert!(db.worker_run(op).await.unwrap().is_none());
        assert_eq!(
            db.observe(op, Observation::Succeeded).await,
            Err(ScheduleError::Stale)
        );
        assert_eq!(db.active().await.unwrap()[0].lease, grant.lease);

        // Model a crash after a detached check was journalled. Even a
        // completed provider cannot release that check's reservation.
        let suite = writing.suite.unwrap();
        let repo = grant.task.scopes[0].repository;
        let mut worker = suite.pins[&repo]
            .writer(dir.path(), suite.vector[&repo].clone())
            .unwrap();
        worker.phase = feature::Phase::Bound;
        worker.project = Some(project.id);
        worker.binding = Some(feature::Binding {
            project: project.id,
            thread: binding().thread,
            turn: binding().turn,
            status: AgentStatus::Completed,
        });
        worker.implementation = Some(Implementation {
            request: execution::request(&g, &grant.task).unwrap(),
            stage: Stage::Testing,
            candidate: Some(Candidate {
                sha: "1".repeat(40).try_into().unwrap(),
                files: vec!["writer/output".into()],
                diff: String::new(),
            }),
            evidence: None,
        });
        let options =
            SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3"));
        let mut connection = SqliteConnection::connect_with(&options).await.unwrap();
        let insert = "INSERT INTO worker_steps(operation,revision,state) VALUES (?,?,?)";
        sqlx::query(insert)
            .bind(op.to_string())
            .bind(worker.revision)
            .bind(serde_json::to_string(&worker).unwrap())
            .execute(&mut connection)
            .await
            .unwrap();
        for outcome in [
            Observation::Succeeded,
            Observation::Failed,
            Observation::Cancelled,
        ] {
            assert_eq!(db.observe(op, outcome).await, Err(ScheduleError::Stale));
        }
        assert!(!db.recover_prelaunch(RequestId::new(), op).await.unwrap());
        assert_eq!(db.active().await.unwrap()[0].lease, grant.lease);

        worker.revision += 1;
        let work = worker.implementation.as_mut().unwrap();
        work.stage = Stage::Passed;
        work.evidence = Some(Evidence {
            directory: worker.path.clone(),
            exit: Some(0),
            checkout_changed: false,
            duration_ms: 1,
            output: String::new(),
        });
        sqlx::query(insert)
            .bind(op.to_string())
            .bind(worker.revision)
            .bind(serde_json::to_string(&worker).unwrap())
            .execute(&mut connection)
            .await
            .unwrap();
        assert_eq!(
            db.observe(op, Observation::Succeeded).await,
            Err(ScheduleError::Stale)
        );
        assert_eq!(db.active().await.unwrap()[0].lease, grant.lease);
    }

    #[tokio::test]
    async fn no_replay_or_fencing_of_a_check_in_flight_or_an_unsettled_outcome() {
        let dir = tempfile::tempdir().unwrap();
        let (db, g) = local(dir.path()).await;
        let other = SqliteJournal::open(dir.path()).await.unwrap();
        let launch = db.reserve(&provider()).await.unwrap().unwrap();
        let op = launch.lease.operation;
        let replay = other.active().await.unwrap().pop().unwrap();
        assert_eq!(other.begin_integration(&replay).await, Err(Error::Stale));
        let prepared = prepare(&db, &launch, dir.path()).await;
        assert_eq!(other.begin_integration(&launch).await, Err(Error::Stale));
        let checking = check(&prepared);
        assert_eq!(
            other.save_integration(&replay, &prepared, &checking).await,
            Err(Error::Stale)
        );
        let mut substituted = launch.clone();
        substituted.task.objective.push_str(" changed");
        assert_eq!(
            db.save_integration(&substituted, &prepared, &checking)
                .await,
            Err(Error::Stale)
        );
        // Even if the original holder issues two writes, only one wins.
        let (one, two) = tokio::join!(
            db.save_integration(&launch, &prepared, &checking),
            other.save_integration(&launch, &prepared, &checking)
        );
        assert!(matches!(
            (one, two),
            (Ok(()), Err(Error::Stale)) | (Err(Error::Stale), Ok(()))
        ));
        // The second client knows both the public lease and current record.
        // It cannot claim an unacknowledged failure to release a live check.
        let active = other.active().await.unwrap().pop().unwrap();
        let current = other.integration(op).await.unwrap().unwrap();
        let fabricated = Record {
            phase: Phase::Failed,
            ..current.clone()
        };
        assert_eq!(
            other.save_integration(&active, &current, &fabricated).await,
            Err(Error::Stale)
        );
        assert_eq!(
            other.observe(op, Observation::Failed).await,
            Err(ScheduleError::Stale)
        );
        assert_eq!(other.active().await.unwrap()[0].lease, launch.lease);
        other.close().await;
        db.close().await;
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        assert_eq!(db.integration(op).await.unwrap(), Some(checking.clone()));
        assert!(!db.recover_prelaunch(RequestId::new(), op).await.unwrap());
        db.control(RequestId::new(), &view(&db, &g).await, Control::Cancel)
            .await
            .unwrap();
        for outcome in [
            Observation::Succeeded,
            Observation::Failed,
            Observation::Cancelled,
        ] {
            assert_eq!(db.observe(op, outcome).await, Err(ScheduleError::Stale));
        }
        assert!(db.active().await.unwrap()[0].lease.unknown);
        assert_eq!(
            db.save_integration(&launch, &checking, &receipt(&checking))
                .await,
            Err(Error::Stale)
        );
        let failed = Record {
            phase: Phase::Failed,
            ..receipt(&checking)
        };
        db.save_integration(&launch, &checking, &failed)
            .await
            .unwrap();
        assert!(!db.recover_prelaunch(RequestId::new(), op).await.unwrap());
        assert_eq!(db.active().await.unwrap().len(), 1);
        db.observe(op, Observation::Cancelled).await.unwrap();
        assert!(db.active().await.unwrap().is_empty());
        assert_eq!(db.integration(op).await.unwrap(), Some(failed));
    }

    #[tokio::test]
    async fn dependency_revocation_blocks_the_next_command_and_preserves_prior_inputs() {
        let dir = tempfile::tempdir().unwrap();
        let (db, g) = local(dir.path()).await;
        let a = checked(&db, dir.path()).await;
        db.observe(a.operation, Observation::Succeeded)
            .await
            .unwrap();
        let b = checked(&db, dir.path()).await;
        db.observe(b.operation, Observation::Succeeded)
            .await
            .unwrap();
        let c = db.reserve(&provider()).await.unwrap().unwrap();
        let pending = prepare(&db, &c, dir.path()).await;
        assert_eq!(pending.inputs.len(), 2);
        let operations: BTreeSet<_> = pending.inputs.values().copied().collect();
        assert_eq!(operations, [a.operation, b.operation].into());
        assert!(db.inputs_current(g.input.run, &pending).await.unwrap());
        let mut forged = check(&pending);
        forged.inputs.clear();
        assert!(!db.inputs_current(g.input.run, &forged).await.unwrap());
        assert_eq!(
            db.save_integration(&c, &pending, &forged).await,
            Err(Error::Stale)
        );
        let other = SqliteJournal::open(dir.path()).await.unwrap();
        other
            .invalidate_worker(g.input.run, a.operation)
            .await
            .unwrap();
        assert!(!db.inputs_current(g.input.run, &pending).await.unwrap());
        assert_eq!(
            db.save_integration(&c, &pending, &check(&pending)).await,
            Err(Error::Stale)
        );
        assert!(
            db.recover_prelaunch(RequestId::new(), pending.operation)
                .await
                .unwrap()
        );
        assert!(
            view(&db, &g)
                .await
                .tasks
                .iter()
                .all(|t| t.state == TaskState::Failed)
        );
        assert_eq!(
            db.integration(pending.operation).await.unwrap(),
            Some(pending)
        );
        assert_eq!(db.integration(b.operation).await.unwrap(), Some(b));
    }

    #[tokio::test]
    async fn stale_input_during_final_observation_cannot_restore_an_old_pass() {
        let dir = tempfile::tempdir().unwrap();
        let (db, g) = local(dir.path()).await;
        let a = checked(&db, dir.path()).await;
        db.observe(a.operation, Observation::Succeeded)
            .await
            .unwrap();
        let b = checked(&db, dir.path()).await;
        assert!(
            !db.recover_prelaunch(RequestId::new(), b.operation)
                .await
                .unwrap()
        );
        db.invalidate_worker(g.input.run, a.operation)
            .await
            .unwrap();
        assert_eq!(
            db.observe(b.operation, Observation::Succeeded).await,
            Err(ScheduleError::Stale)
        );
        assert_eq!(view(&db, &g).await.tasks[1].state, TaskState::Failed);
        assert!(db.active().await.unwrap().is_empty());
        assert_eq!(db.integration(b.operation).await.unwrap(), Some(b));
    }
}
