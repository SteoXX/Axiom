//! Commands that used to own operations in a window. Only observations and
//! typed, local replies cross this boundary. The original journals still own
//! intent, expected revisions, authorization, leases and effect receipts.
mod binding;
pub use binding::BindingError;
mod build;
mod product;
pub mod review;
mod standalone;
use crate::{Context, recovery};
use axiom_engine::{
    analytics,
    catalog::{self, Change, Project},
    clarification::{self, ProjectId},
    decisions::{self, Answer},
    defects::{self, Probe},
    delivery::{Target, publication::Release},
    feature, history,
    ids::{OperationId, RepositoryId, RequestId, RunId},
    implementation::{CommitId, Request},
    linked::{Inventory, LinkError, LinkedEnvironments},
    planning::{self, Generation, Model, Planner, review as plan},
    profiles,
    provider::{Discovery, DiscoveryError},
    quality::{Exhaustion, ProblemId, Resolution},
    routing, scheduler,
    settings::{EffectiveSettings, Overrides, Scope, Settings},
};
use axiom_infrastructure::{
    Github,
    recovery::{Cause, Pending, Target as RecoveryTarget},
};
use axiom_providers::{LocalCli, T3};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{Arc, Mutex},
};

/// An inspection can append a receipt. Keep one owner through launch and
/// observation, including the handoff from an IPC request to a background task.
/// No synchronous lock is held while the workflow awaits Git or the provider.
#[derive(Clone, Default)]
pub(crate) struct Owners(Arc<Mutex<BTreeSet<RunId>>>);

pub(crate) struct Permit(Owners, RunId);

impl Owners {
    pub(crate) fn claim(&self, run: RunId) -> Result<Permit, feature::Error> {
        if !self.0.lock().unwrap().insert(run) {
            return Err(feature::Error::Busy);
        }
        Ok(Permit(self.clone(), run))
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        self.0.0.lock().unwrap().remove(&self.1);
    }
}

#[derive(Serialize, Deserialize)]
pub enum Command {
    Build(ProjectId, i64, Box<axiom_engine::product::build::Action>),
    Product(ProjectId, i64, Box<axiom_engine::product::Action>),
    Discover,
    Service(RequestId, crate::setup::Action),
    Links,
    Eligibility,
    PlanningLink(Box<decisions::Context>),
    Catalog(i64, Change),
    BindPlanning(i64, ProjectId),
    Analyze(ProjectId, Box<catalog::Repository>, Vec<String>),
    AcknowledgeCheck(ProjectId, OperationId, u8),
    Filter(ProjectId, history::Filter, history::Filter),
    Preferences(ProjectId, i64, Scope, Overrides),
    ActiveTime(ProjectId, RunId, analytics::Work),
    Routing(ProjectId, Box<routing::Policy>),
    Profiles(ProjectId, i64, Box<profiles::Change>),
    Clarify(i64, Clarify),
    Implement(i64, Implementation),
    Report(Box<Probe>),
    RepairReport(ProjectId, OperationId, String),
    Promote(defects::Promotion),
    PromoteRecovering(defects::Promotion, Box<EffectiveSettings>),
    RecoverVerification {
        run: RunId,
        sequence: i64,
        operation: OperationId,
    },
    Plan(Box<NewPlan>),
    Automate(Box<NewPlan>),
    Revoke(RunId),
    Revise(Box<Generation>, Revision),
    Decide(Box<decisions::Context>, Option<Answer>),
    Budget(Exhaustion, Resolution),
    Finding(RunId, i64, ProblemId, bool),
    Review(review::Request, review::Action),
    Publish(Box<Release>, Target, Option<i64>),
    Refresh(RunId, RepositoryId, i64),
    Preview(RunId),
    Recover(RecoveryTarget),
    DismissRecovery(RecoveryTarget),
}

#[derive(Serialize, Deserialize)]
pub struct NewPlan {
    pub project: Project,
    pub request: plan::Request,
    pub model: Model,
    pub settings: EffectiveSettings,
}

#[derive(Serialize, Deserialize)]
pub enum Revision {
    Edit(Box<plan::Edit>),
    Inspect,
    Resume,
}

#[derive(Serialize, Deserialize)]
pub enum Clarify {
    Start(ProjectId, String),
    Answer(String, String),
    Inspect,
}

#[derive(Serialize, Deserialize)]
pub enum Implementation {
    Start(PathBuf, Request),
    Inspect,
    Verify,
    Cancel,
    Publish(Target, CommitId),
    Reconcile,
}

type Clarification = Option<(clarification::Run, Option<String>)>;

#[derive(Serialize, Deserialize)]
pub enum Reply {
    Product(Result<(), axiom_engine::product::Error>),
    Discovery(
        Result<(Discovery, bool), DiscoveryError>,
        crate::setup::Diagnostics,
    ),
    Service(Result<(), crate::setup::ServiceFailure>),
    Links(Result<Inventory, LinkError>),
    Eligibility(Result<scheduler::Provider, scheduler::Error>),
    PlanningLink(Option<String>),
    Catalog(Result<(), catalog::Error>),
    Binding(Result<(), BindingError>),
    Analysis(Result<(), defects::Error>),
    Filter(Result<(), history::Error>),
    Preferences(Box<Result<Settings, history::Error>>),
    ActiveTime(Result<analytics::Work, analytics::Error>),
    Routing(Box<Result<routing::Policy, routing::Error>>),
    Profiles(Box<Result<profiles::Catalog, profiles::Error>>),
    Clarification(Box<Result<Clarification, clarification::Error>>),
    Implementation(Box<Result<Option<feature::Run>, feature::Error>>),
    Report(Result<defects::Outcome, defects::Error>),
    RepairReport(Result<RunId, defects::Error>),
    Plan(Result<(), planning::Error>),
    Decision(Result<(), decisions::Error>),
    Effect(Result<(), feature::Error>),
    Preview(Result<Vec<Release>, feature::Error>),
    Recovery(Result<(), axiom_engine::scheduler::Error>),
}

impl Command {
    pub fn changes_state(&self) -> bool {
        // Even a reconciliation or preview can invalidate a stale candidate.
        !matches!(
            self,
            Self::Discover | Self::Links | Self::Eligibility | Self::PlanningLink(_)
        )
    }

    pub fn requires_admission(&self) -> bool {
        if let Self::Build(_, _, action) = self {
            use axiom_engine::product::build::Action;
            return matches!(
                action.as_ref(),
                Action::Start { .. } | Action::Resume { .. }
            );
        }
        if let Self::Product(_, _, action) = self {
            return matches!(action.as_ref(), axiom_engine::product::Action::Generate(_));
        }
        matches!(
            self,
            Self::Service(_, crate::setup::Action::Start)
                | Self::BindPlanning(..)
                | Self::Clarify(_, Clarify::Start(..) | Clarify::Answer(..))
                | Self::Implement(
                    _,
                    Implementation::Start(..)
                        | Implementation::Verify
                        | Implementation::Publish(..)
                        | Implementation::Reconcile
                )
                | Self::Analyze(..)
                | Self::Report(_)
                | Self::RepairReport(..)
                | Self::Promote(_)
                | Self::PromoteRecovering(..)
                | Self::RecoverVerification { .. }
                | Self::Plan(_)
                | Self::Automate(_)
                | Self::Revise(_, Revision::Resume)
                | Self::Review(
                    _,
                    review::Action::Checks
                        | review::Action::Only
                        | review::Action::Automatic
                        | review::Action::Repair
                )
                | Self::Publish(..)
        )
    }
}

async fn provider() -> Result<LocalCli, clarification::Error> {
    recovery::local().await
}

pub async fn dispatch(ctx: &Context, request: RequestId, command: Command) -> Reply {
    let db = &ctx.db;
    match command {
        Command::Build(project, sequence, action) => {
            Reply::Product(build::dispatch(ctx, project, sequence, *action).await)
        }
        Command::Product(project, sequence, action) => {
            Reply::Product(product::dispatch(ctx, project, sequence, *action).await)
        }
        Command::Discover => ctx.discover().await,
        Command::Service(revision, action) => Reply::Service(ctx.service(revision, action).await),
        Command::Links => Reply::Links(T3.links().await),
        Command::Eligibility => Reply::Eligibility(match crate::scheduler::worker().await {
            Ok(cli) => cli.pool().await,
            Err(error) => Err(error),
        }),
        Command::PlanningLink(context) => {
            use axiom_engine::planning::Journal;
            let link = async {
                let plan = db.generation(context.run).await.ok()??;
                context.current(&plan).ok()?;
                provider().await.ok()?.planning_link(&plan).await.ok()?
            }
            .await;
            Reply::PlanningLink(link)
        }
        Command::AcknowledgeCheck(project, operation, attempt) => {
            Reply::Analysis(db.acknowledge_check(project, operation, attempt).await)
        }
        Command::Analyze(project, repo, commands) => {
            Reply::Analysis(analyze(ctx, project, *repo, commands).await)
        }
        Command::BindPlanning(revision, project) => {
            Reply::Binding(binding::bind(ctx, revision, project).await)
        }
        Command::Catalog(expected, change) => {
            Reply::Catalog(db.change_catalog(expected, change).await.map(drop))
        }
        Command::Filter(project, expected, filter) => {
            Reply::Filter(db.save_filter(project, expected, filter).await)
        }
        Command::ActiveTime(project, run, work) => {
            Reply::ActiveTime(db.save_active_time(request, project, run, work).await)
        }
        Command::Routing(project, policy) => {
            Reply::Routing(Box::new(db.save_routing(project, *policy).await))
        }
        Command::Profiles(project, expected, change) => Reply::Profiles(Box::new(
            db.change_profiles(project, expected, *change).await,
        )),
        Command::Preferences(project, expected, scope, patch) => Reply::Preferences(Box::new(
            db.save_settings(project, expected, scope, patch).await,
        )),
        Command::Clarify(rev, action) => {
            Reply::Clarification(Box::new(standalone::clarify(ctx, rev, action).await))
        }
        Command::Implement(rev, action) => {
            Reply::Implementation(Box::new(standalone::implement(ctx, rev, action).await))
        }
        Command::Report(probe) => Reply::Report(
            db.reproduce_report(&ctx.profile, *probe)
                .await
                .map(|row| row.outcome),
        ),
        Command::RepairReport(project, operation, write) => {
            Reply::RepairReport(db.repair_report(project, operation, write).await)
        }
        Command::Promote(selection) => {
            Reply::RepairReport(promote(ctx, request, selection, None).await)
        }
        Command::PromoteRecovering(selection, consent) => {
            Reply::RepairReport(promote(ctx, request, selection, Some(&consent)).await)
        }
        Command::RecoverVerification {
            run,
            sequence,
            operation,
        } => Reply::RepairReport(review::recover(ctx, request, run, sequence, operation).await),
        Command::Revoke(run) => Reply::Effect(db.revoke_automation(run).await),
        Command::Automate(input) => {
            let run = input.request.run;
            let result = standalone::automate(ctx, request, *input).await;
            note_plan(ctx, run, planning::Revision::FIRST, &result).await;
            Reply::Plan(result)
        }
        Command::Plan(input) => {
            let run = input.request.run;
            let result = standalone::plan(ctx, *input).await;
            note_plan(ctx, run, planning::Revision::FIRST, &result).await;
            Reply::Plan(result)
        }
        Command::Revise(expected, action) => {
            let run = expected.input.run;
            let revision = match &action {
                Revision::Resume => expected.revision.0.checked_add(1).map(planning::Revision),
                Revision::Edit(_) | Revision::Inspect => None,
            };
            let result = standalone::revise(ctx, *expected, action).await;
            if let Some(revision) = revision {
                note_plan(ctx, run, revision, &result).await;
            }
            Reply::Plan(result)
        }
        Command::Decide(context, answer) => Reply::Decision(match answer {
            Some(answer) => decisions::answer(db, &context, answer).await.map(drop),
            None => recheck(ctx, &context).await,
        }),
        Command::Budget(stop, resolution) => Reply::Decision(
            db.answer_budget(RequestId::new(), &stop, resolution)
                .await
                .map_err(|error| match error {
                    history::Error::Stale => decisions::Error::AlreadyAnswered,
                    _ => decisions::Error::Storage,
                }),
        ),
        Command::Finding(run, revision, key, confirm) => Reply::Decision(
            db.decide_finding(RequestId::new(), run, revision, &key, confirm)
                .await
                .map(drop)
                .map_err(|error| match error {
                    feature::Error::Stale => decisions::Error::CandidateChanged,
                    _ => decisions::Error::Storage,
                }),
        ),
        Command::Review(request, action) => {
            let result = review::run(ctx, request, action).await;
            if let Err(error) = result
                && let Some(cause) = recovery::feature_problem(error)
            {
                recovery::note(
                    ctx,
                    |item| {
                        matches!(item, Pending::Review(review)
                    if review.candidate().run == request.run)
                    },
                    cause,
                )
                .await;
            }
            Reply::Effect(result)
        }
        Command::Publish(release, target, revision) => {
            let result = db
                .publish(&release, target, RequestId::new(), revision, &Github)
                .await;
            if matches!(
                result,
                Err(feature::Error::Storage | feature::Error::Uncertain)
            ) || result.as_ref().is_ok_and(|record| record.pending())
            {
                note_publication(ctx, release.run, release.repository).await;
            }
            Reply::Effect(result.map(drop))
        }
        Command::Refresh(run, repo, revision) => {
            let result = db
                .refresh_publication(run, repo, RequestId::new(), Some(revision), &Github)
                .await;
            if result.as_ref().is_err_and(|e| *e != feature::Error::Stale)
                || result.as_ref().is_ok_and(|record| record.pending())
            {
                note_publication(ctx, run, repo).await;
            }
            Reply::Effect(result.map(drop))
        }
        Command::Preview(run) => Reply::Preview(db.delivery_candidates(run).await),
        Command::Recover(target) => Reply::Recovery(crate::recovery::refresh(ctx, target).await),
        Command::DismissRecovery(target) => {
            Reply::Recovery(db.dismiss_terminal_notice(target).await)
        }
    }
}

async fn note_plan(
    ctx: &Context,
    run: RunId,
    revision: planning::Revision,
    result: &Result<(), planning::Error>,
) {
    if let Err(error) = result
        && let Some(cause) = recovery::planning_problem(error)
    {
        recovery::note(
            ctx,
            |item| {
                matches!(item, Pending::Planning(plan)
            if plan.input.run == run && plan.revision == revision)
            },
            cause,
        )
        .await;
    }
}

async fn note_publication(ctx: &Context, run: RunId, repo: RepositoryId) {
    recovery::note(
        ctx,
        |item| {
            matches!(item, Pending::Publication(record)
        if record.destination.run == run && record.destination.repository == repo)
        },
        Cause::UnconfirmedDelivery,
    )
    .await;
}

async fn recheck(ctx: &Context, expected: &decisions::Context) -> Result<(), decisions::Error> {
    use decisions::{Error, Owner};
    if !matches!(expected.owner, Owner::T3 { .. }) {
        return Err(Error::Invalid);
    }
    let _permit = ctx.runs.claim(expected.run).map_err(|_| Error::Stale)?;
    let planner = Planner {
        journal: ctx.db.clone(),
        threads: provider().await.map_err(|_| Error::Unavailable)?,
    };
    planner.inspect_decision(expected).await?;
    Ok(())
}

async fn analyze(
    ctx: &Context,
    project: ProjectId,
    repository: catalog::Repository,
    commands: Vec<String>,
) -> Result<(), defects::Error> {
    use defects::{Error, Probe, Source};
    let allowed = &repository.registration.checks;
    if commands.is_empty()
        || commands.len() > allowed.len()
        || !matches!(repository.registration.target, catalog::Target::Local(_))
        || commands.iter().any(|cmd| !allowed.contains(cmd))
        || commands.iter().collect::<BTreeSet<_>>().len() != commands.len()
    {
        return Err(Error::Denied);
    }
    // One user selection. Admission is checked against the live registration
    // and profile pause again before each attempt, including confirmation.
    for command in commands {
        let probe = Probe {
            project,
            repository: repository.clone(),
            command,
            source: Source::Journey,
        };
        ctx.db
            .probe(&ctx.profile, probe, axiom_engine::journeys::classify)
            .await?;
        ctx.changed();
    }
    Ok(())
}

/// Preflight before committing the one-shot link. Once a plan exists, any
/// subsequent interruption leaves it visible in Runs. Never recreate it.
async fn promote(
    ctx: &Context,
    request: RequestId,
    selection: defects::Promotion,
    consent: Option<&EffectiveSettings>,
) -> Result<RunId, defects::Error> {
    use defects::Error;
    if consent.is_some() && !selection.automatic {
        return Err(Error::Denied);
    }
    if selection.automatic {
        crate::scheduler::worker()
            .await
            .map_err(|_| Error::Unavailable)?
            .pool()
            .await
            .map_err(|_| Error::Unavailable)?;
    }
    let generation = ctx.db.promote_at(&selection, consent).await?;
    let run = generation.input.run;
    ctx.changed();
    if selection.automatic {
        if ctx.stopping() || ctx.paused().await {
            return Err(Error::Denied);
        }
        let limits = ctx
            .db
            .review_limits(run)
            .await
            .map_err(|_| Error::Storage)?;
        if !limits.permits_automatic_repair(
            generation
                .workspace
                .as_ref()
                .ok_or(Error::Denied)?
                .settings
                .revision,
        ) {
            return Err(Error::Denied);
        }
        if consent.is_some() {
            return review::start_recovering(ctx, request, &generation, limits).await;
        }
        ctx.db
            .enqueue_local(request, &generation, Default::default(), false)
            .await
            .map_err(|_| Error::Stale)?;
        review::follow_repair(ctx, run, limits)
            .await
            .map_err(|_| Error::Uncertain)?;
    }
    Ok(run)
}
