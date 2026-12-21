//! Grant exactly the displayed request. A different draft, project, saved
//! preference or role assignment needs a fresh affirmative choice.
use super::*;
use axiom_infrastructure::automation::State as Stage;

#[derive(Clone, PartialEq)]
pub(super) struct Consent {
    draft: RequestDraft,
    project: Project,
    settings: EffectiveSettings,
    pub(super) automate: bool,
}

impl Consent {
    pub(super) fn plan(draft: RequestDraft, project: Project, settings: EffectiveSettings) -> Self {
        Self {
            draft,
            project,
            settings,
            automate: false,
        }
    }

    pub(super) fn matches(
        &self,
        draft: &RequestDraft,
        project: &Project,
        settings: &EffectiveSettings,
    ) -> bool {
        self.draft == *draft
            && self.project == *project
            && self.settings == *settings
            && (!self.automate || settings.permits_feature_automation())
    }
}

#[component]
pub(super) fn OptIn(
    language: Language,
    settings: EffectiveSettings,
    checked: bool,
    disabled: bool,
    onchange: EventHandler<bool>,
) -> Element {
    use axiom_engine::settings::Limit;
    let l = language;
    let cycles = settings.limits[&Limit::RepairCycles].value;
    let attempts = settings.limits[&Limit::Attempts].value;
    rsx! {
        if settings.permits_feature_automation() {
            label {class:"plan-check plan-automation",
                input {r#type:"checkbox",id:"authorize-automation",disabled,checked,onchange:move |event|onchange.call(event.checked())}
                span {
                    {l.translated("If the first plan is approved automatically, also authorize local work, the listed checks, independent review, fixes and rechecks.","Se il primo piano viene approvato automaticamente, autorizzo anche il lavoro locale, le verifiche indicate, la revisione indipendente, le correzioni e le nuove verifiche.")}
                }
            }
            if checked {
                small {{l.translated("Default resources. No publication or merge. Closing the window keeps the engine running. Revoke in Pipeline.","Risorse predefinite. Nessuna pubblicazione o unione. Chiudendo la finestra il motore resta attivo. Revoca dalla pipeline.")}}
                small {"{l.limit(Limit::RepairCycles)} · {cycles} / {l.limit(Limit::Attempts)} · {attempts}"}
            }
        }
    }
}

fn label(l: Language, stage: Stage, repair: bool) -> &'static str {
    match stage {
        Stage::Planning => l.translated("Following the first plan", "Verifica del primo piano"),
        Stage::Executing => l.translated("Execution and checks", "Esecuzione e verifiche"),
        Stage::Reviewing if repair => l.inspection().title,
        Stage::Reviewing => l.translated(
            "Independent review and permitted fixes",
            "Revisione indipendente e correzioni autorizzate",
        ),
        Stage::Complete => l.translated(
            "Review complete. Delivery requires separate approval.",
            "Revisione completata. La consegna richiede un’autorizzazione separata.",
        ),
        Stage::Stopped => l.translated(
            "Stopped. Inspect the original run and Inbox before continuing.",
            "Interrotta. Verifica l’esecuzione originale e la posta in arrivo prima di continuare.",
        ),
        Stage::Revoked => l.translated(
            "Revoked. Already admitted work may finish.",
            "Revocata. Le attività già autorizzate possono terminare.",
        ),
    }
}

#[component]
pub(crate) fn Receipt(run: RunId, language: Language, #[props(default)] repair: bool) -> Element {
    let l = language;
    let mounted = use_mounted();
    let driver = use_context::<Signal<crate::pipeline::Driver>>();
    let mut pending = use_signal(|| false);
    let mut failure = use_signal(|| None);
    let mut state = use_resource(move || {
        crate::lifecycle::epoch();
        async move {
            let db = journal()
                .await
                .map_err(|_| axiom_engine::feature::Error::Storage)?;
            db.automation(run).await
        }
    });
    let receipt = state.read();
    let stage = match receipt.as_ref() {
        Some(Ok(Some(stage))) => *stage,
        Some(Err(error)) => {
            return rsx! {p {class:"notice",role:"alert","{l.review_error(*error)}"}};
        }
        _ => return rsx! {},
    };
    rsx! {
        div {class:"automation-receipt workspace-block","data-automation":"{stage:?}",
            div {role:"status",
                strong {
                    if repair {{l.translated("Repair automation","Automazione della correzione")}}
                    else {{l.translated("Feature automation","Automazione funzionalità")}}
                }
                p {"{label(l,stage,repair)}"}
                if stage.active() {
                    small {{l.translated("Revocation pauses new starts. Already admitted work may finish.","La revoca sospende i nuovi avvii. Le attività già autorizzate possono terminare.")}}
                }
            }
            if stage.active() {
                button {id:"revoke-automation",disabled:pending(),onclick:move |_|{
                    if *pending.peek(){return;}
                    pending.set(true);
                    let mounted=mounted.clone();
                    crate::canvas::spawn_for_tool(driver,async move{
                        let result=crate::lifecycle::effect(Command::Revoke(run)).await;
                        if !mounted.get(){return;}
                        failure.set(result.err());
                        pending.set(false);
                        state.restart();
                    });
                },{l.translated("Revoke automation","Revoca automazione")}}
            }
            if let Some(error)=failure() && stage.active() {p {class:"notice",role:"alert","{l.review_error(error)}"}}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_engine::{clarification::ProjectId, decisions::Autonomy, settings::Settings};

    #[test]
    fn planning_consent_does_not_transfer_to_automation_or_changed_intent() {
        let project = Project {
            id: ProjectId::parse("01111111-2222-4333-a444-555555555555").unwrap(),
            name: "Example".into(),
            local_t3: None,
            archived: false,
            repositories: vec![],
        };
        let mut settings = Settings::default().effective().unwrap();
        let mut draft = RequestDraft {
            brief: "Add export".into(),
            ..Default::default()
        };
        let mut consent = Consent::plan(draft.clone(), project.clone(), settings.clone());
        assert!(!consent.automate);
        consent.automate = true;
        assert!(consent.matches(&draft, &project, &settings));
        draft.references = "report.csv".into();
        assert!(!consent.matches(&draft, &project, &settings));
        draft.references.clear();
        settings.autonomy.value = Autonomy::Supervised;
        assert!(!consent.matches(&draft, &project, &settings));
        consent.settings = settings.clone();
        assert!(!consent.matches(&draft, &project, &settings));
    }
}
