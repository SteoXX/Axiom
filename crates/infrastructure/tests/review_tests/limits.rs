//! Admission compares inherited preferences before applying other limits.
use super::{
    Layer, RequestId,
    scheduler::{graph, project, provider, set, view},
    setup,
};
use axiom_engine::{
    scheduler::{Blocked, Observation, TaskState},
    settings::Limit::{GlobalAgents, ProjectAgents},
};

#[tokio::test]
async fn project_tightening_is_visible_even_when_the_ordinary_global_limit_is_lower() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    set(db, a.id, Layer::Project, &[(GlobalAgents, 1)]).await;
    set(db, a.id, Layer::NextRun, &[(GlobalAgents, 5)]).await;
    let g = graph(&p, &a, &request, &["one", "two", "three"]).await;
    db.enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    let mut running = Vec::new();
    for _ in 0..2 {
        let grant = db.reserve(&provider()).await.unwrap().unwrap();
        db.observe(grant.lease.operation, Observation::Running)
            .await
            .unwrap();
        running.push(grant.lease.operation);
    }
    // Ordinary effective project limits both display 1. The underlying
    // change from 3 to 2 still constrains this run's five-slot global budget.
    set(db, a.id, Layer::Project, &[(ProjectAgents, 2)]).await;
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(db.active().await.unwrap().len(), 2);
    assert_eq!(
        view(db, &g).await.tasks[2].state,
        TaskState::Queued(Some(Blocked::Project))
    );
    db.observe(running[0], Observation::Succeeded)
        .await
        .unwrap();
    let third = db.reserve(&provider()).await.unwrap().unwrap();
    assert_eq!(third.task.id.to_string(), "three");
    assert_eq!(db.active().await.unwrap().len(), 2);
}

#[tokio::test]
async fn equal_numeric_preference_and_other_projects_preserve_the_frozen_override() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let b = project(dir.path(), db, "Other").await;
    set(db, a.id, Layer::User, &[(ProjectAgents, 2)]).await;
    set(db, a.id, Layer::Project, &[(GlobalAgents, 1)]).await;
    set(
        db,
        a.id,
        Layer::NextRun,
        &[(GlobalAgents, 5), (ProjectAgents, 4)],
    )
    .await;
    let g = graph(&p, &a, &request, &["one", "two", "three", "four"]).await;
    db.enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    set(db, a.id, Layer::Project, &[(ProjectAgents, 2)]).await;
    set(db, b.id, Layer::Project, &[(ProjectAgents, 1)]).await;
    set(db, a.id, Layer::NextRun, &[(ProjectAgents, 1)]).await;
    for _ in 0..4 {
        assert!(db.reserve(&provider()).await.unwrap().is_some());
    }
    assert_eq!(db.active().await.unwrap().len(), 4);
}

#[tokio::test]
async fn global_preference_user_cap_and_hard_ceilings_each_bind_future_admissions() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let b = project(dir.path(), db, "Other").await;
    set(db, a.id, Layer::Project, &[(GlobalAgents, 4)]).await;
    set(db, a.id, Layer::NextRun, &[(GlobalAgents, 5)]).await;
    let g = graph(&p, &a, &request, &["one", "two", "three"]).await;
    db.enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    for _ in 0..2 {
        assert!(db.reserve(&provider()).await.unwrap().is_some());
    }
    set(db, a.id, Layer::Project, &[(GlobalAgents, 2)]).await;
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(
        view(db, &g).await.tasks[2].state,
        TaskState::Queued(Some(Blocked::Global))
    );
    set(db, a.id, Layer::Project, &[(GlobalAgents, 4)]).await;
    set(db, b.id, Layer::User, &[(GlobalAgents, 1)]).await;
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    set(db, b.id, Layer::User, &[(GlobalAgents, 5)]).await;
    set(db, b.id, Layer::Ceilings, &[(ProjectAgents, 1)]).await;
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(
        view(db, &g).await.tasks[2].state,
        TaskState::Queued(Some(Blocked::Project))
    );
    set(
        db,
        b.id,
        Layer::Ceilings,
        &[(GlobalAgents, 1), (ProjectAgents, 5)],
    )
    .await;
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(db.active().await.unwrap().len(), 2);
    set(db, b.id, Layer::Ceilings, &[(GlobalAgents, 5)]).await;
    assert!(db.reserve(&provider()).await.unwrap().is_some());
}
