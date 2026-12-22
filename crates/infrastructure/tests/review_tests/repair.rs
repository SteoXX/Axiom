//! Exercise overlay projection with an approved plan and synthetic outcomes.
//! The journal and Git path are covered by the review workflow tests.
use super::{scheduler::graph, *};
use axiom_engine::{
    execution,
    ids::OperationId,
    inspection::{Disposition as FindingState, Finding, Kind, Severity},
    quality::ProblemId,
    scheduler::{
        Admission, Blocked, Budget, Control, Error as ScheduleError, Extension, Pending, Provider,
        Requirements, Schedule, TaskState,
    },
};

fn complete(schedule: &mut Schedule) {
    for task in &mut schedule.tasks {
        task.operation.get_or_insert_with(OperationId::new);
        task.state = TaskState::Succeeded;
        task.attempts = 1;
    }
}

fn finding(owner: &Task, detail: &str) -> Finding {
    Finding {
        key: ProblemId::parse(detail).unwrap(),
        blocking_evidence: Default::default(),
        description: format!("{detail} is missing"),
        path: format!("{}/output", owner.id),
        evidence: "+return false".into(),
        impact: "Wrong output".into(),
        severity: Severity::High,
        repository: owner.scopes[0].repository,
        owner: owner.id.clone(),
        sha: "1".repeat(40).try_into().unwrap(),
        criterion: Some(1),
        kind: Kind::Behavior,
        unmet: true,
        disposition: FindingState::Confirmed,
    }
}

fn repair(
    schedule: &Schedule,
    g: &Generation,
    findings: &[Finding],
) -> Result<Extension, ScheduleError> {
    use axiom_engine::inspection::{Candidate, Change, Report};
    let vector = findings
        .iter()
        .map(|f| (f.repository, f.sha.clone()))
        .collect();
    let mut changes = std::collections::BTreeMap::new();
    for f in findings {
        let change = changes.entry(f.repository).or_insert_with(|| Change {
            base: "2".repeat(40).try_into().unwrap(),
            diff: String::new(),
            owners: Default::default(),
            commits: vec![f.sha.clone()],
        });
        change.owners.insert(f.path.clone(), f.owner.clone());
    }
    let report = Report {
        coverage: None,
        vector,
        criteria: vec![],
        findings: vec![],
        resolutions: vec![],
    };
    let candidate = Candidate {
        run: schedule.run,
        sequence: schedule.sequence,
        input: g.input.clone(),
        plan: g.plan().unwrap().clone(),
        vector: report.vector.clone(),
        changes,
        checks: vec![],
        operations: Default::default(),
    };
    let charged = axiom_engine::quality::RepairBudget {
        cycles: 1,
        attempts: findings.iter().map(|f| (f.key.clone(), 1)).collect(),
    };
    Extension::repair(
        schedule,
        g,
        findings,
        axiom_engine::scheduler::RepairEvidence {
            candidate: &candidate,
            report: &report,
            charged: &charged,
        },
    )
}

fn admission(provider: &Provider) -> Admission<'_> {
    Admission {
        provider,
        current_grants: true,
        held: &[],
        budget: Budget {
            global: 0,
            project: 0,
            running_turns: 0,
            running_project_turns: 0,
            global_limit: 5,
            project_limit: 3,
            provider_limit: 5,
            attempts: 2,
            depth: 1,
        },
    }
}

#[tokio::test]
async fn batch_joins_prior_checks_and_rechecks_all_affected_owners_once() {
    let dir = tempfile::tempdir().unwrap();
    let (p, project, req) = setup(dir.path()).await;
    let mut g = graph(&p, &project, &req, &["api", "ui"]).await;
    let original = g.clone();
    let tasks = &original.plan().unwrap().tasks;
    let api = &tasks[0];
    let ui = &tasks[1];
    let port = Requirements {
        resources: ["port:8192".into()].into(),
        ..Default::default()
    };
    let mut s = Schedule::new(&g, [(api.id.clone(), port.clone())].into(), true).unwrap();
    complete(&mut s);
    let initial = Extension::verify(&[api.id.clone(), ui.id.clone()].into()).unwrap();
    initial.enqueue(&mut s, &mut g, Some(dir.path())).unwrap();
    let checks = &g.plan().unwrap().tasks[3..];
    assert!(
        checks
            .iter()
            .all(|t| t.dependencies == [tasks[2].id.clone()] && execution::writer(t).is_none())
    );
    let observations = [
        finding(api, "filter"),
        finding(api, "sort"),
        finding(ui, "label"),
    ];
    let batch = repair(&s, &g, &observations).unwrap();
    assert_eq!(
        batch.enqueue(&mut s, &mut g, Some(dir.path())),
        Err(ScheduleError::Stale)
    );
    complete(&mut s);
    batch.enqueue(&mut s, &mut g, Some(dir.path())).unwrap();
    let derived = &g.plan().unwrap().tasks;
    let repairs = &derived[5..7];
    assert_eq!(derived.len(), 10);
    for fix in repairs {
        assert_eq!(
            fix.dependencies,
            [derived[3].id.clone(), derived[4].id.clone()]
        );
    }
    assert!(repairs[0].objective.contains("filter is missing"));
    assert!(repairs[0].objective.contains("sort is missing"));
    assert_eq!(repairs[0].scopes, api.scopes);
    assert_eq!(repairs[0].checks, api.checks);
    assert_eq!(s.tasks[5].requirements, port);
    assert_eq!(s.tasks[7].requirements, port);
    for (check, owner) in derived[7..].iter().zip(tasks) {
        assert_eq!(s.derived[&check.id], owner.id);
        assert_eq!(
            check.dependencies,
            [repairs[0].id.clone(), repairs[1].id.clone()]
        );
        assert_eq!(check.checks, owner.checks);
        assert_eq!(check.role, Role::Verifier);
        assert!(!check.capabilities.contains(&Capability::Write));
        assert!(execution::writer(check).is_none());
    }
    complete(&mut s);
    let next = repair(&s, &g, &observations[..1]).unwrap();
    next.enqueue(&mut s, &mut g, Some(dir.path())).unwrap();
    assert_eq!(s.tasks.len(), 13);
    assert_eq!(s.derived[&s.tasks[10].id], api.id);
    assert_eq!(
        p.journal.generation(g.input.run).await.unwrap().unwrap(),
        original
    );
}

#[tokio::test]
async fn scope_damage_failed_work_and_forged_owners_cannot_start_a_new_turn() {
    let dir = tempfile::tempdir().unwrap();
    let (p, project, req) = setup(dir.path()).await;
    let mut g = graph(&p, &project, &req, &["api"]).await;
    let mut original = g.clone();
    let owner = &g.plan().unwrap().tasks[0];
    let mut s = Schedule::new(&g, Default::default(), true).unwrap();
    complete(&mut s);
    let approved = s.approved_scopes.clone();
    let mut bad = finding(owner, "filter");
    bad.path = "outside/output".into();
    assert!(matches!(
        repair(&s, &g, &[bad]),
        Err(ScheduleError::Invalid)
    ));
    let batch = repair(&s, &g, &[finding(owner, "filter")]).unwrap();
    batch.enqueue(&mut s, &mut g, Some(dir.path())).unwrap();
    assert_eq!(s.tasks.len(), 2);
    let provider = Provider::local(3);
    let mut pending = Pending::new(s, g, (1, 1), &admission(&provider)).unwrap();
    let fix = pending.grant(&provider).unwrap().unwrap();
    assert!(fix.may_start());
    let mut s = pending.schedule;
    s.observe(
        fix.lease.operation,
        axiom_engine::scheduler::Observation::Failed,
    )
    .unwrap();
    assert_eq!(
        s.control(Control::Retry(fix.task.id), admission(&provider).budget),
        Err(ScheduleError::Limit)
    );
    let mut restored: Schedule = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
    restored.approved_scopes = approved;
    restored.tasks[1].state = TaskState::Queued(None);
    original
        .workspace
        .as_mut()
        .unwrap()
        .plan
        .as_mut()
        .unwrap()
        .tasks[0]
        .scopes[0]
        .read = vec![".".into()];
    batch.project(&mut restored, &mut original).unwrap();
    restored
        .project_queue(&original, &admission(&provider))
        .unwrap();
    assert_eq!(
        restored.tasks[1].state,
        TaskState::Queued(Some(Blocked::InvalidScope))
    );
}

#[tokio::test]
async fn dependent_corrections_retain_transitive_input_edges_even_in_reverse_id_order() {
    let dir = tempfile::tempdir().unwrap();
    let (p, project, req) = setup(dir.path()).await;
    let mut g = graph(&p, &project, &req, &["producer", "middle", "consumer"]).await;
    let tasks = &mut g.workspace.as_mut().unwrap().plan.as_mut().unwrap().tasks;
    tasks[1].dependencies = vec![tasks[0].id.clone()];
    tasks[2].dependencies = vec![tasks[1].id.clone()];
    let items = [finding(&tasks[0], "version"), finding(&tasks[2], "display")];
    let mut s = Schedule::new(&g, Default::default(), true).unwrap();
    complete(&mut s);
    repair(&s, &g, &items)
        .unwrap()
        .enqueue(&mut s, &mut g, Some(dir.path()))
        .unwrap();
    let tasks = &g.plan().unwrap().tasks;
    let consumer = &tasks[4];
    let producer = &tasks[5];
    assert_eq!(s.derived[&consumer.id], items[1].owner);
    assert_eq!(s.derived[&producer.id], items[0].owner);
    assert!(consumer.dependencies.contains(&producer.id));
    let provider = Provider::local(3);
    let mut pending = Pending::new(s, g.clone(), (1, 1), &admission(&provider)).unwrap();
    let first = pending.grant(&provider).unwrap().unwrap();
    assert_eq!(first.task.id, producer.id);
}

#[tokio::test]
async fn tightening_one_owner_replays_only_surviving_corrections_and_their_checks() {
    use axiom_engine::{history::Status, inspection::Candidate, scheduler::Observation};
    let dir = tempfile::tempdir().unwrap();
    let (p, project, req) = setup(dir.path()).await;
    let original = graph(&p, &project, &req, &["api", "ui"]).await;
    let mut g = original.clone();
    let mut s = Schedule::new(&g, Default::default(), true).unwrap();
    let grants = s.approved_scopes.clone();
    let plan = original.plan().unwrap();
    let api = &plan.tasks[0];
    let ui = &plan.tasks[1];
    let findings = [finding(api, "filter"), finding(ui, "label")];
    complete(&mut s);
    let first = repair(&s, &g, &findings[..1]).unwrap();
    first.enqueue(&mut s, &mut g, Some(dir.path())).unwrap();
    complete(&mut s);
    let prior = s.tasks.clone();
    let candidate = Candidate {
        run: s.run,
        sequence: s.sequence,
        input: g.input.clone(),
        plan: plan.clone(),
        vector: Default::default(),
        changes: Default::default(),
        checks: vec![],
        operations: prior
            .iter()
            .map(|t| (t.id.clone(), t.operation.unwrap()))
            .collect(),
    };
    let second = repair(&s, &g, &findings).unwrap();
    second.enqueue(&mut s, &mut g, Some(dir.path())).unwrap();
    let provider = Provider::local(3);
    let a = admission(&provider);
    let mut active = Pending::new(s.clone(), g.clone(), (1, 1), &a).unwrap();
    let started = active.grant(&provider).unwrap().unwrap();
    let mut active = active.schedule;
    let both = [api.id.clone(), ui.id.clone()].into();
    assert!(active.retire_repairs(&g, &candidate, &both).unwrap());
    assert_eq!(
        active.tasks[prior.len()].state,
        TaskState::Active(started.lease)
    );

    s.control(Control::Pause, a.budget).unwrap();
    let ui_fix = s.tasks[prior.len() + 1].id.clone();
    assert!(
        s.retire_repairs(&g, &candidate, &[api.id.clone()].into())
            .unwrap()
    );
    let mut replay: Schedule = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
    replay.approved_scopes = grants;
    let mut restored = original.clone();
    first.project(&mut replay, &mut restored).unwrap();
    second.project(&mut replay, &mut restored).unwrap();
    assert_eq!(replay, s);
    assert_eq!(s.tasks[..prior.len()], prior);
    let additions = &restored.plan().unwrap().tasks[prior.len()..];
    assert_eq!(additions.len(), 3);
    assert_eq!(additions[0].id, ui_fix);
    assert_eq!(s.derived[&additions[1].id], api.id);
    assert_eq!(s.derived[&additions[2].id], plan.tasks[2].id);
    for check in &additions[1..] {
        assert_eq!(check.role, Role::Verifier);
        assert_eq!(check.dependencies, std::slice::from_ref(&ui_fix));
    }
    assert!(!s.retire_repairs(&restored, &candidate, &both).unwrap());
    assert_eq!(s.status(), Status::Failed);
    assert!(!s.has_queued_repair(&restored));

    replay.control(Control::Resume, a.budget).unwrap();
    for task in additions {
        let mut pending = Pending::new(replay, restored.clone(), (1, 1), &a).unwrap();
        let launch = pending.grant(&provider).unwrap().unwrap();
        assert_eq!(launch.task.id, task.id);
        replay = pending.schedule;
        replay
            .observe(launch.lease.operation, Observation::Succeeded)
            .unwrap();
    }
    assert_eq!(replay.status(), Status::Finished);
}
