use super::{Action, Activity, View, begin, problem};
use crate::{canvas::WorkspaceView, discovery::Report, messages::Language};
use axiom_engine::{
    delivery::{State, Target},
    feature::Run,
    implementation::CommitId,
};
use dioxus::prelude::*;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Authorization {
    pub revision: i64,
    pub head: CommitId,
    pub target: Target,
    branch: String,
    criteria: String,
}

impl Authorization {
    fn new(run: &Run, target: Target) -> Option<Self> {
        if run.delivery.is_some() || run.branch == target.base() {
            return None;
        }
        Some(Self {
            revision: run.revision,
            head: run.verified_head()?.clone(),
            target,
            branch: run.branch.clone(),
            criteria: run.implementation.as_ref()?.request.criteria.clone(),
        })
    }

    pub(super) fn matches(&self, run: &Run) -> bool {
        run.delivery.is_none()
            && run.revision == self.revision
            && run.branch == self.branch
            && run.verified_head() == Some(&self.head)
            && run
                .implementation
                .as_ref()
                .is_some_and(|task| task.request.criteria == self.criteria)
    }
}

struct Draft {
    repository: String,
    base: String,
    title: String,
    note: String,
    approval: Option<Authorization>,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            repository: String::new(),
            base: "main".to_owned(),
            title: String::new(),
            note: String::new(),
            approval: None,
        }
    }
}

impl Draft {
    fn proposal(&self, run: &Run) -> Option<Authorization> {
        let target = Target::parse(&self.repository, &self.base, &self.title)
            .ok()?
            .with_note(&self.note)
            .ok()?;
        Authorization::new(run, target)
    }

    fn approves(&self, run: &Run, proposal: &Authorization) -> bool {
        self.approval.as_ref() == Some(proposal)
            && proposal.matches(run)
            && proposal.target.repository() == self.repository
            && proposal.target.base() == self.base
            && proposal.target.title() == self.title
            && proposal.target.note() == self.note
    }
}

#[component]
pub(super) fn DeliveryPanel(
    language: Language,
    selected: Signal<WorkspaceView>,
    discovery: Report,
    state: Signal<View>,
) -> Element {
    let mut draft = use_signal(Draft::default);
    let current = state.read();
    let Some(run) = &current.run else {
        return rsx! {};
    };
    let text = language.delivery_messages();
    if let Some(delivery) = &run.delivery {
        let revision = run.revision;
        let saved_target = &delivery.target;
        let status = match delivery.state {
            State::Pushing => text.push_unconfirmed,
            State::Creating => text.creation_unconfirmed,
            State::Open(_) => text.opened,
        };
        let status_tone = if delivery.pending() {
            "warning"
        } else {
            "verified"
        };
        return rsx! {
            section { class: "implementation-evidence delivery-panel", aria_labelledby: "delivery-heading",
                h2 { id: "delivery-heading", "{text.heading}" }
                p { role: "status", class: "delivery-status {status_tone}", id: "delivery-status", "{status}" }
                if let Some(error) = current.delivery_error {
                    p { class: "delivery-status warning", role: "status", {problem(language, error, true)} }
                }
                dl { class: "delivery-revisions",
                    dt { "{text.repository}" }
                    dd { code { "{saved_target.repository()}" } }
                    dt { "{text.base}" }
                    dd { code { "{saved_target.base()}" } }
                    dt { "{text.title}" }
                    dd { "{saved_target.title()}" }
                    if !saved_target.note().is_empty() {
                        dt { "{text.note}" }
                        dd { "{saved_target.note()}" }
                    }
                    dt { "{text.head_branch}" }
                    dd { code { "{run.branch}" } }
                    dt { "{text.head_commit}" }
                    dd { code { "{delivery.head}" } }
                }
                if let Some(url) = delivery.url() {
                    code { id: "delivery-url", "{url}" }
                } else {
                    p { id: "delivery-pending-help", "{text.pending_help}" }
                    button { id: "delivery-reconcile", disabled: !current.can_reconcile(revision) || !current.accepts_delivery(),
                        aria_describedby: "delivery-pending-help",
                        onclick: move |_| begin(selected, state, discovery, Action::ReconcileDelivery(revision)),
                        "{text.reconcile}"
                    }
                }
            }
        };
    }

    let Some(head) = current.publishable_run().and_then(Run::verified_head) else {
        return rsx! {};
    };
    let form = draft.read();
    let proposal = form.proposal(run);
    let approved = proposal
        .as_ref()
        .is_some_and(|proposal| form.approves(run, proposal));
    let invalid = proposal.is_none()
        && !form.repository.is_empty()
        && !form.base.is_empty()
        && !form.title.is_empty();
    let confirmation = proposal.clone();
    let submitting =
        current.activity == Some(Activity::Publishing) || current.queued_delivery.is_some();
    let allowed = current.accepts_delivery() && approved;
    rsx! {
        section { class: "implementation-evidence delivery-panel", aria_labelledby: "delivery-heading",
            h2 { id: "delivery-heading", "{text.heading}" }
            if let Some(error) = current.delivery_error {
                p { class: "delivery-status warning", role: "status", {problem(language, error, false)} }
            }
            dl { class: "delivery-revisions",
                dt { "{text.head_branch}" }
                dd { code { "{run.branch}" } }
                dt { "{text.head_commit}" }
                dd { code { id: "delivery-head", "{head}" } }
            }
            form { class: "implementation-form",
                onsubmit: move |event| {
                    event.prevent_default();
                    let Some(proposal) = &proposal else { return };
                    let current = state.peek();
                    if !current.accepts_delivery()
                        || !current.publishable_run().is_some_and(|run| draft.peek().approves(run, proposal))
                    {
                        return;
                    }
                    drop(current);
                    draft.write().approval = None;
                    begin(selected, state, discovery, Action::Publish(proposal.clone()));
                },
                label { r#for: "delivery-repository", "{text.repository}" }
                input { id: "delivery-repository", value: "{form.repository}", disabled: submitting, required: true,
                    oninput: move |event| {
                        let mut form = draft.write();
                        form.repository = event.value();
                        form.approval = None;
                    }
                }
                label { r#for: "delivery-base", "{text.base}" }
                input { id: "delivery-base", value: "{form.base}", disabled: submitting, required: true,
                    oninput: move |event| {
                        let mut form = draft.write();
                        form.base = event.value();
                        form.approval = None;
                    }
                }
                label { r#for: "delivery-title", "{text.title}" }
                input { id: "delivery-title", value: "{form.title}", disabled: submitting, required: true,
                    oninput: move |event| {
                        let mut form = draft.write();
                        form.title = event.value();
                        form.approval = None;
                    }
                }
                label { r#for: "delivery-note", "{text.note}" }
                textarea { id: "delivery-note", rows: 3, initial_value: "{form.note}", disabled: submitting,
                    oninput: move |event| {
                        let mut form = draft.write();
                        form.note = event.value();
                        form.approval = None;
                    }
                }
                if invalid {
                    small { class: "implementation-warning", role: "status", "{text.invalid_fields}" }
                }
                label { class: "delivery-authorization",
                    input { id: "delivery-confirm", r#type: "checkbox", checked: approved, disabled: submitting || confirmation.is_none(),
                        onchange: move |event| {
                            let mut form = draft.write();
                            form.approval = confirmation.clone().filter(|proposal| {
                                event.checked() && state.peek().publishable_run()
                                    .is_some_and(|run| form.proposal(run).as_ref() == Some(proposal))
                            });
                        }
                    }
                    small { "{text.authorization}" }
                }
                button { class: "primary", id: "delivery-publish", r#type: "submit", disabled: !allowed,
                    "{text.publish}"
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::implementation::tests::{finished_run, task};
    use axiom_engine::{delivery::Delivery, implementation::Stage};

    fn new_draft() -> Draft {
        Draft {
            repository: "fixture/synthetic".into(),
            title: "Test a verified change".into(),
            ..Draft::default()
        }
    }

    #[test]
    fn background_read_keeps_one_delivery_action_available_and_rechecks_afterwards() {
        let run = finished_run(task(Stage::Passed, Some(0)));
        let proposal = new_draft().proposal(&run).unwrap();
        let mut view = View::default();
        view.observe(Some(run.clone()));
        view.activity = Some(Activity::Inspecting);
        assert!(view.accepts_delivery());
        view.queued_delivery = Some(Action::Publish(proposal.clone()));
        assert!(!view.accepts_delivery());
        let mut stale = run;
        stale.implementation.as_mut().unwrap().stage = Stage::Stale;
        view.observe(Some(stale));
        assert!(view.publishable_run().is_none());
        assert!(!proposal.matches(view.run.as_ref().unwrap()));
    }

    #[test]
    fn approval_is_scoped_to_the_visible_revision_destination_and_criteria() {
        let run = finished_run(task(Stage::Passed, Some(0)));
        let mut draft = new_draft();
        let proposal = draft.proposal(&run).unwrap();
        assert!(!draft.approves(&run, &proposal));
        draft.approval = Some(proposal.clone());
        assert!(draft.approves(&run.clone(), &proposal));

        let mut changed = run.clone();
        changed.revision += 1;
        assert!(!draft.approves(&changed, &proposal));
        changed.revision = run.revision;
        let implementation = changed.implementation.as_mut().unwrap();
        implementation
            .request
            .criteria
            .push_str(" and another behavior");
        assert!(!draft.approves(&changed, &proposal));

        let mut changed = run.clone();
        changed.branch = "axiom/moved".into();
        assert!(!draft.approves(&changed, &proposal));

        let mut changed = run.clone();
        changed
            .implementation
            .as_mut()
            .unwrap()
            .candidate
            .as_mut()
            .unwrap()
            .sha = CommitId::try_from("b".repeat(40)).unwrap();
        assert!(!draft.approves(&changed, &proposal));
        draft.note = "Reproduce the check".into();
        assert!(!draft.approves(&run, &proposal));
        draft.note.clear();
        draft.base = "other".into();
        assert!(!draft.approves(&run, &proposal));
    }

    #[test]
    fn a_saved_delivery_allows_only_explicit_reconciliation_of_its_pending_revision() {
        let mut run = finished_run(task(Stage::Passed, Some(0)));
        let proposal = new_draft().proposal(&run).unwrap();
        let delivery = Delivery {
            target: proposal.target.clone(),
            head: proposal.head.clone(),
            state: State::Creating,
        };
        run.delivery = Some(delivery.clone());
        let mut view = View::default();
        view.observe(Some(run.clone()));
        assert!(!proposal.matches(&run));
        assert!(view.publishable_run().is_none());
        assert!(view.can_reconcile(run.revision));
        assert!(!view.can_reconcile(run.revision - 1));

        run.delivery = Some(Delivery {
            state: State::Open(std::num::NonZeroU64::new(42).unwrap()),
            ..delivery
        });
        view.observe(Some(run.clone()));
        assert!(view.publishable_run().is_none());
        assert!(!view.can_reconcile(run.revision));
        assert_eq!(
            run.delivery.unwrap().url().as_deref(),
            Some("https://github.com/fixture/synthetic/pull/42")
        );
    }
}
