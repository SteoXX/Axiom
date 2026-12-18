//! Commands that used to own operations in a window. Only observations and
//! typed, local replies cross this boundary. The original journals still own
//! intent, expected revisions, authorization, leases and effect receipts.
pub mod review;
mod standalone;
use crate::{Context, recovery};
use axiom_engine::{
    catalog::{self, Change, Project},
    clarification::{self, ProjectId},
    decisions::{self, Answer},
    delivery::{Target, publication::Release},
    feature, history,
    ids::{RepositoryId, RequestId, RunId},
    implementation::{CommitId, Request},
    linked::{Inventory, LinkError, LinkedEnvironments},
    planning::{self, Generation, Model, Planner, review as plan},
    provider::{Discovery, DiscoveryError},
    quality::{Exhaustion, ProblemId, Resolution},
    scheduler,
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
    Discover,
    Links,
    Eligibility,
    PlanningLink(Box<decisions::Context>),
    Catalog(i64, Change),
    Filter(ProjectId, history::Filter, history::Filter),
    Preferences(ProjectId, i64, Scope, Overrides),
    Clarify(i64, Clarify),
    Implement(i64, Implementation),
    Plan(Box<NewPlan>),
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
    Discovery(Result<(Discovery, bool), DiscoveryError>),
    Links(Result<Inventory, LinkError>),
    Eligibility(Result<scheduler::Provider, scheduler::Error>),
    PlanningLink(Option<String>),
    Catalog(Result<(), catalog::Error>),
    Filter(Result<(), history::Error>),
    Preferences(Box<Result<Settings, history::Error>>),
    Clarification(Box<Result<Clarification, clarification::Error>>),
    Implementation(Box<Result<Option<feature::Run>, feature::Error>>),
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
        matches!(
            self,
            Self::Clarify(_, Clarify::Start(..) | Clarify::Answer(..))
                | Self::Implement(
                    _,
                    Implementation::Start(..)
                        | Implementation::Verify
                        | Implementation::Publish(..)
                        | Implementation::Reconcile
                )
                | Self::Plan(_)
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

pub async fn dispatch(ctx: &Context, command: Command) -> Reply {
    let db = &ctx.db;
    match command {
        Command::Discover => Reply::Discovery(
            T3.local()
                .await
                .map(|(discovery, cli)| (discovery, cli.is_some())),
        ),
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
        Command::Catalog(expected, change) => {
            Reply::Catalog(db.change_catalog(expected, change).await.map(drop))
        }
        Command::Filter(project, expected, filter) => {
            Reply::Filter(db.save_filter(project, expected, filter).await)
        }
        Command::Preferences(project, expected, scope, patch) => Reply::Preferences(Box::new(
            db.save_settings(project, expected, scope, patch).await,
        )),
        Command::Clarify(rev, action) => {
            let inspecting = matches!(action, Clarify::Inspect);
            let result = standalone::clarify(ctx, rev, action).await;
            if let Err(error) = &result
                && let Some(cause) = recovery::provider_problem(*error)
            {
                recovery::note(ctx, |item| {
                    matches!(item, Pending::Clarification(run)
                        if inspecting || (run.revision > rev && run.revision <= rev.saturating_add(2)))
                }, cause).await;
            }
            Reply::Clarification(Box::new(result))
        }
        Command::Implement(rev, action) => {
            let draft = matches!(
                action,
                Implementation::Publish(..) | Implementation::Reconcile
            );
            let inspect = matches!(action, Implementation::Inspect);
            let cancel = matches!(action, Implementation::Cancel);
            let result = standalone::implement(ctx, rev, action).await;
            if let Err(error) = &result
                && let Some(cause) = recovery::feature_problem(*error)
            {
                recovery::note(
                    ctx,
                    |item| match item {
                        Pending::Draft(run) if draft => run.revision >= rev,
                        Pending::Implementation(run) if !draft => inspect || run.revision > rev,
                        _ => false,
                    },
                    cause,
                )
                .await;
            }
            if cancel
                && let Ok(Some(run)) = &result
                && (run.phase == feature::Phase::Launching
                    || run
                        .binding
                        .as_ref()
                        .is_some_and(|binding| binding.status == feature::AgentStatus::Running))
            {
                recovery::note(
                    ctx,
                    |item| {
                        matches!(item, Pending::Implementation(current)
                    if current.id == run.id)
                    },
                    Cause::CancelRequested,
                )
                .await;
            }
            Reply::Implementation(Box::new(result))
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
                Revision::Inspect => Some(expected.revision),
                Revision::Resume => expected.revision.0.checked_add(1).map(planning::Revision),
                Revision::Edit(_) => None,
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
