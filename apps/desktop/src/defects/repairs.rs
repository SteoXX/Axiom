//! Only the visible, explicitly selected observation IDs cross IPC. The engine
//! revalidates the evidence, policy and current registration before creating a run.
use super::*;
use axiom_engine::{
    defects::{Impact, Promotion, RepairState},
    ids::OperationId,
    settings::{EffectiveSettings, Flag, Limit},
};

fn prompt(l: Language, problem: Error) -> &'static str {
    match problem {
        Error::Unavailable=>l.translated("Check the local checkout and the dedicated T3 worker pool. No direct provider is available.", "Controlla la copia locale e i worker dedicati di T3. Non sono disponibili provider diretti."),
        Error::Denied=>l.translated("Check independent review, profiles and suite coverage. Automatic repair also requires automatic plan approval, subscription routes and positive repair limits.", "Controlla revisione indipendente, profili e copertura dei test. La correzione automatica richiede anche approvazione automatica, abbonamento e limiti di correzione positivi."),
        Error::Invalid=>l.translated("Choose one relative path outside the tests and a smaller group of compatible defects.", "Scegli un percorso relativo esterno ai test e un gruppo più piccolo di difetti compatibili."),
        Error::Stale=>l.translated("The selection or base changed. Refresh and check for an existing repair before continuing.", "La selezione o la base è cambiata. Aggiorna e verifica se esiste già una correzione prima di continuare."),
        Error::Uncertain|Error::Storage=>l.translated("The repair needs attention. Inspect the linked run and its checks before taking further action.", "La correzione richiede attenzione. Esamina l’esecuzione collegata e le verifiche prima di proseguire."),
    }
}

fn permits_recovery(settings: &EffectiveSettings) -> bool {
    settings.permits_feature_automation()
        && settings.flags[&Flag::IndependentReview].value
        && settings.limits[&Limit::RepairCycles].value > 0
        && settings.limits[&Limit::Attempts].value > 0
}

fn has_extended_consent(
    automatic: bool,
    consent: Option<&EffectiveSettings>,
    current: Option<&EffectiveSettings>,
) -> bool {
    automatic
        && current.is_some_and(|settings| permits_recovery(settings) && consent == Some(settings))
}

#[component]
pub(super) fn Choose(
    project: ProjectId,
    choices: Vec<Observation>,
    language: Language,
    open: EventHandler<RunId>,
    changed: EventHandler<()>,
) -> Element {
    let l = language;
    let tr = move |a, b| l.translated(a, b);
    let mut selected = use_signal(BTreeSet::<OperationId>::new);
    let mut scope = use_signal(String::new);
    let mut automatic = use_signal(|| false);
    let mut recovery_consent = use_signal(|| None::<EffectiveSettings>);
    let settings = use_resource(move || {
        crate::lifecycle::epoch();
        async move {
            journal()
                .await
                .ok()?
                .settings(project)
                .await
                .ok()?
                .effective()
                .ok()
        }
    });
    let config = settings.read();
    let recovery_settings = config
        .as_ref()
        .and_then(Option::as_ref)
        .filter(|s| permits_recovery(s));
    let extended = has_extended_consent(
        automatic(),
        recovery_consent.read().as_ref(),
        recovery_settings,
    );
    let mut impact = use_signal(|| Impact::Uncertain);
    let mut busy = use_signal(|| false);
    let mut problem = use_signal(|| None);
    let visible: Vec<_> = choices.iter().filter(|row| row.selectable()).collect();
    let picked: Vec<_> = visible
        .iter()
        .copied()
        .filter(|row| selected.read().contains(&row.operation))
        .collect();
    let n = picked.len();
    let first = picked.first().copied();
    let compatible = |row: &Observation| {
        first.is_none_or(|head| {
            head.probe.repository == row.probe.repository && head.base == row.base
        })
    };
    let ids = picked.iter().map(|r| r.operation).collect::<Vec<_>>();
    let safe = n > 0
        && n <= Promotion::MAX
        && n == selected.read().len()
        && picked
            .iter()
            .all(|row| compatible(row) && (!automatic() || row.automatic_severity()))
        && !matches!(scope.read().trim(), "" | ".");
    let start = move |_| {
        if *busy.peek() || !safe {
            return;
        }
        let auto = automatic();
        let selection = Promotion {
            project,
            operations: ids.clone(),
            write: scope.read().trim().to_owned(),
            automatic: auto,
            impact: impact(),
        };
        let current = settings.peek();
        let still_extended = has_extended_consent(
            auto,
            recovery_consent.peek().as_ref(),
            current.as_ref().and_then(Option::as_ref),
        );
        if extended != still_extended {
            return;
        }
        let command = if still_extended {
            let Some(consent) = recovery_consent.peek().clone() else {
                return;
            };
            Command::PromoteRecovering(selection, Box::new(consent))
        } else {
            Command::Promote(selection)
        };
        recovery_consent.set(None);
        problem.set(None);
        busy.set(true);
        spawn(async move {
            let result = match crate::lifecycle::submit(command).await {
                Ok(Reply::RepairReport(reply)) => reply,
                Err(axiom_background::Error::Paused | axiom_background::Error::Reconciling) => {
                    Err(Error::Denied)
                }
                _ => Err(Error::Uncertain),
            };
            busy.set(false);
            match result {
                Ok(run) => {
                    selected.write().clear();
                    automatic.set(false);
                    impact.set(Impact::Uncertain);
                    scope.set(String::new());
                    if !auto {
                        open.call(run);
                    }
                }
                Err(err) => problem.set(Some(err)),
            }
            changed.call(());
        });
    };
    if visible.is_empty() && !busy() && problem().is_none() {
        return rsx! {};
    }
    rsx! {
        section {class:"repair-selection",
            if !visible.is_empty() {
                details {class:"repair-options",
                    summary {{tr("Select defects to repair","Seleziona difetti da correggere")} " · {n}"}
                    fieldset {class:"journey-checks", disabled:busy(),
                        legend {{tr("Choose up to eight confirmed defects on one repository and revision from this page.", "Scegli fino a otto difetti confermati di questa pagina sullo stesso repository e sulla stessa revisione.")}}
                        for row in visible {
                            if let Some(report)=&row.report {
                                label {key:"{row.operation}",
                                    input {r#type:"checkbox", checked:selected.read().contains(&row.operation),
                                        disabled:!compatible(row) || (!selected.read().contains(&row.operation) && n>=Promotion::MAX),
                                        onchange:{
                                            let id=row.operation;
                                            move |evt:FormEvent| {
                                                if evt.checked(){selected.write().insert(id);}else{selected.write().remove(&id);}
                                                automatic.set(false);recovery_consent.set(None);impact.set(Impact::Uncertain);
                                                problem.set(None);
                                            }
                                        }
                                    }
                                    span {strong {"{report.title}"} small {"{l.severity(report.severity)} · {repository_name(&row.probe.repository.registration.target)} · {&row.base.as_str()[..8]} · {report.scenario}"}}
                                }
                            }
                        }
                    }
                    if let Some(head)=first {
                        label {class:"repair-path",
                            {tr("Writable file or folder", "File o cartella in scrittura")} " · {repository_name(&head.probe.repository.registration.target)}"
                            input {id:"repair-prefix", placeholder:"src/checkout.rs",value:"{scope}",disabled:busy(),
                                oninput:move |event|{scope.set(event.value());automatic.set(false);recovery_consent.set(None);impact.set(Impact::Uncertain);problem.set(None);}}
                        }
                        label {class:"repair-path",
                            {tr("Impact of the change","Impatto della modifica")}
                            select {id:"repair-impact",disabled:busy(),value:"{impact():?}",onchange:move |event|{
                                automatic.set(false);
                                recovery_consent.set(None);
                                problem.set(None);
                                impact.set(match event.value().as_str(){
                                    "Routine"=>Impact::Routine, "SharedContract"=>Impact::SharedContract,
                                    "ConsequentialData"=>Impact::ConsequentialData, "Both"=>Impact::Both,_=>Impact::Uncertain
                                });
                            },
                                for (value,label) in [
                                    (Impact::Uncertain,tr("Unknown · require approval","Incerto · richiedi approvazione")),
                                    (Impact::Routine,tr("Local change only","Solo modifica locale")),
                                    (Impact::SharedContract,tr("Shared contract","Contratto condiviso")),
                                    (Impact::ConsequentialData,tr("Consequential data changes","Modifiche rilevanti ai dati")),
                                    (Impact::Both,tr("Shared contract and data changes","Contratto condiviso e modifiche ai dati"))
                                ] {
                                    option {value:"{value:?}",selected:value==impact(),"{label}"}
                                }
                            }
                        }
                        p {{tr("T3 may have full access to the checkout. Axiom rejects changes outside this path and requires all registered checks and an independent review. This action never publishes or merges.", "T3 può avere accesso completo alla copia di lavoro. Axiom rifiuta modifiche esterne al percorso e richiede tutti i test registrati e una revisione indipendente. Questa azione non pubblica né integra le modifiche.")}}
                        if picked.iter().all(|r|r.automatic_severity()) {
                            label {class:"repair-auto",
                                input {r#type:"checkbox",checked:automatic(),disabled:busy()||impact()==Impact::Uncertain,onchange:move |event|{
                                    automatic.set(event.checked());
                                    recovery_consent.set(None);
                                    problem.set(None);
                                }}
                                {tr("Authorize automatic repair and independent review via T3 Code, subject to project policy.", "Autorizza correzione automatica e revisione indipendente tramite T3 Code secondo le regole del progetto.")}
                            }
                        } else {
                            small {{tr("Low-severity selections require manual approval.", "Le selezioni con gravità bassa richiedono approvazione manuale.")}}
                        }
                        if automatic() && let Some(s) = recovery_settings.cloned() {
                            label {class:"repair-auto",
                                input {r#type:"checkbox", id:"authorize-verification-recovery", checked:extended,
                                    disabled:busy(), aria_describedby:"verification-recovery-limits",
                                    onchange: {
                                        let s = s.clone();
                                        move |event: FormEvent| recovery_consent.set(event.checked().then(|| s.clone()))
                                    }
                                }
                                {l.verification().opt_in}
                            }
                            small {id:"verification-recovery-limits",
                                "{l.limit(Limit::RepairCycles)} · {s.limits[&Limit::RepairCycles].value} / "
                                "{l.limit(Limit::Attempts)} · {s.limits[&Limit::Attempts].value}. "
                                "{l.verification().revoke_help}"
                            }
                        }
                        button {class:"primary",id:"start-repair",disabled:!safe||busy(),onclick:start,
                            {if extended {tr("Repair with recovery","Correggi con recupero")}
                            else if automatic(){tr("Repair and review","Correggi e revisiona")}
                            else{tr("Prepare plan for approval","Prepara piano da approvare")}} " · {n}"
                        }
                    }
                }
            }
            if busy(){p {role:"status",{tr("Following the repair in Runs…", "Correzione in corso in Esecuzioni…")}}}
            if let Some(err)=problem(){p {class:"notice",role:"alert","{prompt(l,err)}"}}
        }
    }
}

#[component]
pub(super) fn Progress(
    run: RunId,
    operation: OperationId,
    language: Language,
    open: EventHandler<RunId>,
    track: EventHandler<RunId>,
) -> Element {
    let l = language;
    let source = use_resource(move || {
        crate::lifecycle::epoch();
        async move {
            journal()
                .await
                .map_err(|_| Error::Storage)?
                .repair_state(run, operation)
                .await
        }
    });
    let result = source.read();
    let stage = result.as_ref().and_then(|r| r.as_ref().ok());
    let label = match stage {
        Some(RepairState::Historical) => l.translated(
            "New observation · Previous repair is historical",
            "Nuova osservazione · Correzione precedente in cronologia",
        ),
        Some(RepairState::Reconcile(_)) => l.translated(
            "Check original operation in Runs or Inbox",
            "Controlla l’operazione originale in Esecuzioni o Posta in arrivo",
        ),
        Some(RepairState::Approval) => l.translated(
            "Selected · Awaiting approval",
            "Selezionato · In attesa di approvazione",
        ),
        Some(RepairState::Queued) => l.translated("Repair queued", "Correzione in coda"),
        Some(RepairState::Running) => l.translated("Repair in progress", "Correzione in corso"),
        Some(RepairState::Reviewing) => {
            l.translated("Independent review", "Revisione indipendente")
        }
        Some(RepairState::Verified(_)) => l.translated(
            "Fixed · Verified and reviewed",
            "Risolto · Verificato e revisionato",
        ),
        Some(RepairState::NeedsAction) => {
            l.translated("Repair needs attention", "Correzione da esaminare")
        }
        None if result.is_none() => l.catalog().loading,
        None => l.translated("Check repair status", "Controlla lo stato della correzione"),
    };
    let approval = matches!(stage, Some(RepairState::Approval));
    rsx! {
        div {class:"repair-progress","data-verified":matches!(stage,Some(RepairState::Verified(_))).to_string(),
            strong {"{label}"}
            if let Some(RepairState::Reconcile(op))=stage {code {title:"{op}", "{op}"}}
            if let Some(RepairState::Verified(sha))=stage {code {title:"{sha}", "{&sha.as_str()[..12]}"}}
            button {class:"text-link",onclick:move |_|if approval {open.call(run)}else{track.call(run)},
                {if approval {l.translated("Open plan","Apri piano")}else{l.translated("Open run","Apri esecuzione")}} " →"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_engine::settings::Settings;

    #[test]
    fn one_shot_and_changed_policy_require_fresh_recovery_consent() {
        let baseline = Settings::default().effective().unwrap();
        assert!(permits_recovery(&baseline));
        assert!(!has_extended_consent(true, None, Some(&baseline)));
        assert!(!has_extended_consent(
            false,
            Some(&baseline),
            Some(&baseline)
        ));
        assert!(has_extended_consent(true, Some(&baseline), Some(&baseline)));
        let mut changed = baseline.clone();
        changed.revision += 1;
        assert!(!has_extended_consent(true, Some(&baseline), Some(&changed)));
        changed.limits.get_mut(&Limit::RepairCycles).unwrap().value = 0;
        assert!(!has_extended_consent(true, Some(&changed), Some(&changed)));
        changed = baseline.clone();
        changed
            .flags
            .get_mut(&Flag::IndependentReview)
            .unwrap()
            .value = false;
        assert!(!permits_recovery(&changed));
    }
}
