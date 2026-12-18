use super::*;
use axiom_engine::{
    clarification::Profile,
    profiles::{Change as AgentChange, Role as AgentRole, Slot},
    routing::{Error as RoutingError, Mode, Point, Policy, Reason, Source},
    scheduler::Observation,
};
use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};

async fn open(dir: &Path) -> SqliteConnection {
    SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.join("clarifications.sqlite3")),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn missing_or_corrupt_writer_evidence_preserves_unattributed_reservations() {
    use axiom_engine::analytics::Provider;
    let dir = tempfile::tempdir().unwrap();
    let (planner, project, request) = setup(dir.path()).await;
    let db = &planner.journal;
    let g = scheduler::graph(&planner, &project, &request, &["src"]).await;
    db.enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    let grant = db.reserve(&scheduler::provider()).await.unwrap().unwrap();
    let operation = grant.lease.operation;
    assert!(db.worker_run(operation).await.unwrap().is_none());
    let mut conn = open(dir.path()).await;
    let chosen = serde_json::to_value(Model::TerraHigh).unwrap();
    let original = serde_json::to_value(grant.routing.unwrap()).unwrap();
    let mut changed = original.clone();
    changed["chosen"] = chosen;
    changed["alternatives"][1]["candidate"]["cost_micros"] = serde_json::json!({
        "value":12345,"age_secs":0,"source":"Provider"
    });
    let mut invalid = original.clone();
    invalid["chosen"] = serde_json::json!("untrusted");
    let mut price = original;
    price["alternatives"][0]["candidate"]["cost_micros"] = serde_json::json!({
        "value":12345,"age_secs":0,"source":"Provider"
    });
    sqlx::query("UPDATE route_decisions SET decision=? WHERE operation=?")
        .bind(price.to_string())
        .bind(operation.to_string())
        .execute(&mut conn)
        .await
        .unwrap();
    assert!(
        db.analytics(project.id)
            .await
            .unwrap()
            .totals()
            .providers
            .iter()
            .all(|u| u.estimated_micros.is_none())
    );
    for corruption in [Some(changed), Some(invalid), None] {
        if let Some(value) = corruption {
            sqlx::query("UPDATE route_decisions SET decision=? WHERE operation=?")
                .bind(value.to_string())
                .bind(operation.to_string())
                .execute(&mut conn)
                .await
                .unwrap();
            assert!(db.routes(g.input.run).await.is_err());
        } else {
            sqlx::query("DELETE FROM route_decisions WHERE operation=?")
                .bind(operation.to_string())
                .execute(&mut conn)
                .await
                .unwrap();
        }
        let totals = db.analytics(project.id).await.unwrap().totals();
        assert_eq!(totals.providers.len(), 2);
        let unknown = totals
            .providers
            .iter()
            .find(|u| u.provider == Provider::Unknown)
            .unwrap();
        assert_eq!((unknown.reservations, unknown.confirmed_turns), (1, 0));
        assert_eq!((unknown.model, unknown.estimated_micros), (None, None));
        let known = totals
            .providers
            .iter()
            .find(|u| u.provider == Provider::T3Codex)
            .unwrap();
        assert_eq!((known.reservations, known.confirmed_turns), (1, 1));
        assert_eq!(known.model, Some(Model::SolMedium));
    }
}

#[tokio::test]
async fn stale_policy_rejects_planning_and_custom_route_survives_policy_edits_and_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let old = db.settings(a.id).await.unwrap().effective().unwrap();
    let policy = Policy {
        mode: Mode::Custom,
        order: vec![Model::TerraHigh, Model::SolMedium],
        ..Policy::default()
    };
    let saved = db.save_routing(a.id, policy.clone()).await.unwrap();
    assert_eq!(
        db.save_routing(a.id, policy).await,
        Err(RoutingError::Stale)
    );
    assert_eq!(
        p.request(&a, request.clone(), Model::SolMedium, old).await,
        Err(Error::Stale)
    );
    assert_eq!(p.threads.launches.get(), 0);
    let g = scheduler::graph(&p, &a, &request, &["src"]).await;
    let run = g.input.run;
    let consent = g
        .workspace
        .as_ref()
        .unwrap()
        .settings
        .routing_preview(Slot::Worker, None, false)
        .unwrap();
    assert_eq!(consent.chosen, Some(Model::TerraHigh));
    db.save_routing(
        a.id,
        Policy {
            revision: saved.revision,
            ..Policy::default()
        },
    )
    .await
    .unwrap();
    db.enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    let launch = db.reserve(&scheduler::provider()).await.unwrap().unwrap();
    assert_eq!(launch.worker_profile().unwrap(), Some(Profile::TerraHigh));
    let records = db.routes(run).await.unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].point, Point::Planning(Revision::FIRST));
    assert_eq!(records[0].decision.chosen, Some(Model::SolMedium));
    assert_eq!(records[0].decision.reason, Reason::Explicit);
    assert_eq!(
        records[1].point,
        Point::Worker {
            operation: launch.lease.operation,
            task: launch.task.id.clone(),
            fix: false
        }
    );
    for r in &records {
        assert_eq!(r.decision.replay(), r.decision);
        assert_eq!(r.decision.policy, saved);
        for a in &r.decision.alternatives {
            assert_eq!(a.candidate.cost_micros, None);
            assert_eq!(a.candidate.quota_remaining, None);
            assert_eq!(a.candidate.access, None);
        }
    }
    p.journal.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let held = db.active().await.unwrap().remove(0);
    assert!(!held.may_start());
    assert_eq!(held.routing, launch.routing);
    assert_eq!(held.worker_profile(), launch.worker_profile());
    assert_eq!(db.routes(run).await.unwrap(), records);
    let totals = db.analytics(a.id).await.unwrap().totals();
    let worker = totals
        .providers
        .iter()
        .find(|u| u.model == Some(Model::TerraHigh))
        .unwrap();
    assert_eq!((worker.reservations, worker.confirmed_turns), (1, 0));
    assert!(db.reserve(&scheduler::provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn unsupported_preference_requires_both_fallback_and_project_opt_in() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let mut def = AgentRole::Developer.definition();
    def.preferred = Some(Model::SolHigh);
    def.fallback = Some(Model::TerraHigh);
    let c = db
        .change_profiles(a.id, 0, AgentChange::Create(AgentRole::Developer, def))
        .await
        .unwrap();
    db.change_profiles(
        a.id,
        1,
        AgentChange::Select(Slot::Worker, c.profiles.last().unwrap().id),
    )
    .await
    .unwrap();
    let first = scheduler::graph(&p, &a, &request, &["src"]).await;
    db.enqueue(RequestId::new(), &first, Default::default(), false)
        .await
        .unwrap();
    assert!(db.reserve(&scheduler::provider()).await.unwrap().is_none());
    db.save_routing(
        a.id,
        Policy {
            allow_fallback: true,
            ..Policy::default()
        },
    )
    .await
    .unwrap();
    let second = scheduler::graph(&p, &a, &request, &["b"]).await;
    db.enqueue(RequestId::new(), &second, Default::default(), false)
        .await
        .unwrap();
    let grant = db.reserve(&scheduler::provider()).await.unwrap().unwrap();
    assert_eq!(grant.generation.input.run, second.input.run);
    assert_eq!(grant.worker_profile().unwrap(), Some(Profile::TerraHigh));
    let decision = grant.routing.unwrap();
    assert_eq!(decision.reason, Reason::Fallback);
    assert_eq!(
        decision
            .alternatives
            .iter()
            .find(|a| a.model == Model::SolHigh)
            .unwrap()
            .reason,
        Reason::Unsupported
    );
    assert_eq!(db.routes(first.input.run).await.unwrap().len(), 1);
}

#[tokio::test]
async fn preceding_schema_preserves_an_active_v19_route_without_inventing_decisions() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let g = scheduler::graph(&p, &a, &request, &["src"]).await;
    let run = g.input.run;
    p.journal
        .enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    let grant = p
        .journal
        .reserve(&scheduler::provider())
        .await
        .unwrap()
        .unwrap();
    p.journal.close().await;
    let mut conn = open(dir.path()).await;
    sqlx::raw_sql(
        "DROP TABLE route_outcomes; DROP TABLE route_decisions; DROP TABLE routing_policies;
        UPDATE runs SET settings=json_remove(settings,'$.routing');
        UPDATE planning SET state=json_remove(state,'$.workspace.settings.routing');
        PRAGMA user_version=19;",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    conn.close().await.unwrap();
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let old = db.active().await.unwrap().remove(0);
    assert!(!old.may_start());
    assert_eq!(old.lease, grant.lease);
    assert!(old.routing.is_none());
    assert_eq!(old.worker_profile().unwrap(), Some(Profile::LocalCodex));
    assert!(db.routes(run).await.unwrap().is_empty());
    assert_eq!(db.routing(a.id).await.unwrap(), Policy::default());
}

#[tokio::test]
async fn measured_history_is_comparable_per_project_and_frozen_before_dispatch() {
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let db = &p.journal;
    let mut conn = open(dir.path()).await;
    for preferred in [Model::SolMedium, Model::TerraHigh] {
        let policy = db.routing(a.id).await.unwrap();
        db.save_routing(
            a.id,
            Policy {
                mode: Mode::Custom,
                order: vec![
                    preferred,
                    if preferred == Model::SolMedium {
                        Model::TerraHigh
                    } else {
                        Model::SolMedium
                    },
                ],
                ..policy
            },
        )
        .await
        .unwrap();
        for _ in 0..3 {
            let g = scheduler::graph(&p, &a, &request, &["src"]).await;
            db.enqueue(RequestId::new(), &g, Default::default(), false)
                .await
                .unwrap();
            let grant = db.reserve(&scheduler::provider()).await.unwrap().unwrap();
            let op = grant.lease.operation;
            let evidence = serde_json::json!({"profile":preferred,"binding":{"thread":"fixture","status":"Completed"}});
            sqlx::query("INSERT INTO worker_steps(operation,revision,state) VALUES(?,1,?)")
                .bind(op.to_string())
                .bind(evidence.to_string())
                .execute(&mut conn)
                .await
                .unwrap();
            db.observe(
                op,
                if preferred == Model::TerraHigh {
                    Observation::Succeeded
                } else {
                    Observation::Failed
                },
            )
            .await
            .unwrap();
        }
    }
    let policy = db.routing(a.id).await.unwrap();
    db.save_routing(
        a.id,
        Policy {
            mode: Mode::MaximumQuality,
            ..policy
        },
    )
    .await
    .unwrap();
    let g = scheduler::graph(&p, &a, &request, &["fresh"]).await;
    let settings = &g.workspace.as_ref().unwrap().settings;
    let choice = settings.routing_preview(Slot::Worker, None, false).unwrap();
    assert_eq!(choice.chosen, Some(Model::TerraHigh));
    assert_eq!(
        choice.alternatives[1]
            .candidate
            .success_per_mille
            .unwrap()
            .source,
        Source::History
    );
    assert_eq!(
        settings
            .routing_preview(Slot::Worker, None, true)
            .unwrap()
            .chosen,
        Some(Model::SolMedium)
    );
    sqlx::query("DELETE FROM route_outcomes")
        .execute(&mut conn)
        .await
        .unwrap();
    db.enqueue(RequestId::new(), &g, Default::default(), false)
        .await
        .unwrap();
    let grant = db.reserve(&scheduler::provider()).await.unwrap().unwrap();
    assert_eq!(grant.worker_profile().unwrap(), Some(Profile::TerraHigh));
}

#[tokio::test]
async fn missing_or_corrupt_decision_keeps_its_lease_without_freezing_other_projects() {
    for missing in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let (p, a, request) = setup(dir.path()).await;
        let db = &p.journal;
        let b = scheduler::project(dir.path(), db, "Other").await;
        let first = scheduler::graph(&p, &a, &request, &["src"]).await;
        let second = scheduler::graph(&p, &b, &request, &["other"]).await;
        db.enqueue(RequestId::new(), &first, Default::default(), false)
            .await
            .unwrap();
        let grant = db.reserve(&scheduler::provider()).await.unwrap().unwrap();
        let mut conn = open(dir.path()).await;
        let tamper = if missing {
            "DELETE FROM route_decisions WHERE operation=?"
        } else {
            "UPDATE route_decisions SET decision=json_set(decision,'$.chosen','invalid') WHERE operation=?"
        };
        sqlx::query(tamper)
            .bind(grant.lease.operation.to_string())
            .execute(&mut conn)
            .await
            .unwrap();
        db.enqueue(RequestId::new(), &second, Default::default(), false)
            .await
            .unwrap();
        p.journal.close().await;
        let db = SqliteJournal::open(dir.path()).await.unwrap();
        let held = db.active().await.unwrap().remove(0);
        assert!(!held.evidence_valid());
        assert!(held.worker_profile().is_err());
        assert!(!held.may_start());
        let next = db.reserve(&scheduler::provider()).await.unwrap().unwrap();
        assert_eq!(next.task.project, b.id);
        assert_eq!(db.active().await.unwrap().len(), 2);
    }
}

#[tokio::test]
async fn automatic_distinguishes_joins_and_replays_time_without_relying_on_a_live_clock() {
    use axiom_engine::routing::{History, Scoring};
    let dir = tempfile::tempdir().unwrap();
    let (p, a, request) = setup(dir.path()).await;
    let g = scheduler::graph(&p, &a, &request, &["src"]).await;
    let mut settings = g.workspace.as_ref().unwrap().settings.clone();
    for (model, time, quality) in [(Model::SolMedium, 10, 700), (Model::TerraHigh, 20, 900)] {
        settings.routing_history.push(History {
            slot: Slot::Worker,
            repair: false,
            model,
            samples: 3,
            latency_ms: time,
            success_per_mille: quality,
            observed_at: 20,
        });
    }
    let choice = settings.routing_preview(Slot::Worker, None, false).unwrap();
    let simple = choice.clone().for_task(&task(&g, "src", &[]));
    assert_eq!(simple.request.scoring, Scoring::Standard);
    assert_eq!(simple.chosen, Some(Model::SolMedium));
    let mut legacy = choice.clone();
    legacy.request.scoring = Scoring::Legacy;
    let legacy = legacy.replay();
    assert_eq!(legacy.chosen, Some(Model::TerraHigh));
    let mut original = serde_json::to_value(&legacy).unwrap();
    original["request"]
        .as_object_mut()
        .unwrap()
        .remove("scoring");
    let restored: axiom_engine::routing::Decision = serde_json::from_value(original).unwrap();
    assert_eq!(restored.replay(), legacy);
    let join = choice.for_task(&task(&g, "src", &["one", "two"]));
    assert_eq!(join.request.scoring, Scoring::Integration);
    assert_eq!(join.chosen, Some(Model::TerraHigh));
    for (now, age) in [(Some(65), Some(45)), (Some(19), None), (None, None)] {
        let at = join.clone().dated(&settings.routing_history, now);
        assert_eq!(at.replay(), at);
        assert_eq!(
            at.alternatives[1].candidate.latency_ms.unwrap().age_secs,
            age
        );
    }
}
