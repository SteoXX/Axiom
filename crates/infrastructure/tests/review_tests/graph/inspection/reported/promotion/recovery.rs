//! Script only the three edits and reviewer answer. The scheduler, journal,
//! repository, checks, ownership and delivery preview are the production path.
use super::*;
use axiom_engine::analytics::Input;
use axiom_infrastructure::verification::{Block, Failure, Recovery, ResultKind, Stage as StepName};

const PARTIAL: &str =
    "def fee(total, member=False, pickup=False):\n    return 0 if pickup or total >= 50 else 5\n";
const COMPLETE: &str = "def fee(total, member=False, pickup=False):\n    return 0 if member or total >= 50 or pickup else 5\n";

struct Trial {
    db: SqliteJournal,
    owner: SqliteJournal,
    g: Generation,
    root: PathBuf,
}

mod context_measure;

impl Trial {
    async fn start(path: &Path, extended: bool, cycles: u16) -> Self {
        Self::configured(path, extended, cycles, None).await
    }

    async fn configured(path: &Path, extended: bool, cycles: u16, budget: Option<u16>) -> Self {
        let (db, mut probe) = shipping(path).await;
        if let Some(budget) = budget {
            use axiom_engine::profiles::{Change as AgentChange, Role, Slot};
            let mut definition = Role::Developer.definition();
            definition.budget = budget;
            definition.name = "Limited repair".into();
            let c = db
                .change_profiles(
                    probe.project,
                    0,
                    AgentChange::Create(Role::Developer, definition),
                )
                .await
                .unwrap();
            db.change_profiles(
                probe.project,
                1,
                AgentChange::Select(Slot::Worker, c.profiles.last().unwrap().id),
            )
            .await
            .unwrap();
        }
        let mut reg = probe.repository.registration.clone();
        let python = if cfg!(windows) { "python" } else { "python3" };
        reg.checks[3] = format!("{python} -B checks.py pickup");
        probe.repository = db
            .change_catalog(3, Change::Update(probe.project, probe.repository.id, reg))
            .await
            .unwrap()
            .projects
            .remove(0)
            .repositories
            .remove(0);
        let mut settings = Overrides::default();
        settings.limits.insert(Limit::RepairCycles, cycles);
        db.save_settings(probe.project, 0, Layer::Project, settings)
            .await
            .unwrap();
        let mut selected = vec![];
        for i in [0, 1, 3] {
            selected.push(scan(&db, path, &probe, i).await.operation);
        }
        let command = RequestId::new();
        let submit = db.clone().with_input(
            command,
            if extended {
                Input::PromoteRecovering
            } else {
                Input::Promote
            },
            false,
        );
        let mut stale = db
            .settings(probe.project)
            .await
            .unwrap()
            .effective()
            .unwrap();
        stale.revision += 1;
        assert_eq!(
            submit
                .promote_at(&request(&probe, &selected, true), Some(&stale))
                .await,
            Err(DefectError::Stale)
        );
        let g = submit
            .promote(&request(&probe, &selected, true))
            .await
            .unwrap();
        let owner = if extended {
            submit.with_feature_automation(g.input.run, command)
        } else {
            submit
        };
        owner
            .enqueue_local(command, &g, Default::default(), false)
            .await
            .unwrap();
        Self {
            db,
            owner,
            g,
            root: axiom_infrastructure::worktree_root(path).await.unwrap(),
        }
    }

    async fn revision(&self, value: &str, expected: Option<Failure>) -> (Run, Recovery) {
        let run = self.g.input.run;
        let before = self.db.verification(run).await.unwrap().unwrap();
        let writer = self.db.reserve(&provider()).await.unwrap().unwrap();
        assert_eq!(writer.task.scopes, self.g.plan().unwrap().tasks[0].scopes);
        let mut threads = Threads::new(Some(FILE), None);
        threads.value = value;
        assert_eq!(
            drive(&self.db, &writer, &threads, Step::Start(&self.root)).await,
            Ok(Observation::Running)
        );
        let result = finish(&self.db, &writer, &threads).await;
        if let Some(prior) = before.sha {
            assert_eq!(result.base, prior.as_str());
            let prompt = result.implementation.as_ref().unwrap().request.prompt();
            assert!(prompt.contains(prior.as_str()) && prompt.contains("Preserve pass"));
            for key in ["shipping.threshold", "shipping.premium", "shipping.pickup"] {
                assert!(prompt.contains(key));
            }
        }
        let check = self.db.reserve(&provider()).await.unwrap().unwrap();
        assert_eq!(check.task.checks, self.g.plan().unwrap().tasks[1].checks);
        let verifier = Threads::new(None, None);
        assert_eq!(
            drive(&self.db, &check, &verifier, Step::Start(&self.root)).await,
            Ok(if expected.is_some() {
                Observation::Failed
            } else {
                Observation::Succeeded
            })
        );
        assert_eq!(verifier.starts.get(), 0);
        let status = self.db.verification(run).await.unwrap().unwrap();
        assert_eq!(status.sha.as_ref().unwrap().as_str(), candidate(&result));
        assert_eq!(status.failure, expected, "{status:?}");
        assert_eq!(status.checks.len(), 5);
        assert!(
            status
                .checks
                .iter()
                .all(|c| c.result != ResultKind::Unverified)
        );
        (result, status)
    }

    async fn correct(&self, r: &Recovery) -> Result<bool, feature::Error> {
        self.owner
            .correct_verification(r.receipt().unwrap(), false)
            .await
    }
}

#[tokio::test]
async fn three_defects_retain_history_through_regression_and_independent_review() {
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), true, 3).await;
    let run = t.g.input.run;
    let (a, one) = t.revision(PARTIAL, Some(Failure::Functional)).await;
    assert!(!one.can_retry && !one.can_authorize);
    assert!(t.db.delivery_candidates(run).await.is_err());
    let (first, duplicate) = tokio::join!(t.correct(&one), t.correct(&one));
    assert_ne!(
        first == Ok(true),
        duplicate == Ok(true),
        "{first:?}, {duplicate:?}"
    );
    assert_eq!(t.db.repair_budget(run).await.unwrap().cycles, 1);
    let (b, two) = t.revision(FIX, Some(Failure::Regression)).await;
    assert_eq!(candidate(&a), b.base);
    assert!(t.correct(&one).await.is_err());
    assert_eq!(t.correct(&two).await, Ok(true));
    let (c, three) = t.revision(COMPLETE, None).await;
    assert_eq!(candidate(&b), c.base);
    assert!(three.checks.iter().all(|c| c.result == ResultKind::Passed));
    assert!(t.db.review(run).await.unwrap().is_none());
    let reviewer = ShippingReview(Reviewer::reporting("clean"));
    t.owner.start_review(run, &reviewer).await.unwrap().unwrap();
    let result = t.owner.inspect_review(run, &reviewer).await.unwrap();
    assert!(result.clear());
    context_measure::compare([&a, &b, &c], &result);
    assert_eq!(reviewer.0.starts.get(), 1);
    assert_eq!(
        result.candidate().vector.values().next().unwrap().as_str(),
        candidate(&c)
    );
    t.owner.finish_automation().await.unwrap();
    assert_eq!(
        t.db.verification(run).await.unwrap().unwrap().stage,
        StepName::Ready
    );
    let releases = t.db.delivery_candidates(run).await.unwrap();
    assert_eq!(releases.len(), 1);
    assert!(releases[0].block.is_none(), "{:?}", releases[0].block);
    let budget = t.db.repair_budget(run).await.unwrap();
    assert_eq!(budget.cycles, 2);
    assert_eq!(budget.attempts.len(), 2);
    let report = t.db.analytics(t.g.input.project).await.unwrap();
    let stats = report.totals();
    let inputs = report.runs[0].inputs.unwrap();
    use axiom_engine::analytics::Role;
    let starts = &report.runs[0].starts;
    assert_eq!(starts.len(), 4);
    assert_eq!(starts.iter().filter(|s| s.role == Role::Repair).count(), 3);
    assert_eq!(starts.iter().filter(|s| s.role == Role::Review).count(), 1);
    assert!(
        starts
            .iter()
            .all(|s| s.prepared_prompt_bytes.is_some() && s.binding.is_some())
    );
    assert_eq!(
        (
            inputs.operator_actions,
            inputs.interventions,
            inputs.automatic_correction_batches
        ),
        (1, 0, 2)
    );
    assert_eq!(
        (
            stats.checks_passed,
            stats.checks_failed,
            stats.fixes,
            stats.retries
        ),
        (16, 2, 2, 0)
    );
    assert!(t.db.reserve(&provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn one_shot_needs_one_contextual_grant_and_revocation_fences_the_queue() {
    use axiom_engine::scheduler::Control;
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), false, 3).await;
    let (_, s) = t.revision(PARTIAL, Some(Failure::Functional)).await;
    assert!(s.can_authorize && !s.can_retry && s.needs_decision());
    assert_eq!(
        t.db.verification_inbox(Some(s.project)).await.unwrap(),
        vec![s.clone()]
    );
    assert!(t.correct(&s).await.is_err());
    let schedule = t.db.schedule(s.run, &provider()).await.unwrap().unwrap();
    assert!(
        t.db.control(
            RequestId::new(),
            &schedule,
            Control::Retry(s.task.clone().unwrap())
        )
        .await
        .is_err()
    );
    assert!(t.db.reserve(&provider()).await.unwrap().is_none());
    let cmd = RequestId::new();
    let owner =
        t.db.clone()
            .with_input(cmd, Input::RecoverVerification, false)
            .with_feature_automation(s.run, cmd);
    let submit = || owner.correct_verification(s.receipt().unwrap(), true);
    assert_eq!(submit().await, Ok(true));
    assert!(submit().await.is_err());
    let inputs = t.db.analytics(s.project).await.unwrap().runs[0]
        .inputs
        .unwrap();
    assert_eq!(
        (
            inputs.operator_actions,
            inputs.interventions,
            inputs.automatic_correction_batches
        ),
        (2, 1, 1)
    );
    t.db.revoke_automation(s.run).await.unwrap();
    let paused = t.db.schedule(s.run, &provider()).await.unwrap().unwrap();
    assert!(
        t.db.control(RequestId::new(), &paused, Control::Resume)
            .await
            .is_err()
    );
    assert_eq!(
        t.db.verification(s.run).await.unwrap().unwrap().blocked,
        Some(Block::Revoked)
    );
    assert!(t.db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(t.db.repair_budget(s.run).await.unwrap().cycles, 1);
}

#[tokio::test]
async fn wider_check_owns_its_problem_and_cycles_never_reset() {
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), true, 1).await;
    let (_, s) = t
        .revision(
            &COMPLETE.replace("else 5", "else 4"),
            Some(Failure::Functional),
        )
        .await;
    let failed = s
        .checks
        .iter()
        .find(|c| matches!(c.result, ResultKind::Failed(_)))
        .unwrap();
    assert!(failed.criterion.is_none() && failed.command.ends_with(" standard"));
    assert_eq!(t.correct(&s).await, Ok(true));
    let (_, s) = t.revision(PARTIAL, Some(Failure::Regression)).await;
    assert_eq!(s.blocked, Some(Block::Budget));
    assert_eq!(t.correct(&s).await, Ok(false));
    t.owner.finish_automation().await.unwrap();
    let after = t.db.verification(s.run).await.unwrap().unwrap();
    assert_eq!(after.stage, StepName::Exhausted);
    assert_eq!(after.cycles, 1);
    assert!(!after.needs_decision());
    assert!(t.db.reserve(&provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn unchanged_problem_hits_attempt_cap_even_with_cycles_left() {
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), true, 3).await;
    for n in 0..=2 {
        let (_, s) = t
            .revision(
                &format!("{PARTIAL}# attempt {n}\n"),
                Some(Failure::Functional),
            )
            .await;
        assert_eq!((s.attempts, s.cycles), (n, n));
        let failures: Vec<_> = s.checks.iter().filter(|c| c.attempts.is_some()).collect();
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].attempts, Some(n));
        let evidence = failures[0].evidence.as_ref().unwrap();
        assert!(evidence.exit.is_some() && evidence.output.contains("shipping.premium"));
        assert_eq!(t.correct(&s).await, Ok(n < 2));
        if n == 2 {
            assert_eq!(s.stage, StepName::Exhausted);
            assert_eq!(t.db.repair_budget(s.run).await.unwrap().attempts.len(), 1);
        }
    }
    assert!(t.db.reserve(&provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn stale_revision_and_expired_owner_never_start_a_writer() {
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), false, 3).await;
    let (a, s) = t.revision(PARTIAL, Some(Failure::Functional)).await;
    fs::write(a.path.join(FILE), COMPLETE).unwrap();
    git(&a.path, &["add", FILE]);
    git(&a.path, &["commit", "-m", "unexpected revision"]);
    let cmd = RequestId::new();
    let owner = t.db.clone().with_feature_automation(s.run, cmd);
    assert!(
        owner
            .correct_verification(s.receipt().unwrap(), true)
            .await
            .is_err()
    );
    assert_eq!(
        t.db.verification(s.run).await.unwrap().unwrap().blocked,
        Some(Block::Stale)
    );
    assert_eq!(t.db.repair_budget(s.run).await.unwrap().cycles, 0);
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), true, 3).await;
    let (_, s) = t.revision(PARTIAL, Some(Failure::Functional)).await;
    assert_eq!(t.correct(&s).await, Ok(true));
    let reopened = SqliteJournal::open(dir.path()).await.unwrap();
    reopened.expire_automation().await.unwrap();
    assert!(reopened.reserve(&provider()).await.unwrap().is_none());
    assert!(t.correct(&s).await.is_err());
    assert_eq!(reopened.repair_budget(s.run).await.unwrap().cycles, 1);
}

#[tokio::test]
async fn insufficient_profile_budget_stops_before_charging_a_cycle() {
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::configured(dir.path(), true, 3, Some(1)).await;
    let (_, s) = t.revision(PARTIAL, Some(Failure::Functional)).await;
    assert_eq!(
        (s.stage, s.blocked),
        (StepName::Exhausted, Some(Block::ProfileBudget))
    );
    assert!(t.correct(&s).await.is_err());
    assert_eq!(t.db.repair_budget(s.run).await.unwrap().cycles, 0);
    assert!(t.db.reserve(&provider()).await.unwrap().is_none());
}
#[tokio::test]
async fn transient_control_can_be_rechecked_but_only_determinate_code_failures_can_launch() {
    use axiom_engine::scheduler::Control;
    for (body, failure) in [
        ("raise SystemExit(75)", Failure::Transient),
        ("raise SystemExit(127)", Failure::Environment),
        (
            "print('AXIOM_JOURNEY {}'); raise SystemExit(1)",
            Failure::Inconclusive,
        ),
        ("raise SystemExit(2)", Failure::Uncertain),
        (
            "print('error[E0308]: mismatched types'); raise SystemExit(1)",
            Failure::Build,
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let t = Trial::start(dir.path(), false, 3).await;
        let edits = COMPLETE.replace(
            "    return",
            &format!("    if total == 49: {body}\n    return"),
        );
        let (_, v) = t.revision(&edits, Some(failure)).await;
        assert_eq!(v.can_retry, failure == Failure::Transient);
        assert_eq!(v.can_authorize, failure == Failure::Build);
        let s = t.db.schedule(v.run, &provider()).await.unwrap().unwrap();
        let retry =
            t.db.control(RequestId::new(), &s, Control::Retry(v.task.unwrap()))
                .await;
        assert_eq!(retry.is_ok(), v.can_retry);
        assert_eq!(t.db.repair_budget(v.run).await.unwrap().cycles, 0);
        if v.can_retry {
            let check = t.db.reserve(&provider()).await.unwrap().unwrap();
            assert!(axiom_engine::execution::writer(&check.task).is_none());
        } else {
            assert!(t.db.reserve(&provider()).await.unwrap().is_none());
        }
    }
}

#[tokio::test]
async fn oversized_corrective_context_fails_before_queue_or_charge() {
    use axiom_engine::scheduler::{Error as ScheduleError, Extension};
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), true, 3).await;
    let (_, v) = t.revision(PARTIAL, Some(Failure::Functional)).await;
    let mut s = t.db.schedule(v.run, &provider()).await.unwrap().unwrap();
    let mut g = t.g.clone();
    let e = Extension::recover(&s, &g, v.operation.unwrap(), "x".repeat(8192)).unwrap();
    assert_eq!(
        e.enqueue(&mut s, &mut g, Some(&t.root)),
        Err(ScheduleError::RepairTooLarge)
    );
    assert!(t.db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(t.db.repair_budget(v.run).await.unwrap().cycles, 0);
    assert_eq!(t.db.verification(v.run).await.unwrap().unwrap(), v);
}

#[tokio::test]
async fn lost_integrated_receipt_after_a_correction_is_never_replayed() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), true, 3).await;
    let (_, v) = t.revision(PARTIAL, Some(Failure::Functional)).await;
    assert_eq!(t.correct(&v).await, Ok(true));
    let writer = t.db.reserve(&provider()).await.unwrap().unwrap();
    let mut threads = Threads::new(Some(FILE), None);
    threads.value = COMPLETE;
    assert_eq!(
        drive(&t.db, &writer, &threads, Step::Start(&t.root)).await,
        Ok(Observation::Running)
    );
    finish(&t.db, &writer, &threads).await;
    let check = t.db.reserve(&provider()).await.unwrap().unwrap();
    let op = check.lease.operation;
    let mut conn = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::query(
        "CREATE TRIGGER lose_receipt BEFORE INSERT ON integration_steps
        WHEN EXISTS (SELECT 1 FROM current_integrations WHERE operation=NEW.operation
            AND json_extract(state,'$.phase')='Checking')
        BEGIN SELECT RAISE(FAIL,'lost check receipt'); END",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    let verifier = Threads::new(None, None);
    assert_eq!(
        drive(&t.db, &check, &verifier, Step::Start(&t.root)).await,
        Err(feature::Error::Storage)
    );
    let pending = t.db.integration(op).await.unwrap().unwrap();
    assert_eq!(pending.phase, Phase::Checking);
    sqlx::query("DROP TRIGGER lose_receipt")
        .execute(&mut conn)
        .await
        .unwrap();
    conn.close().await.unwrap();
    t.db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    db.expire_automation().await.unwrap();
    let held = db.active().await.unwrap().pop().unwrap();
    assert_eq!(held.lease.operation, op);
    assert_eq!(
        drive(&db, &held, &verifier, Step::Recover).await,
        Ok(Observation::Unknown)
    );
    assert_eq!(db.integration(op).await.unwrap(), Some(pending));
    let after = db.verification(v.run).await.unwrap().unwrap();
    assert_eq!(after.failure, Some(Failure::Uncertain));
    let premium = after
        .checks
        .iter()
        .find(|c| c.command.ends_with(" premium"))
        .unwrap();
    assert_eq!(premium.result, ResultKind::Unverified);
    assert_eq!(premium.attempts, Some(1));
    assert_eq!(after.cycles, 1);
    assert!(!after.can_authorize && !after.can_retry);
    assert_eq!(verifier.starts.get(), 0);
    assert!(db.reserve(&provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn schema_27_one_shot_is_readable_without_new_authority() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), false, 3).await;
    let (_, v) = t.revision(PARTIAL, Some(Failure::Functional)).await;
    t.db.close().await;
    let mut conn = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::raw_sql("DROP TABLE verification_grants;
    UPDATE planning SET state=json_remove(state,'$.workspace.plan.repair_criteria_version','$.workspace.plan.repair_criteria');
    UPDATE integration_steps SET state=json_remove(state,'$.suite.verdicts');
    UPDATE worker_steps SET state=json_remove(state,'$.implementation.request.repair_defects');
    PRAGMA user_version=27;").execute(&mut conn).await.unwrap();
    conn.close().await.unwrap();
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert!(db.automation(v.run).await.unwrap().is_none());
    let after = db.verification(v.run).await.unwrap().unwrap();
    assert_eq!(after.sha, v.sha);
    assert!(after.can_authorize && !after.can_retry);
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(db.repair_budget(v.run).await.unwrap().cycles, 0);
}

#[tokio::test]
async fn revoking_after_the_writer_fences_the_unstarted_verifier() {
    use axiom_engine::scheduler::Control;
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), true, 3).await;
    let (_, v) = t.revision(PARTIAL, Some(Failure::Functional)).await;
    assert_eq!(t.correct(&v).await, Ok(true));
    let writer = t.db.reserve(&provider()).await.unwrap().unwrap();
    let mut threads = Threads::new(Some(FILE), None);
    threads.value = COMPLETE;
    assert_eq!(
        drive(&t.db, &writer, &threads, Step::Start(&t.root)).await,
        Ok(Observation::Running)
    );
    finish(&t.db, &writer, &threads).await;
    t.db.revoke_automation(v.run).await.unwrap();
    let paused = t.db.schedule(v.run, &provider()).await.unwrap().unwrap();
    assert!(
        t.db.control(RequestId::new(), &paused, Control::Resume)
            .await
            .is_err()
    );
    assert!(t.db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(t.db.repair_budget(v.run).await.unwrap().cycles, 1);
}

#[tokio::test]
async fn explicit_transient_recheck_after_correction_never_restarts_a_writer() {
    use axiom_engine::scheduler::Control;
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), true, 3).await;
    let (_, v) = t.revision(PARTIAL, Some(Failure::Functional)).await;
    assert_eq!(t.correct(&v).await, Ok(true));
    let edited = COMPLETE.replace(
        "    return",
        "    if total == 49: raise SystemExit(75)\n    return",
    );
    let (_, v) = t.revision(&edited, Some(Failure::Transient)).await;
    t.owner.finish_automation().await.unwrap();
    assert!(t.db.verification(v.run).await.unwrap().unwrap().can_retry);
    let s = t.db.schedule(v.run, &provider()).await.unwrap().unwrap();
    t.db.control(RequestId::new(), &s, Control::Retry(v.task.unwrap()))
        .await
        .unwrap();
    let check = t.db.reserve(&provider()).await.unwrap().unwrap();
    assert!(axiom_engine::execution::writer(&check.task).is_none());
    let verifier = Threads::new(None, None);
    assert_eq!(
        drive(&t.db, &check, &verifier, Step::Start(&t.root)).await,
        Ok(Observation::Failed)
    );
    let after = t.db.verification(v.run).await.unwrap().unwrap();
    assert_eq!(
        (after.can_retry, after.attempts, after.cycles),
        (false, 2, 1)
    );
    assert_eq!(verifier.starts.get(), 0);
    assert!(t.db.reserve(&provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn changed_failed_copy_after_reservation_prevents_corrective_launch() {
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), true, 3).await;
    let (_, v) = t.revision(PARTIAL, Some(Failure::Functional)).await;
    assert_eq!(t.correct(&v).await, Ok(true));
    let suite =
        t.db.integration(v.operation.unwrap())
            .await
            .unwrap()
            .unwrap()
            .suite
            .unwrap();
    fs::write(
        suite
            .copies
            .values()
            .next()
            .unwrap()
            .check_path()
            .join(FILE),
        COMPLETE,
    )
    .unwrap();
    let writer = t.db.reserve(&provider()).await.unwrap().unwrap();
    let threads = Threads::new(None, None);
    assert!(
        drive(&t.db, &writer, &threads, Step::Start(&t.root))
            .await
            .is_err()
    );
    assert_eq!(threads.starts.get(), 0);
    assert!(t.db.reserve(&provider()).await.unwrap().is_none());
    assert_eq!(t.db.repair_budget(v.run).await.unwrap().cycles, 1);
}

#[tokio::test]
async fn contextual_write_failure_rolls_back_grant_charge_and_extension() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), false, 3).await;
    let (_, v) = t.revision(PARTIAL, Some(Failure::Functional)).await;
    let mut conn = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::query(
        "CREATE TRIGGER lose_extension BEFORE INSERT ON schedule_extensions
        BEGIN SELECT RAISE(FAIL,'extension write failure'); END",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    let owner =
        t.db.clone()
            .with_feature_automation(v.run, RequestId::new());
    let mut failure = v.receipt().unwrap();
    failure.sequence -= 1;
    assert_eq!(
        owner.correct_verification(failure, true).await,
        Err(feature::Error::Stale)
    );
    assert_eq!(
        owner.correct_verification(v.receipt().unwrap(), true).await,
        Err(feature::Error::Storage)
    );
    assert!(t.db.automation(v.run).await.unwrap().is_none());
    assert_eq!(t.db.repair_budget(v.run).await.unwrap().cycles, 0);
    assert_eq!(t.db.verification(v.run).await.unwrap().unwrap(), v);
    assert!(t.db.reserve(&provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn cancellation_invalidates_the_displayed_contextual_decision() {
    use axiom_engine::scheduler::Control;
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), false, 3).await;
    let (_, v) = t.revision(PARTIAL, Some(Failure::Functional)).await;
    let s = t.db.schedule(v.run, &provider()).await.unwrap().unwrap();
    t.db.control(RequestId::new(), &s, Control::Cancel)
        .await
        .unwrap();
    let owner =
        t.db.clone()
            .with_feature_automation(v.run, RequestId::new());
    assert_eq!(
        owner.correct_verification(v.receipt().unwrap(), true).await,
        Err(feature::Error::Stale)
    );
    assert_eq!(
        t.db.verification(v.run).await.unwrap().unwrap().blocked,
        Some(Block::Cancelled)
    );
    assert!(
        t.db.verification_inbox(Some(v.project))
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(t.db.repair_budget(v.run).await.unwrap().cycles, 0);
    assert!(t.db.reserve(&provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn stale_evidence_during_provider_setup_cannot_start_a_turn() {
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), true, 3).await;
    let (_, v) = t.revision(PARTIAL, Some(Failure::Functional)).await;
    assert_eq!(t.correct(&v).await, Ok(true));
    let suite =
        t.db.integration(v.operation.unwrap())
            .await
            .unwrap()
            .unwrap()
            .suite
            .unwrap();
    let writer = t.db.reserve(&provider()).await.unwrap().unwrap();
    let path = suite
        .copies
        .values()
        .next()
        .unwrap()
        .check_path()
        .join(FILE);
    let threads = Threads {
        drift_before_launch: Some(path.clone()),
        ..Threads::new(Some(FILE), None)
    };
    assert!(
        drive(&t.db, &writer, &threads, Step::Start(&t.root))
            .await
            .is_err()
    );
    assert_eq!(fs::read_to_string(path).unwrap(), "unexpected edit");
    assert_eq!(threads.starts.get(), 0);
    assert_eq!(t.db.repair_budget(v.run).await.unwrap().cycles, 1);
}

#[tokio::test]
async fn revoked_lease_cannot_begin_its_first_check() {
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), true, 3).await;
    let writer = t.db.reserve(&provider()).await.unwrap().unwrap();
    let mut threads = Threads::new(Some(FILE), None);
    threads.value = PARTIAL;
    assert_eq!(
        drive(&t.db, &writer, &threads, Step::Start(&t.root)).await,
        Ok(Observation::Running)
    );
    finish(&t.db, &writer, &threads).await;
    let check = t.db.reserve(&provider()).await.unwrap().unwrap();
    let run = t.g.input.run;
    t.db.revoke_automation(run).await.unwrap();
    let verifier = Threads::new(None, None);
    assert!(
        drive(&t.db, &check, &verifier, Step::Start(&t.root))
            .await
            .is_err()
    );
    let record =
        t.db.integration(check.lease.operation)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(record.phase, Phase::Failed);
    assert!(record.suite.is_none());
    assert_eq!(t.db.repair_budget(run).await.unwrap().cycles, 0);
    assert!(t.db.reserve(&provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn losing_the_live_owner_fences_a_reserved_correction_before_an_orphan_scan() {
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), true, 3).await;
    let (_, v) = t.revision(PARTIAL, Some(Failure::Functional)).await;
    assert_eq!(t.correct(&v).await, Ok(true));
    let writer = t.db.reserve(&provider()).await.unwrap().unwrap();
    drop(t.owner);
    assert!(t.db.automation(v.run).await.unwrap().unwrap().active());
    let threads = Threads::new(Some(FILE), None);
    assert!(
        drive(&t.db, &writer, &threads, Step::Start(&t.root))
            .await
            .is_err()
    );
    assert_eq!(threads.starts.get(), 0);
    assert_eq!(t.db.repair_budget(v.run).await.unwrap().cycles, 1);
}

#[tokio::test]
async fn a_pause_after_display_blocks_contextual_consent_without_spending() {
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), false, 3).await;
    let (_, v) = t.revision(PARTIAL, Some(Failure::Functional)).await;
    assert!(v.can_authorize);
    let owner =
        t.db.clone()
            .with_feature_automation(v.run, RequestId::new());
    let (revision, _) = t.db.engine_control().await.unwrap();
    t.db.pause_engine(revision, true).await.unwrap();
    assert_eq!(
        owner.correct_verification(v.receipt().unwrap(), true).await,
        Err(feature::Error::Stale)
    );
    assert!(t.db.automation(v.run).await.unwrap().is_none());
    assert_eq!(t.db.repair_budget(v.run).await.unwrap().cycles, 0);
}

#[tokio::test]
async fn loss_after_launch_allows_observation_but_no_commit_or_task_check() {
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), true, 3).await;
    let (_, v) = t.revision(PARTIAL, Some(Failure::Functional)).await;
    assert_eq!(t.correct(&v).await, Ok(true));
    let writer = t.db.reserve(&provider()).await.unwrap().unwrap();
    let mut threads = Threads::new(Some(FILE), None);
    threads.value = COMPLETE;
    assert_eq!(
        drive(&t.db, &writer, &threads, Step::Start(&t.root)).await,
        Ok(Observation::Running)
    );
    drop(t.owner);
    threads.completed.set(true);
    assert_eq!(
        drive(&t.db, &writer, &threads, Step::Inspect).await,
        Err(feature::Error::Stale)
    );
    let run =
        t.db.worker_run(writer.lease.operation)
            .await
            .unwrap()
            .unwrap();
    assert!(run.completed());
    let task = run.implementation.unwrap();
    assert!(task.candidate.is_none() && task.evidence.is_none());
    assert_eq!(threads.starts.get(), 1);
    assert_eq!(t.db.repair_budget(v.run).await.unwrap().cycles, 1);
}

#[tokio::test]
async fn simultaneous_failures_keep_distinct_receipts_and_attempt_counts() {
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), true, 3).await;
    let (_, v) = t.revision(PARTIAL, Some(Failure::Functional)).await;
    assert_eq!(t.correct(&v).await, Ok(true));
    let (_, next) = t
        .revision(
            &PARTIAL.replace("pickup or ", ""),
            Some(Failure::Functional),
        )
        .await;
    let failures: Vec<_> = next
        .checks
        .iter()
        .filter(|c| c.attempts.is_some())
        .collect();
    assert_eq!(failures.len(), 2);
    for (row, name, used) in [
        (failures[0], "shipping.premium", 1),
        (failures[1], "shipping.pickup", 0),
    ] {
        assert_eq!(row.attempts, Some(used));
        assert!(row.criterion.as_ref().unwrap().contains(name));
        assert!(row.evidence.as_ref().unwrap().output.contains(name));
    }
    assert_eq!(t.correct(&next).await, Ok(true));
    let broken = COMPLETE.replace(
        "    return",
        "    if member: raise SystemExit(127)\n    return",
    );
    let (_, last) = t.revision(&broken, Some(Failure::Environment)).await;
    let problem = last
        .checks
        .iter()
        .find(|c| c.command.ends_with(" premium"))
        .unwrap();
    assert_eq!(problem.attempts, Some(2));
    assert!(!last.needs_decision());
    assert!(t.correct(&last).await.is_err());
    assert_eq!(t.db.repair_budget(v.run).await.unwrap().cycles, 2);
}

// Inject a grant mismatch inside the same transaction, after staging and
// before admission. The fault rolls back with the intent. This is separate
// from dropping a live process owner before the transaction.
async fn inject_after_staging(path: &Path, trigger: &'static str) {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let mut conn = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(path.join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::query(trigger).execute(&mut conn).await.unwrap();
    conn.close().await.unwrap();
}

#[tokio::test]
async fn staged_extension_losing_authority_rolls_back_charge_and_schedule() {
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), true, 3).await;
    let (_, failed) = t.revision(PARTIAL, Some(Failure::Functional)).await;
    let before = t.db.analytics(failed.project).await.unwrap().runs[0].inputs;
    inject_after_staging(
        dir.path(),
        "CREATE TRIGGER revoke_staged_grant AFTER INSERT ON schedule_extensions
        BEGIN UPDATE feature_automation SET state='Revoked' WHERE run_id=NEW.run_id; END",
    )
    .await;
    assert_eq!(t.correct(&failed).await, Err(feature::Error::Stale));
    assert_eq!(
        t.db.verification(failed.run).await.unwrap().unwrap(),
        failed
    );
    assert_eq!(t.db.repair_budget(failed.run).await.unwrap().cycles, 0);
    assert_eq!(
        t.db.analytics(failed.project).await.unwrap().runs[0].inputs,
        before
    );
    assert!(t.db.reserve(&provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn staged_task_check_losing_authority_preserves_commit_without_running_test() {
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), true, 3).await;
    let (_, failed) = t.revision(PARTIAL, Some(Failure::Functional)).await;
    assert_eq!(t.correct(&failed).await, Ok(true));
    let writer = t.db.reserve(&provider()).await.unwrap().unwrap();
    let mut threads = Threads::new(Some(FILE), None);
    threads.value = COMPLETE;
    assert_eq!(
        drive(&t.db, &writer, &threads, Step::Start(&t.root)).await,
        Ok(Observation::Running)
    );
    inject_after_staging(
        dir.path(),
        "CREATE TRIGGER revoke_staged_grant AFTER INSERT ON worker_steps
        WHEN json_extract(NEW.state,'$.implementation.stage')='Testing'
        BEGIN UPDATE feature_automation SET state='Revoked'; END",
    )
    .await;
    threads.completed.set(true);
    assert_eq!(
        drive(&t.db, &writer, &threads, Step::Inspect).await,
        Err(feature::Error::Stale)
    );
    let run =
        t.db.worker_run(writer.lease.operation)
            .await
            .unwrap()
            .unwrap();
    assert!(!run.check_path().exists());
    let task = run.implementation.unwrap();
    assert_eq!(task.stage, axiom_engine::implementation::Stage::Committed);
    assert!(task.candidate.is_some() && task.evidence.is_none());
    assert_eq!(threads.starts.get(), 1);
    assert_eq!(t.db.repair_budget(failed.run).await.unwrap().cycles, 1);
}

#[tokio::test]
async fn staged_verifier_losing_authority_cannot_start_a_command() {
    let dir = tempfile::tempdir().unwrap();
    let t = Trial::start(dir.path(), true, 3).await;
    let writer = t.db.reserve(&provider()).await.unwrap().unwrap();
    let mut threads = Threads::new(Some(FILE), None);
    let instrumented = format!(
        "import os\nfrom pathlib import Path\nPath(os.environ['AXIOM_TEST_DB']).touch()\n{PARTIAL}"
    );
    threads.value = &instrumented;
    assert_eq!(
        drive(&t.db, &writer, &threads, Step::Start(&t.root)).await,
        Ok(Observation::Running)
    );
    let prior = finish(&t.db, &writer, &threads).await;
    // The writer's real task check proves that the sentinel is observable.
    let output = axiom_engine::parallel::Resources::for_run(&prior, None).output;
    assert!(output.join("test.sqlite3").is_file());
    let check = t.db.reserve(&provider()).await.unwrap().unwrap();
    inject_after_staging(
        dir.path(),
        "CREATE TRIGGER revoke_staged_grant AFTER INSERT ON integration_steps
        WHEN json_extract(NEW.state,'$.phase')='Checking'
        BEGIN UPDATE feature_automation SET state='Revoked'; END",
    )
    .await;
    let verifier = Threads::new(None, None);
    assert_eq!(
        drive(&t.db, &check, &verifier, Step::Start(&t.root)).await,
        Err(feature::Error::Stale)
    );
    let record =
        t.db.integration(check.lease.operation)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(record.phase, Phase::Failed);
    let suite = record.suite.unwrap();
    assert!(suite.evidence.is_empty());
    assert_ne!(suite.resources.output, output);
    assert!(!suite.resources.output.join("test.sqlite3").exists());
    assert_eq!(verifier.starts.get(), 0);
    assert_eq!(t.db.repair_budget(t.g.input.run).await.unwrap().cycles, 0);
}
