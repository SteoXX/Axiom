use crate::{inbox::RunTarget, messages::Language, profile_path};
use axiom_background::workflows::Command;
use axiom_engine::{clarification::ProjectId, feature::Error, ids::OperationId};
use axiom_infrastructure::verification::{Block, Failure, Recovery, Stage};
use dioxus::prelude::*;

pub(crate) fn use_inbox(project: Option<ProjectId>) -> Resource<Result<Vec<Recovery>, Error>> {
    use_resource(move || {
        crate::lifecycle::epoch();
        async move {
            crate::open_journal(&profile_path().ok_or(Error::Storage)?)
                .await
                .map_err(|_| Error::Storage)?
                .verification_inbox(project)
                .await
        }
    })
}

pub(crate) fn pending_count(rows: &[Recovery], project: Option<ProjectId>) -> usize {
    rows.iter()
        .filter(|r| project.is_none_or(|id| id == r.project) && r.needs_decision())
        .count()
}

// A fresh diagnostic and a new authorization must identify the same failed
// operation. A missing operation or revision never produces an action.
fn authorizable_operation(view: &Recovery) -> Option<OperationId> {
    if !view.can_authorize || view.sha.is_none() || view.write_scope.is_empty() {
        return None;
    }
    view.operation
}

// The Canvas driver owns the pending request and reply across navigation.
// The failed operation uniquely identifies the underlying journal receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Submission {
    Pending,
    Settled(Result<(), Error>),
    Checking(axiom_engine::clarification::Error),
}

impl Submission {
    fn locked(self) -> bool {
        !matches!(self, Self::Settled(Err(Error::Busy)))
    }

    fn result(self) -> Option<Result<(), Error>> {
        match self {
            Self::Pending => None,
            Self::Settled(reply) => Some(reply),
            Self::Checking(cause) => Some(Err(Error::Provider(cause))),
        }
    }
}

impl super::Driver {
    fn recovery_submission(&self, view: &Recovery) -> Option<Submission> {
        // The operation still owns its feedback when the checkout goes stale.
        self.recoveries.get(&view.operation?).copied()
    }

    fn mark_worker_recheck_started(&mut self, id: OperationId) {
        if let Some(entry) = self.recoveries.get_mut(&id)
            && let Submission::Settled(Err(Error::Provider(reason))) = *entry
        {
            *entry = Submission::Checking(reason);
        }
    }
}

#[component]
pub(crate) fn Panel(
    language: Language,
    view: Recovery,
    disabled: bool,
    discovery: crate::discovery::Report,
    #[props(default)] open_run: Option<EventHandler<RunTarget>>,
) -> Element {
    let labels = language.verification();
    let review = language.inspection();
    let mut driver = use_context::<Signal<super::Driver>>();
    let operation = authorizable_operation(&view);
    let submission = driver.read().recovery_submission(&view);
    let pending = matches!(submission, Some(Submission::Pending));
    let outcome = submission.and_then(Submission::result);
    let status = crate::lifecycle::status();
    let paused = status
        .read()
        .as_ref()
        .is_none_or(|s| s.paused || s.reconciling);
    let online = crate::workspace::ready(discovery);
    let ready = crate::setup::worker_ready();
    let checking = discovery.read().is_none();
    let qualified = online && ready && !checking;
    use_effect(use_reactive(
        (&qualified, &operation),
        move |(qualified, operation)| {
            if qualified
                && let Some(id) = operation
                && matches!(
                    driver.peek().recoveries.get(&id),
                    Some(Submission::Checking(_))
                )
            {
                driver.write().recoveries.remove(&id);
            }
        },
    ));
    let unavailable = disabled || checking || paused || pending;
    let disabled = unavailable || !qualified || submission.is_some_and(Submission::locked);
    let run = view.run;
    let case = language.verification_stage(view.stage);
    let receipt = view.receipt();
    let cycles_remaining = view.cycle_limit.saturating_sub(view.cycles);
    let attempts_remaining = view.attempt_limit.saturating_sub(view.attempts);
    let target = RunTarget {
        project: view.project,
        run,
        task: view.task.clone(),
    };
    let failed = matches!(
        view.stage,
        Stage::Failed | Stage::Intervention | Stage::Exhausted
    );
    rsx! {
        section {class:"workspace-block verification-panel", aria_label:labels.title,
            "data-verification-stage":"{view.stage:?}", "data-verification-run":"{run}",
            div {class:"review-heading",
                strong {"{labels.title}"}
                span {role:"status", class:failed.then_some("notice"), "{case}"}
            }
            if let Some(failure)=view.failure {
                p {class:"notice","{language.verification_failure(failure)}"}
            }
            if let Some(reason)=view.blocked && reason!=Block::Budget {
                p {class:"notice","{language.verification_block(reason)}"}
            }
            if let Some(sha)=&view.sha {
                p {small {"{labels.retained}"} code {"{sha}"}}
            }
            if failed || matches!(view.stage, Stage::CorrectionPlanned | Stage::Correcting) {
                div {class:"review-heading review-budget", aria_label:labels.limits,
                    span {"{review.cycles} · {view.cycles} / {view.cycle_limit} {labels.used}, {cycles_remaining} {labels.remaining}"}
                    if view.failure==Some(Failure::Transient) {
                        span {"{labels.verifier_attempts} · {view.attempts} / {view.attempt_limit} {labels.used}, {attempts_remaining} {labels.remaining}"}
                    }
                }
            }
            if !view.checks.is_empty() {
                details {open:failed,
                    summary {"{language.workspace().checks} · {view.checks.len()}"}
                    ul {
                        for (index,check) in view.checks.iter().enumerate() {
                            li {key:"{index}",
                                strong {"{check.criterion.as_deref().unwrap_or(labels.control)} · {language.verification_result(check.result)}"}
                                if let Some(claim)=check.claim {
                                    small {"{language.worker_claim(claim)}"}
                                }
                                if let Some(used)=check.attempts {
                                    small {"{review.attempts} · {used} / {view.attempt_limit} {labels.used}, " {view.attempt_limit.saturating_sub(used).to_string()} " {labels.remaining}"}
                                }
                                div {class:"receipt",
                                    code {"{check.command}"}
                                    if let Some(e)=&check.evidence {
                                        {crate::planning::check_evidence(language,e)}
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if operation.is_some() {
                p {"{labels.authorization}"}
                if checking {
                    small {role:"status",{super::Eligibility::checking(language)}}
                } else if !online || !ready {
                    small {role:"status","{labels.offline}"}
                }
                p {small {"{language.inbox().write}"} code { {view.write_scope.join(", ")} }}
            }
            if operation.is_some() || open_run.is_some() {
                div {class:"plan-actions",
                    if let Some(open)=open_run {
                        button {onclick:move |_|open.call(target.clone()), "{language.inbox().open_run}"}
                    }
                    if let Some(id)=operation && ((!online || !ready) || matches!(outcome,Some(Err(Error::Provider(_))))) {
                        button {"data-check-worker":"{run}",disabled:unavailable,onclick:move |_|{
                            if unavailable {return;}
                            // Refresh both server and pool diagnostics. Never submit the
                            // failed operation or clear an uncertain outcome on discovery.
                            driver.write().mark_worker_recheck_started(id);
                            crate::discovery::refresh(discovery);
                        }, "{labels.recheck}"}
                    }
                    if operation.is_some() && let Some(failure)=receipt {
                        button {class:"primary", "data-authorize-recovery":"{run}", disabled,
                            onclick:move |_|{
                                let id=failure.operation;
                                if disabled || driver.peek().recoveries.get(&id).copied().is_some_and(Submission::locked) {return;}
                                driver.write().recoveries.insert(id,Submission::Pending);
                                crate::canvas::spawn_for_tool(driver,async move {
                                    let result=crate::lifecycle::effect(Command::RecoverVerification(failure)).await;
                                    driver.write().recoveries.insert(id,Submission::Settled(result));
                                });
                            },
                            "{labels.authorize}"
                        }
                    }
                }
            }
            if pending {p {role:"status","{labels.submitting}"}}
            else if let Some(result)=outcome {
                match result{
                    Ok(())=>rsx!{p {role:"status","{labels.accepted}"}},
                    Err(Error::Uncertain)=>rsx!{p {role:"alert",class:"notice","{labels.action_error}"}},
                    Err(cause)=>rsx!{p {role:"alert",class:"notice","{language.review_error(cause)}"}},
                }
            }
        }
    }
}

#[test]
fn contextual_consent_requires_an_eligible_retained_candidate() {
    use axiom_engine::clarification::Error as Provider;
    assert!(Submission::Pending.locked());
    for cause in [
        Provider::Unavailable,
        Provider::Timeout,
        Provider::ProjectAmbiguous,
    ] {
        let rejected = Submission::Settled(Err(Error::Provider(cause)));
        let checking = Submission::Checking(cause);
        assert!(rejected.locked() && checking.locked());
        assert_eq!(checking.result(), rejected.result());
    }
    assert!(!Submission::Settled(Err(Error::Busy)).locked());
    assert!(Submission::Settled(Err(Error::Uncertain)).locked());
    assert!(Submission::Settled(Ok(())).locked());

    let operation = OperationId::new();
    let mut view = Recovery {
        run: axiom_engine::ids::RunId::new(),
        project: ProjectId::parse("01111111-2222-4333-a444-555555555555").unwrap(),
        sequence: 7,
        operation: Some(operation),
        task: Some("verify".to_owned().try_into().unwrap()),
        sha: Some("a".repeat(40).try_into().unwrap()),
        stage: Stage::Failed,
        checks: vec![],
        can_authorize: true,
        can_retry: false,
        cycles: 0,
        cycle_limit: 2,
        attempts: 1,
        attempt_limit: 2,
        failure: Some(Failure::Functional),
        blocked: None,
        write_scope: vec!["src".into()],
    };
    assert_eq!(authorizable_operation(&view), Some(operation));
    let mut driver = super::Driver::default();
    let rejection = Submission::Settled(Err(Error::Provider(Provider::Unavailable)));
    driver.recoveries.insert(operation, rejection);
    let actionable = view.clone();
    view.can_authorize = false;
    view.blocked = Some(Block::Stale);
    assert_eq!(authorizable_operation(&view), None);
    assert_eq!(driver.recovery_submission(&view), Some(rejection));
    let uncertain = Submission::Settled(Err(Error::Uncertain));
    driver.recoveries.insert(operation, uncertain);
    driver.mark_worker_recheck_started(operation);
    assert_eq!(driver.recovery_submission(&view), Some(uncertain));
    view.blocked = Some(Block::Revoked);
    assert_eq!(authorizable_operation(&view), None);
    let mut other = actionable.clone();
    other.project = ProjectId::parse("02222222-2222-4333-a444-555555555555").unwrap();
    other.run = axiom_engine::ids::RunId::new();
    other.can_authorize = false;
    other.can_retry = true;
    let rows = [actionable, view.clone(), other];
    assert_eq!(pending_count(&rows, None), 2);
    assert_eq!(pending_count(&rows, Some(view.project)), 1);
    assert_eq!(pending_count(&rows[1..], Some(view.project)), 0);
    view.can_authorize = true;
    view.blocked = None;
    view.operation = None;
    assert_eq!(authorizable_operation(&view), None);
    view.operation = Some(operation);
    view.sha = None;
    assert_eq!(authorizable_operation(&view), None);
}
