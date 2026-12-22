//! Real worktrees, process checks and SQLite. Only model replies are scripted.
mod automation;
mod consent;
mod context;
mod failure;
mod pinned;
mod product;
mod product_pause;
mod profiles;
mod publication;
mod reported;
use super::*;
use axiom_engine::{
    inspection::{
        Decision, Disposition, Job, Kind, Observation as Item, Report, Resolution, ReviewResult,
        ReviewThreads, Severity,
    },
    scheduler::Provider,
};
use axiom_infrastructure::inspection::Stage;

fn coverage(job: &Job) -> Option<axiom_engine::inspection::Coverage> {
    job.context
        .as_ref()
        .map(|ctx| axiom_engine::inspection::Coverage {
            files: ctx.files.iter().map(|f| f.id).collect(),
            integration: "Checked the shared contract against all consumers".into(),
        })
}

struct Reviewer {
    value: &'static str,
    dispute: bool,
    lost: bool,
    unsent: bool,
    reused: bool,
    extra: bool,
    contested_extra: bool,
    partial_repair: bool,
    notes: Vec<Severity>,
    style_note: bool,
    path: &'static str,
    backend: bool,
    starts: Cell<usize>,
    lookup_error: Cell<Option<ProviderError>>,
}

impl Reviewer {
    fn reporting(value: &'static str) -> Self {
        Self {
            value,
            dispute: false,
            lost: false,
            unsent: false,
            reused: false,
            extra: false,
            contested_extra: false,
            partial_repair: false,
            notes: vec![],
            style_note: false,
            path: CONTRACT,
            backend: false,
            starts: Cell::new(0),
            lookup_error: Cell::new(None),
        }
    }

    fn binding(&self, job: &Job) -> Binding {
        if self.reused {
            return binding();
        }
        Binding {
            measurement: None,
            thread: ThreadId::try_from(job.id.to_string()).unwrap(),
            turn: TurnId("independent".into()),
        }
    }
}

impl ReviewThreads for Reviewer {
    fn review_route(&self, _: &Job) -> Option<axiom_engine::clarification::Profile> {
        Some(axiom_engine::clarification::Profile::LocalCodex)
    }
    async fn preflight(&self, job: &Job) -> Result<Provider, ProviderError> {
        assert!(job.prompt().unwrap().contains(CONTRACT_CHECK));
        Ok(provider())
    }
    async fn launch(&self, job: &Job, _: &Provider) -> Result<Binding, feature::LaunchError> {
        if self.unsent {
            return Err(feature::LaunchError::Unsent(ProviderError::Denied));
        }
        self.starts.set(self.starts.get() + 1);
        if self.lost {
            return Err(feature::LaunchError::PossiblySent(ProviderError::Timeout));
        }
        Ok(self.binding(job))
    }
    async fn inspect(
        &self,
        job: &Job,
        saved: Option<&Binding>,
    ) -> Result<(Binding, ReviewResult), ProviderError> {
        let c = &job.packet.candidate;
        assert_eq!(saved.is_none(), self.lost);
        if let Some(error) = self.lookup_error.get() {
            return Err(error);
        }
        let mut report = Report {
            coverage: coverage(job),
            vector: c.vector.clone(),
            criteria: c.plan.repair_criteria.as_ref().map_or_else(
                || {
                    vec![Decision {
                        criterion: 1,
                        met: true,
                        evidence: CONTRACT_CHECK.into(),
                    }]
                },
                |rows| {
                    rows.iter()
                        .map(|row| Decision {
                            criterion: row.check.criterion.get(),
                            met: true,
                            evidence: row.check.command.clone(),
                        })
                        .collect()
                },
            ),
            findings: vec![],
            resolutions: vec![],
        };
        let mut defect = Item {
            severity: Severity::High,
            description: "Missing the date boundary in the filter".into(),
            impact: "The first day of the selected period is omitted".into(),
            evidence: format!("+{}", self.value),
            repository: c.input.repositories[0].id,
            path: self.path.into(),
            criterion: Some(1),
            kind: Kind::Behavior,
            disputed: self.dispute,
        };
        if c.changes
            .values()
            .any(|change| change.owners.contains_key("ui/client.js"))
        {
            defect.description =
                "Compare ui/client.js with contract/version. The client requires filter-v1 fixed."
                    .into();
            defect.impact = "The client rejects the version in the integrated checkout.".into();
        }
        if self.value != "clean" {
            report.findings.push(defect.clone());
        } else if let Some(first) = job.packet.prior.iter().find(|f| f.blocking()) {
            report.resolutions.push(Resolution {
                key: first.key.clone(),
                evidence: if first.kind == Kind::Contract {
                    "+filter-v1 final"
                } else {
                    "+filter-v1 fixed"
                }
                .into(),
            });
        }
        if self.partial_repair {
            report.findings.push(Item {
                description: "The same defect also affects a second view".into(),
                ..defect.clone()
            });
            report.resolutions.push(Resolution {
                key: job.packet.prior[0].key.clone(),
                evidence: defect.evidence.clone(),
            });
        }
        for &severity in &self.notes {
            report.findings.push(Item {
                severity,
                description: "Align spacing".into(),
                impact: "Inconsistent layout".into(),
                evidence: "+spacing".into(),
                disputed: false,
                ..defect.clone()
            });
        }
        if self.style_note {
            report.findings.push(Item {
                kind: Kind::Style,
                description: "Align spacing in the label".into(),
                ..report.findings.last().unwrap().clone()
            });
        }
        if self.extra {
            let mut item = defect.clone();
            if self.value == "clean" {
                item.evidence = "+filter-v1 fixed".into();
            }
            item.kind = Kind::Contract;
            item.disputed = self.contested_extra;
            item.description = "Another regression in a public contract".into();
            report.findings.push(item);
        }
        if self.backend {
            report.findings.push(Item {
                path: BACKEND.into(),
                evidence: format!("+{VERSION}"),
                description: "The backend drops the first matching response".into(),
                ..report.findings[0].clone()
            });
        }
        Ok((self.binding(job), ReviewResult::Completed(report)))
    }
}

async fn writer(dir: &Path, db: &SqliteJournal, value: &str, success: bool) -> Run {
    let launch = db.reserve(&provider()).await.unwrap().unwrap();
    let mut threads = Threads::new(Some(CONTRACT), None);
    threads.value = value;
    let root = axiom_infrastructure::worktree_root(dir).await.unwrap();
    assert_eq!(
        drive(db, &launch, &threads, Step::Start(&root)).await,
        Ok(Observation::Running)
    );
    if success {
        return finish(db, &launch, &threads).await;
    }
    threads.completed.set(true);
    let result = drive(db, &launch, &threads, Step::Inspect).await;
    assert!(!matches!(result, Ok(Observation::Succeeded)));
    db.worker_run(launch.lease.operation)
        .await
        .unwrap()
        .unwrap()
}

async fn ready(dir: &Path) -> (SqliteJournal, RunId, Run) {
    ready_with(dir, VERSION, Overrides::default(), None).await
}

async fn ready_with(
    dir: &Path,
    initial: &str,
    settings: Overrides,
    reviewer: Option<axiom_engine::profiles::Definition>,
) -> (SqliteJournal, RunId, Run) {
    let (planner, project, request) = setup(dir).await;
    let db = &planner.journal;
    if let Some(definition) = reviewer {
        use axiom_engine::profiles::{Change as Edit, Role as AgentRole, Slot};
        let catalog = db
            .change_profiles(
                project.id,
                0,
                Edit::Create(AgentRole::CodeReviewer, definition),
            )
            .await
            .unwrap();
        db.change_profiles(
            project.id,
            1,
            Edit::Select(Slot::Reviewer, catalog.profiles.last().unwrap().id),
        )
        .await
        .unwrap();
    }
    let repo = &project.repositories[0];
    let mut registration = repo.registration.clone();
    let Target::Local(source) = &registration.target else {
        unreachable!()
    };
    git(source, &["commit", "--allow-empty", "-m", "base"]);
    registration.checks = vec![CONTRACT_CHECK.into()];
    let project = db
        .change_catalog(2, Change::Update(project.id, repo.id, registration))
        .await
        .unwrap()
        .projects
        .remove(0);
    if settings != Overrides::default() {
        let current = db.settings(project.id).await.unwrap();
        db.save_settings(project.id, current.revision, Layer::Project, settings)
            .await
            .unwrap();
    }
    let settings = db.settings(project.id).await.unwrap().effective().unwrap();
    let g = planner
        .request(&project, request, Model::SolHigh, settings)
        .await
        .unwrap();
    let mut owner = task(&g, "contract", &[]);
    owner.checks[0].command = CONTRACT_CHECK.into();
    let approved = propose(&planner, &g, vec![owner], &[]).await;
    db.enqueue_local(RequestId::new(), &approved, Default::default(), false)
        .await
        .unwrap();
    let original = writer(dir, db, initial, true).await;
    (planner.journal, approved.input.run, original)
}

#[tokio::test]
async fn lost_review_receipt_recovers_without_relaunch_and_one_clean_verification_suffices() {
    let dir = tempfile::tempdir().unwrap();
    let (db, run, original) = ready(dir.path()).await;
    let mut reviewer = Reviewer::reporting(VERSION);
    reviewer.lost = true;
    reviewer.dispute = true;
    assert!(db.start_review(run, &reviewer).await.is_err());
    let intent = db.review(run).await.unwrap().unwrap();
    assert_eq!(intent.stage, Stage::Launching);
    let project = intent.candidate().input.project;
    let before = db.analytics(project).await.unwrap().totals();
    assert_eq!(
        before
            .providers
            .iter()
            .map(|u| u.confirmed_turns)
            .sum::<u64>(),
        2
    );
    assert_eq!(
        before.providers.iter().map(|u| u.reservations).sum::<u64>(),
        3
    );
    let charged = db.repair_budget(run).await.unwrap();
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert_eq!(
        db.start_review(run, &reviewer).await,
        Err(feature::Error::Busy)
    );
    for error in [ProviderError::Unavailable, ProviderError::Timeout] {
        reviewer.lookup_error.set(Some(error));
        assert_eq!(
            db.inspect_review(run, &reviewer).await,
            Err(feature::Error::Provider(error))
        );
        assert_eq!(db.review(run).await.unwrap(), Some(intent.clone()));
        assert_eq!(db.repair_budget(run).await.unwrap(), charged);
    }
    reviewer.lookup_error.set(None);
    let disputed = db.inspect_review(run, &reviewer).await.unwrap();
    assert_eq!(disputed.job.id, intent.job.id);
    assert_eq!(db.repair_budget(run).await.unwrap(), charged);
    assert!(disputed.disputed());
    assert_eq!(
        db.disputed_reviews(None).await.unwrap(),
        vec![disputed.clone()]
    );
    assert_eq!(reviewer.starts.get(), 1);
    assert!(db.repair_review(run, disputed.revision).await.is_err());
    let key = &disputed.findings[0].key;
    let review = db
        .decide_finding(RequestId::new(), run, disputed.revision, key, true)
        .await
        .unwrap();
    assert!(db.disputed_reviews(None).await.unwrap().is_empty());
    assert!(
        db.decide_finding(RequestId::new(), run, disputed.revision, key, false)
            .await
            .is_err()
    );
    assert_eq!(review.cycle, 0);
    assert_eq!(review.findings[0].owner.to_string(), "contract");
    let grant = db.repair_review(run, review.revision).await.unwrap();
    assert_eq!(grant.cycle, 1);
    assert!(db.repair_review(run, review.revision).await.is_err());
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let fixed = writer(dir.path(), &db, "filter-v1 fixed", true).await;
    assert_eq!(fixed.base, candidate(&original));
    assert_ne!(candidate(&fixed), candidate(&original));
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let clean = Reviewer::reporting("clean");
    db.start_review(run, &clean).await.unwrap().unwrap();
    let reviewed = db.inspect_review(run, &clean).await.unwrap();
    assert!(reviewed.clear());
    assert_eq!(reviewed.findings[0].disposition, Disposition::Resolved);
    assert!(db.repair_budget(run).await.unwrap().attempts.is_empty());
    assert_eq!(db.repair_budget(run).await.unwrap().cycles, 1);
    assert!(db.start_review(run, &clean).await.is_err());
    assert_eq!(clean.starts.get(), 1);
    let report = db.analytics(project).await.unwrap();
    let totals = report.totals();
    assert!(totals.providers.iter().all(|u| u.model.is_some()));
    assert_eq!(
        totals
            .providers
            .iter()
            .map(|u| u.confirmed_turns)
            .sum::<u64>(),
        5
    );
    assert_eq!(
        totals.providers.iter().map(|u| u.reservations).sum::<u64>(),
        5
    );
    assert_eq!(
        (totals.fixes, totals.retries, totals.interventions),
        (1, 0, 1)
    );
    assert_eq!((totals.checks_passed, totals.checks_failed), (2, 0));
    assert_eq!(report.runs[0].accepted, None);
    let export = report.export_json().unwrap();
    assert!(!export.contains(CONTRACT_CHECK));
    assert!(!export.contains(candidate(&fixed)));
    assert!(!export.contains("filter-v1"));
}

#[tokio::test]
async fn repeated_defect_stops_after_two_new_revisions_and_reopening_does_not_duplicate_inbox() {
    let dir = tempfile::tempdir().unwrap();
    let (db, run, _) = ready(dir.path()).await;
    let mut value = VERSION;
    for (prior_attempts, next) in ["filter-v1 first", "filter-v1 second", "unused"]
        .into_iter()
        .enumerate()
    {
        let reviewer = Reviewer::reporting(value);
        db.start_review(run, &reviewer).await.unwrap().unwrap();
        let review = db.inspect_review(run, &reviewer).await.unwrap();
        if next == "unused" {
            assert_eq!(review.stage, Stage::Exhausted);
            assert!(!review.clear());
            break;
        }
        db.repair_review(run, review.revision).await.unwrap();
        let fixed = writer(dir.path(), &db, next, true).await;
        let prompt = fixed.implementation.as_ref().unwrap().request.prompt();
        assert!(prompt.contains(&format!("prior consecutive attempts: {prior_attempts}")));
        assert!(prompt.contains(&format!("{CONTRACT_CHECK:?}")));
        assert!(prompt.contains("Preserve these passing checks on the reviewed revision"));
        value = next;
    }
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let review = db.review(run).await.unwrap().unwrap();
    assert_eq!(review.cycle, 2);
    assert!(db.repair_review(run, review.revision).await.is_err());
    assert_eq!(db.budget_inbox(None).await.unwrap().len(), 1);
    assert!(db.reserve(&provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn moved_worker_head_during_review_cannot_create_clearance() {
    let dir = tempfile::tempdir().unwrap();
    let (db, run, original) = ready(dir.path()).await;
    let clean = Reviewer::reporting("clean");
    db.start_review(run, &clean).await.unwrap().unwrap();
    git(&original.path, &["commit", "--allow-empty", "-m", "drift"]);
    let review = db.inspect_review(run, &clean).await.unwrap();
    assert_eq!(review.stage, Stage::Stale);
    assert!(!review.clear());
    assert_eq!(clean.starts.get(), 1);
}

#[tokio::test]
async fn failed_repair_keeps_the_branch_and_cannot_start_a_new_review() {
    let dir = tempfile::tempdir().unwrap();
    let (db, run, _) = ready(dir.path()).await;
    let reviewer = Reviewer::reporting(VERSION);
    db.start_review(run, &reviewer).await.unwrap();
    let review = db.inspect_review(run, &reviewer).await.unwrap();
    db.repair_review(run, review.revision).await.unwrap();
    let schedule = db.schedule(run, &provider()).await.unwrap().unwrap();
    let projected = db.execution_plans(schedule.project).await.unwrap();
    let tasks = &projected
        .iter()
        .find(|g| g.input.run == run)
        .unwrap()
        .plan()
        .unwrap()
        .tasks;
    assert!(tasks.len() > 1);
    assert!(
        tasks
            .iter()
            .map(|t| &t.id)
            .eq(schedule.tasks.iter().map(|t| &t.id))
    );
    let failed = writer(dir.path(), &db, "broken", false).await;
    assert!(failed.path.exists());
    let report = db.analytics(schedule.project).await.unwrap();
    let totals = report.totals();
    assert_eq!(
        (totals.checks_passed, totals.checks_failed, totals.fixes),
        (1, 1, 1)
    );
    assert_eq!(report.runs[0].accepted, None);
    assert!(db.start_review(run, &reviewer).await.is_err());
    assert_eq!(reviewer.starts.get(), 1);
    assert_eq!(db.repair_budget(run).await.unwrap().cycles, 1);
    assert!(db.reserve(&provider()).await.unwrap().is_none());
}

#[tokio::test]
async fn reused_implementation_thread_cannot_attest_its_own_work() {
    let dir = tempfile::tempdir().unwrap();
    let (db, run, _) = ready(dir.path()).await;
    let mut reviewer = Reviewer::reporting("clean");
    reviewer.reused = true;
    db.start_review(run, &reviewer).await.unwrap();
    let result = db.inspect_review(run, &reviewer).await.unwrap();
    assert_eq!(result.stage, Stage::Failed);
    assert!(!result.clear());
    assert!(db.catalog().await.unwrap().active.is_empty());
}

#[tokio::test]
async fn tightening_either_limit_retires_authorized_but_unstarted_repairs() {
    use axiom_engine::settings::Limit;
    for limit in [Limit::Attempts, Limit::RepairCycles] {
        let dir = tempfile::tempdir().unwrap();
        let (db, run, _) = ready(dir.path()).await;
        let editor = SqliteJournal::open(dir.path()).await.unwrap();
        let reviewer = Reviewer::reporting(VERSION);
        db.start_review(run, &reviewer).await.unwrap();
        let r = db.inspect_review(run, &reviewer).await.unwrap();
        let project = r.candidate().input.project;
        let shown = db.review_limits(run).await.unwrap();
        super::super::scheduler::set(&editor, project, Layer::Ceilings, &[(limit, 1)]).await;
        assert_eq!(
            db.repair_review_at(RequestId::new(), run, r.revision, shown)
                .await,
            Err(feature::Error::Stale)
        );
        assert_eq!(db.repair_budget(run).await.unwrap().cycles, 0);
        db.repair_review(run, r.revision).await.unwrap();
        super::super::scheduler::set(&editor, project, Layer::Ceilings, &[(limit, 0)]).await;
        super::super::scheduler::set(&editor, project, Layer::Ceilings, &[]).await;
        assert!(db.reserve(&provider()).await.unwrap().is_none());
        assert_eq!(db.budget_inbox(None).await.unwrap().len(), 1);
        assert_eq!(
            db.review(run).await.unwrap().unwrap().stage,
            Stage::Exhausted
        );
        assert_eq!(reviewer.starts.get(), 1);
    }
}

#[tokio::test]
async fn an_exhausted_problem_does_not_consume_the_third_cycle_for_an_independent_defect() {
    let dir = tempfile::tempdir().unwrap();
    let (db, run, _) = ready(dir.path()).await;
    for (old, new) in [
        (VERSION, "filter-v1 first"),
        ("filter-v1 first", "filter-v1 second"),
    ] {
        let reviewer = Reviewer::reporting(old);
        db.start_review(run, &reviewer).await.unwrap();
        let r = db.inspect_review(run, &reviewer).await.unwrap();
        db.repair_review(run, r.revision).await.unwrap();
        writer(dir.path(), &db, new, true).await;
    }
    let mut reviewer = Reviewer::reporting("filter-v1 second");
    reviewer.extra = true;
    db.start_review(run, &reviewer).await.unwrap();
    let r = db.inspect_review(run, &reviewer).await.unwrap();
    assert_eq!(r.findings.len(), 2);
    assert_eq!(r.stopped.len(), 1);
    assert_eq!(db.budget_inbox(None).await.unwrap().len(), 1);
    assert!(r.repairable());
    let last = db.repair_review(run, r.revision).await.unwrap();
    assert_eq!(last.cycle, 3);
    let next = db.reserve(&provider()).await.unwrap().unwrap();
    assert!(next.task.objective.contains("Another regression"));
    assert!(!next.task.objective.contains("Missing the date boundary"));
    let budget = db.repair_budget(run).await.unwrap();
    for f in &r.findings {
        assert_eq!(
            budget.attempts[&f.key],
            if r.stopped.contains(&f.key) { 2 } else { 1 }
        );
    }
}

#[tokio::test]
async fn a_dispute_does_not_defer_or_reopen_a_confirmed_stop() {
    for answered in [false, true] {
        check_existing_stop(answered).await;
    }
}

async fn check_existing_stop(answered: bool) {
    use super::super::scheduler::set;
    use axiom_engine::settings::Limit;
    let dir = tempfile::tempdir().unwrap();
    let (db, run, _) = ready(dir.path()).await;
    let mut reviewer = Reviewer::reporting(VERSION);
    reviewer.extra = true;
    reviewer.contested_extra = true;
    let pending = db.start_review(run, &reviewer).await.unwrap().unwrap();
    let project = pending.candidate().input.project;
    set(&db, project, Layer::Ceilings, &[(Limit::Attempts, 0)]).await;
    let request = RequestId::new();
    let r = db
        .inspect_review_at(run, &reviewer, request, pending.revision)
        .await
        .unwrap();
    assert!(r.disputed());
    assert_eq!(r.stopped.len(), 1);
    let mut inbox = db.budget_inbox(None).await.unwrap();
    assert_eq!(inbox.len(), 1);
    if answered {
        db.answer_budget(
            RequestId::new(),
            &inbox.pop().unwrap().stop,
            axiom_engine::quality::Resolution::Manual,
        )
        .await
        .unwrap();
    }
    assert_eq!(db.disputed_reviews(None).await.unwrap().len(), 1);
    set(&db, project, Layer::Ceilings, &[]).await;
    let disputed = &r
        .findings
        .iter()
        .find(|f| f.disposition == Disposition::Disputed)
        .unwrap()
        .key;
    assert!(
        db.decide_finding(request, run, r.revision, disputed, false)
            .await
            .is_err()
    );
    let resolved = db
        .decide_finding(RequestId::new(), run, r.revision, disputed, false)
        .await
        .unwrap();
    assert_eq!(resolved.stage, Stage::Exhausted);
    assert!(!resolved.clear());
    assert!(!resolved.repairable());
    assert_eq!(db.budget_inbox(None).await.unwrap(), inbox);
    assert!(db.disputed_reviews(None).await.unwrap().is_empty());
}

#[tokio::test]
async fn optional_note_survives_a_verified_repair_without_another_attempt() {
    for opted_in in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut settings = Overrides::default();
        if opted_in {
            settings.flags.insert(Flag::CosmeticFixes, true);
        }
        let (db, run, _) = ready_with(dir.path(), "filter-v1\nspacing", settings, None).await;
        let mut reviewer = Reviewer::reporting(VERSION);
        reviewer.notes.push(Severity::Cosmetic);
        for (index, next) in ["filter-v1 first\nspacing", "filter-v1 fixed\nspacing"]
            .into_iter()
            .enumerate()
        {
            db.start_review(run, &reviewer).await.unwrap();
            let review = db.inspect_review(run, &reviewer).await.unwrap();
            assert_eq!(review.findings.len(), 2);
            assert_eq!(review.findings[0].key, review.findings[1].key);
            db.repair_review(run, review.revision).await.unwrap();
            let spent = db.repair_budget(run).await.unwrap();
            assert_eq!(spent.cycles, index as u16 + 1);
            assert_eq!(spent.attempts[&review.findings[0].key], spent.cycles);
            writer(dir.path(), &db, next, true).await;
            reviewer.value = "filter-v1 first";
        }
        db.close().await;

        let db = SqliteJournal::open(dir.path()).await.unwrap();
        reviewer.value = "clean";
        reviewer.notes.push(Severity::Low);
        db.start_review(run, &reviewer).await.unwrap();
        let result = db.inspect_review(run, &reviewer).await.unwrap();
        assert!(result.clear());
        assert!(!result.repairable());
        assert_eq!(result.findings.len(), 3);
        let budget = db.repair_budget(run).await.unwrap();
        assert_eq!(
            budget.attempts.get(&result.findings[0].key).copied(),
            opted_in.then_some(2)
        );
        assert_eq!(budget.cycles, 2);
        assert!(db.budget_inbox(None).await.unwrap().is_empty());
        assert_eq!(reviewer.starts.get(), 3);
    }
}

#[tokio::test]
async fn relaxing_a_temporary_cap_cannot_revive_optional_work_after_an_independent_fix() {
    let dir = tempfile::tempdir().unwrap();
    let (db, run, key, result) =
        after_independent_fix(dir.path(), Severity::Cosmetic, true, false).await;
    assert!(result.clear());
    assert_eq!(result.stage, Stage::Reviewed);
    assert!(result.stopped.contains(&key));
    assert!(!result.repairable());
    assert!(db.budget_inbox(None).await.unwrap().is_empty());
    assert_eq!(db.repair_budget(run).await.unwrap().attempts[&key], 1);
}

async fn after_independent_fix(
    dir: &Path,
    severity: Severity,
    relax: bool,
    pair: bool,
) -> (
    SqliteJournal,
    RunId,
    axiom_engine::quality::ProblemId,
    axiom_infrastructure::inspection::Review,
) {
    use super::super::scheduler::set;
    use axiom_engine::settings::Limit;
    let mut settings = Overrides::default();
    settings.flags.insert(Flag::CosmeticFixes, true);
    let (db, run, _) = ready_with(dir, "filter-v1\nspacing", settings, None).await;
    let mut reviewer = Reviewer::reporting(VERSION);
    reviewer.notes.push(Severity::Cosmetic);
    reviewer.style_note = pair;
    db.start_review(run, &reviewer).await.unwrap();
    let first = db.inspect_review(run, &reviewer).await.unwrap();
    let project = first.candidate().input.project;
    let key = &first.findings[0].key;
    db.repair_review(run, first.revision).await.unwrap();
    writer(dir, &db, "filter-v1 fixed\nspacing", true).await;

    set(&db, project, Layer::Ceilings, &[(Limit::Attempts, 1)]).await;
    reviewer.value = "clean";
    reviewer.extra = true;
    db.start_review(run, &reviewer).await.unwrap();
    let second = db.inspect_review(run, &reviewer).await.unwrap();
    assert!(second.stopped.contains(key));
    assert!(second.repairable());
    assert!(db.budget_inbox(None).await.unwrap().is_empty());
    if relax {
        set(&db, project, Layer::Ceilings, &[(Limit::Attempts, 2)]).await;
        assert_eq!(db.review_limits(run).await.unwrap().attempts, 2);
    }
    db.repair_review(run, second.revision).await.unwrap();
    writer(dir, &db, "filter-v1 final\nspacing", true).await;
    db.close().await;

    let db = SqliteJournal::open(dir).await.unwrap();
    reviewer.extra = false;
    reviewer.notes[0] = severity;
    db.start_review(run, &reviewer).await.unwrap();
    let result = db.inspect_review(run, &reviewer).await.unwrap();
    (db, run, key.clone(), result)
}

#[tokio::test]
async fn stopped_cosmetic_becoming_blocking_creates_one_decision() {
    check_promoted_stop(false, false).await;
}

#[tokio::test]
async fn stopped_cosmetic_becoming_blocking_after_relaxation_keeps_original_stop() {
    check_promoted_stop(true, false).await;
}

#[tokio::test]
async fn equally_spent_promotions_share_one_decision_after_relaxation() {
    check_promoted_stop(true, true).await;
}

async fn check_promoted_stop(relax: bool, pair: bool) {
    use axiom_engine::{quality::Resolution as Answer, settings::Limit};
    let dir = tempfile::tempdir().unwrap();
    let (db, run, key, result) =
        after_independent_fix(dir.path(), Severity::High, relax, pair).await;
    assert!(!result.clear());
    assert_eq!(result.stage, Stage::Exhausted);
    assert!(!result.repairable());
    let budget = db.repair_budget(run).await.unwrap();
    assert_eq!((budget.cycles, budget.attempts[&key]), (2, 1));
    let inbox = db.budget_inbox(None).await.unwrap();
    assert_eq!(inbox.len(), 1);
    let stop = &inbox[0].stop;
    assert_eq!(stop.problems.len(), if pair { 2 } else { 1 });
    assert!(stop.problems.contains(&key));
    assert_eq!(stop.problems, result.stopped);
    assert!(stop.problems.iter().all(|k| budget.attempts[k] == 1));
    assert_eq!(
        (stop.limit, stop.maximum, stop.used),
        (Limit::Attempts, 1, 1)
    );
    db.close().await;

    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert_eq!(db.budget_inbox(None).await.unwrap(), inbox);
    assert!(db.repair_review(run, result.revision).await.is_err());
    assert!(db.reserve(&provider()).await.unwrap().is_none());
    db.answer_budget(RequestId::new(), stop, Answer::Manual)
        .await
        .unwrap();
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert!(
        db.answer_budget(RequestId::new(), stop, Answer::Stop)
            .await
            .is_err()
    );
    assert!(db.budget_inbox(None).await.unwrap().is_empty());
    assert_eq!(db.review(run).await.unwrap().unwrap(), result);
    assert_eq!(db.repair_budget(run).await.unwrap(), budget);
}

#[tokio::test]
async fn timeline_and_analytics_end_at_the_latest_completed_review() {
    use sqlx::{Connection, SqliteConnection, sqlite::SqliteConnectOptions};
    let dir = tempfile::tempdir().unwrap();
    let (db, run, _) = ready(dir.path()).await;
    let reviewer = Reviewer::reporting("clean");
    let started = db.start_review(run, &reviewer).await.unwrap().unwrap();
    let project = started.candidate().input.project;
    assert!(db.inspect_review(run, &reviewer).await.unwrap().clear());

    // Move only the last review receipt, independently of the scheduler clock.
    let mut conn = SqliteConnection::connect_with(
        &SqliteConnectOptions::new().filename(dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::query(
        "UPDATE review_events SET recorded_at=datetime(
        (SELECT created FROM runs WHERE run_id=review_events.run_id), '+1 day')
        WHERE id IN (SELECT id FROM current_reviews WHERE run_id=?)",
    )
    .bind(run.to_string())
    .execute(&mut conn)
    .await
    .unwrap();
    conn.close().await.unwrap();

    let report = db.analytics(project).await.unwrap();
    assert_eq!(report.runs[0].elapsed_secs, Some(86400));
    assert_eq!(db.durations(project).await.unwrap().get(&run), Some(&86400));
}

#[tokio::test]
async fn inspecting_a_failed_repair_review_can_only_restore_the_same_blocker() {
    let dir = tempfile::tempdir().unwrap();
    let (db, run, _) =
        ready_with(dir.path(), "filter-v1\nspacing", Overrides::default(), None).await;
    let mut first = Reviewer::reporting(VERSION);
    first.notes.push(Severity::Low);
    db.start_review(run, &first).await.unwrap();
    let initial = db.inspect_review(run, &first).await.unwrap();
    assert_eq!(initial.findings.len(), 2);
    let key = initial
        .findings
        .iter()
        .find(|f| f.blocking())
        .unwrap()
        .key
        .clone();
    db.repair_review(run, initial.revision).await.unwrap();
    let fixed = writer(dir.path(), &db, "filter-v1 fixed\nspacing", true).await;
    let spent = db.repair_budget(run).await.unwrap();
    assert_eq!(spent.attempts[&key], 1);

    // Recreate a terminal receipt from a version that rejected the report.
    let mut reviewer = Reviewer::reporting("invalid citation");
    db.start_review(run, &reviewer).await.unwrap();
    let failed = db.inspect_review(run, &reviewer).await.unwrap();
    assert_eq!(failed.stage, Stage::Failed);
    assert!(!failed.pending() && failed.can_inspect());
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert!(db.start_review(run, &reviewer).await.is_err());
    // Neither an invalid response nor a clean answer on reinspection
    // can overwrite the failure, grant delivery or reset the budget.
    for value in ["invalid citation", "clean", "filter-v1 fixed"] {
        reviewer.value = value;
        assert_eq!(
            db.inspect_review(run, &reviewer).await,
            Err(feature::Error::InvalidCandidate)
        );
        assert_eq!(db.review(run).await.unwrap(), Some(failed.clone()));
    }
    reviewer.partial_repair = true;
    reviewer.notes.push(Severity::Low);
    reviewer.reused = true;
    assert_eq!(
        db.inspect_review(run, &reviewer).await,
        Err(feature::Error::Uncertain)
    );
    reviewer.reused = false;
    let reviewed = db.inspect_review(run, &reviewer).await.unwrap();
    assert_eq!(reviewed.stage, Stage::Reviewed);
    assert_eq!(reviewed.binding, failed.binding);
    assert_eq!(reviewed.job, failed.job);
    assert_eq!(reviewed.findings.len(), 2);
    let blocker = reviewed.findings.iter().find(|f| f.blocking()).unwrap();
    assert_eq!(blocker.sha.to_string(), candidate(&fixed));
    assert_eq!(blocker.key, key);
    assert_eq!(blocker.evidence.lines().count(), 2);
    assert_eq!(blocker.blocking_evidence.len(), 1);
    assert!(reviewed.repairable() && !reviewed.clear());
    assert!(!reviewed.can_inspect());
    assert!(db.inspect_review(run, &reviewer).await.is_err());
    assert_eq!(db.repair_budget(run).await.unwrap(), spent);
    assert_eq!(reviewer.starts.get(), 1);
    assert!(db.reserve(&provider()).await.unwrap().is_none());
}
