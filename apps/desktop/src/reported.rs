//! Reproduction is a local check. Only a separate, explicit action can
//! turn one saved observation into a proposal for a scoped repair.
use crate::{lifecycle::submit, messages::Language};
use axiom_background::workflows::{Command, Reply};
use axiom_engine::{
    catalog::{Project, Target},
    defects::{Error, Observation, Outcome, Probe, Report, Source},
    ids::RunId,
    inspection::Severity,
};
use dioxus::prelude::*;

fn feedback(language: Language, problem: Error) -> &'static str {
    let tr = |a, b| language.translated(a, b);
    match problem {
        Error::Invalid => tr(
            "Check the fields and shorten long entries. Choose a relative path that excludes test scripts.",
            "Verifica i campi e abbrevia le voci lunghe. Scegli un percorso relativo che escluda gli script di test.",
        ),
        Error::Denied => tr(
            "Check the registered commands and engine status. Repairs need a local T3 project, independent review and a separate suite command.",
            "Controlla i comandi registrati e lo stato del motore. Servono un progetto T3 locale, la revisione indipendente e un comando separato per la suite.",
        ),
        Error::Stale => tr(
            "Refresh the results. Check for an existing repair or changes to the base or registration.",
            "Aggiorna i risultati. Verifica se esiste già una correzione o se la base o la registrazione sono cambiate.",
        ),
        Error::Unavailable => tr(
            "Check that the local repository, branch and test executable are available.",
            "Verifica che il repository locale, il ramo e il comando di test siano disponibili.",
        ),
        Error::Storage | Error::Uncertain => tr(
            "Outcome unknown. Inspect saved results and check that the original process has stopped before trying again.",
            "Esito sconosciuto. Controlla i risultati salvati e verifica che il processo originale sia terminato prima di riprovare.",
        ),
    }
}

fn request_evidence(language: Language) -> &'static str {
    language.translated("The failure was not confirmed twice. Please provide the exact failing input, environment and full assertion line. No repair was started.", "Errore non confermato due volte. Fornisci i dati esatti, l’ambiente e la riga completa dell’asserzione fallita. Nessuna correzione avviata.")
}

#[component]
pub(crate) fn ReportForm(
    project: Project,
    language: Language,
    changed: EventHandler<()>,
) -> Element {
    let tr = move |a, b| language.translated(a, b);
    let mut report = use_signal(|| Report {
        scenario: String::new(),
        title: String::new(),
        description: String::new(),
        severity: Severity::Medium,
        impact: String::new(),
        steps: String::new(),
        expected: String::new(),
        observed: String::new(),
        environment: String::new(),
        evidence: String::new(),
    });
    let mut line = use_signal(String::new);
    let mut selected = use_signal(|| None);
    let mut busy = use_signal(|| false);
    let mut result = use_signal(|| None);
    let commands = project
        .repositories
        .iter()
        .filter(|repo| matches!(repo.registration.target, Target::Local(_)))
        .flat_map(|repo| {
            repo.registration
                .checks
                .iter()
                .map(move |cmd| (repo.clone(), cmd.clone()))
                .chain(std::iter::once((repo.clone(), String::new())))
        })
        .collect::<Vec<_>>();
    let choice = commands
        .iter()
        .position(|c| Some(c) == selected.read().as_ref());
    let saved_only = choice.is_some_and(|i| commands[i].1.is_empty());
    let ready = choice.is_some()
        && report.read().valid()
        && (saved_only || line.read().is_empty() || !line.read().trim().is_empty());
    let options = commands.clone();
    let levels = [
        Severity::Low,
        Severity::Medium,
        Severity::High,
        Severity::Critical,
    ];
    rsx! {
        style {{include_str!("reported.css")}}
        details { class:"bug-report",
            summary {{tr("Report a bug", "Segnala un bug")}}
            if commands.is_empty() {
                p {{tr("Attach a local repository with a registered regression check in Projects.", "Collega un repository locale con un test di regressione registrato in Progetti.")}}
            } else {
                fieldset {class:"bug-fields", disabled:busy(), oninput:move |_|result.set(None),
                    small {class:"bug-wide",{tr("Complete all required fields. Expected and observed results must differ.", "Compila i campi obbligatori. Il risultato atteso deve essere diverso da quello osservato.")}}
                    label {{tr("Title", "Titolo")}
                        input {id:"bug-title", maxlength:240, oninput:move |e| report.write().title=e.value()}
                    }
                    label {{tr("Scenario ID", "ID scenario")}
                        input {id:"bug-scenario", placeholder:"checkout.total", maxlength:128, oninput:move |e| report.write().scenario=e.value()}
                        small {{tr("Reuse the ID for repeats. Use A–Z, a–z, 0–9 or . _ / -", "Riusa l’ID per le ripetizioni. Usa A–Z, a–z, 0–9 o . _ / -")}}
                    }
                    label {{tr("Description", "Descrizione")}
                        textarea {id:"bug-description",rows:2,oninput:move |e| report.write().description=e.value()}
                    }
                    label {{tr("Steps and inputs", "Passaggi e dati di ingresso")}
                        textarea {id:"bug-steps",rows:2,oninput:move |e| report.write().steps=e.value()}
                    }
                    label {{tr("Expected result", "Risultato atteso")}
                        textarea {id:"bug-expected",rows:2,oninput:move |e| report.write().expected=e.value()}
                    }
                    label {{tr("Observed result", "Risultato osservato")}
                        textarea {id:"bug-observed",rows:2,oninput:move |e| report.write().observed=e.value()}
                    }
                    label {{tr("Environment", "Ambiente")}
                        input {id:"bug-environment",oninput:move |e| report.write().environment=e.value()}
                    }
                    label {{tr("Evidence (optional)", "Prove (facoltative)")}
                        input {id:"bug-evidence",oninput:move |e| report.write().evidence=e.value()}
                    }
                    label {{tr("Impact", "Impatto")}
                        input {id:"bug-impact",oninput:move |e| report.write().impact=e.value()}
                    }
                    label {{tr("Severity", "Gravità")}
                        select {id:"bug-severity", onchange:move |e| {
                            if let Some(level) = e.value().parse::<usize>().ok().and_then(|i| levels.get(i)) {
                                report.write().severity = *level;
                            }
                        },
                            for (i, level) in levels.into_iter().enumerate() {
                                option {value:"{i}",selected:report.read().severity==level,"{language.severity(level)}"}
                            }
                        }
                    }
                    label {class:"bug-wide",{tr("Repository, base and verification", "Repository, base e verifica")}
                        select {id:"bug-regression",onchange:move |e| {
                            selected.set(e.value().parse::<usize>().ok().and_then(|i| options.get(i)).cloned());
                            result.set(None);
                        },
                            option {value:"",selected:choice.is_none(),{tr("Choose how to verify", "Scegli come verificare")}}
                            for (i,(repo,cmd)) in commands.iter().enumerate() {
                                option {value:"{i}",selected:choice==Some(i),"{crate::planning::repository_label(repo)} · {repo.registration.base} · "
                                    if cmd.is_empty() {{tr("Save without a test", "Salva senza test")}} else {"{cmd}"}
                                }
                            }
                        }
                    }
                    if saved_only {
                        small {class:"bug-wide",{tr("This report will remain unconfirmed until you provide a reproducible check.", "La segnalazione resterà da confermare finché non fornirai una verifica riproducibile.")}}
                    } else {
                    label {class:"bug-wide",{tr("Exact failure line from the assertion (exit 1)", "Riga esatta dell’asserzione fallita (uscita 1)")}
                        input {id:"bug-failure",oninput:move |e| line.set(e.value())}
                        if line.read().trim().is_empty() {
                            small {{tr("Leave blank to create a regression test from the command output. It must exit 0 and print exactly the observed result twice, then the expected result after repair.", "Lascia vuoto per creare un test dall’output del comando. Deve terminare con codice 0 e stampare esattamente il risultato osservato due volte, poi quello atteso dopo la correzione.")}}
                        }
                    }
                    small {class:"bug-wide",{tr("Run only trusted commands with synthetic data. The check runs with your permissions in up to two clean copies of the committed base. No agent starts.", "Usa solo comandi fidati e dati sintetici. Il test usa i tuoi permessi su un massimo di due copie pulite della base registrata in Git. Nessun agente viene avviato.")}}
                    }
                    button {class:"primary",id:"bug-reproduce",disabled:!ready||busy(),onclick:move |_|{
                        if *busy.peek() || !ready { return; }
                        let Some((repository,command))=selected() else { return };
                        let probe = Probe { project:project.id, repository, command, source:Source::Reported { report:Box::new(report()),failure_line:if saved_only {String::new()}else{line()} } };
                        busy.set(true);
                        result.set(None);
                        spawn(async move {
                            let outcome = match submit(Command::Report(Box::new(probe))).await {
                                Ok(Reply::Report(value)) => value,
                                Err(axiom_background::Error::Paused) => Err(Error::Denied),
                                _ => Err(Error::Uncertain),
                            };
                            result.set(Some(outcome));
                            busy.set(false);
                            changed.call(());
                        });
                    },{if busy(){tr("Checking…","Verifica in corso…")} else if saved_only {tr("Save report","Salva segnalazione")} else {tr("Run regression","Esegui regressione")}}}
                    if let Some(outcome)=result(){
                        p {class:"bug-wide",role:"status",{match outcome {
                            Ok(Outcome::Confirmed)=>tr("Confirmed twice. Review the saved evidence below.", "Confermato due volte. Esamina le prove salvate qui sotto."),
                            Ok(_) if saved_only =>tr("Saved without running checks.", "Salvata senza eseguire verifiche."),
                            Ok(_)=>request_evidence(language),
                            Err(problem)=>feedback(language,problem),
                        }}}
                    }
                }
            }
        }
    }
}

#[component]
pub(crate) fn RepairReport(
    observation: Observation,
    language: Language,
    open: EventHandler<RunId>,
) -> Element {
    let tr = move |a, b| language.translated(a, b);
    let mut write = use_signal(String::new);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| None);
    if !matches!(observation.probe.source, Source::Reported { .. }) {
        return rsx! {};
    }
    if observation.outcome != Outcome::Confirmed {
        return rsx! {p {{request_evidence(language)}}};
    }
    if let Some(run) = observation.repair {
        return rsx! {button {onclick:move |_|open.call(run),{tr("Open repair plan", "Apri piano di correzione")}}};
    }
    let project = observation.probe.project;
    let operation = observation.operation;
    rsx! {
        details {class:"bug-report",
            summary {{tr("Prepare a repair", "Prepara una correzione")}}
            fieldset {class:"bug-fields", disabled:busy(),
                small {class:"bug-wide",{tr("T3 may have full access to the checkout. Axiom rejects changes outside the selected path. The fixed plan requires approval before execution. It includes all registered checks and requires independent review.", "T3 può avere accesso completo alla copia di lavoro. Axiom rifiuta le modifiche esterne al percorso selezionato. Il piano fisso richiede l’approvazione prima dell’esecuzione. Include tutti i test registrati e richiede una revisione indipendente.")}}
                label {class:"bug-wide",{tr("One writable file or folder", "Un file o una cartella in scrittura")}
                    input {placeholder:"src/checkout.rs",oninput:move |e|write.set(e.value())}
                }
                button {disabled:busy()||matches!(write.read().trim(),""|"."),onclick:move |_|{
                    if *busy.peek(){return;}
                    let scope=write.read().trim().to_owned();
                    busy.set(true);
                    error.set(None);
                    spawn(async move {
                        let outcome=match submit(Command::RepairReport(project,operation,scope)).await {
                            Ok(Reply::RepairReport(value))=>value,
                            Err(axiom_background::Error::Paused)=>Err(Error::Denied),
                            _=>Err(Error::Uncertain),
                        };
                        busy.set(false);
                        match outcome {
                            Ok(run)=>open.call(run),
                            Err(problem)=>error.set(Some(problem)),
                        }
                    });
                },{tr("Create scoped plan","Crea piano mirato")}}
                if let Some(problem)=error(){p {role:"alert",class:"bug-wide",{feedback(language,problem)}}}
            }
        }
    }
}

/// Translate the presentation copy only. Approval always receives the
/// persisted generation with the original user-provided text intact.
pub(crate) fn localized_plan(
    generation: &axiom_engine::planning::Generation,
    language: Language,
) -> Option<axiom_engine::planning::review::Plan> {
    use axiom_engine::planning::Role;
    let original = generation.plan()?;
    if language == Language::English {
        return None;
    }
    if original.repair.is_none() {
        if !original
            .tasks
            .iter()
            .any(|task| original.generated(&task.id))
        {
            return None;
        }
        let mut plan = original.clone();
        for task in &mut plan.tasks {
            if original.generated(&task.id) {
                task.title = language.profile_control_title(&task.id).into();
                task.objective = if original.has_setup(&task.id) {
                    "Esegui i prerequisiti e verifica i criteri previsti nella stessa copia."
                } else {
                    "Esegui i controlli approvati separatamente dalle verifiche dei criteri."
                }
                .into();
                task.outputs = vec!["Ricevute di verifica".into()];
            }
        }
        return Some(plan);
    }
    let mut plan = original.clone();
    plan.rationale = "Errore riprodotto due volte sulla revisione indicata. Ripeti la verifica e l’intera suite prima della revisione indipendente.".into();
    for task in &mut plan.tasks {
        match task.role {
            Role::Verifier => {
                task.title = "Verifica la correzione integrata".into();
                task.objective = "Esegui il test di regressione originale e tutte le verifiche registrate sulla versione candidata.".into();
                task.outputs =
                    vec!["Risultati delle verifiche per la revisione indipendente".into()];
            }
            Role::Developer => {
                task.outputs =
                    vec!["Correzione minima con le asserzioni di regressione invariate".into()];
            }
            _ => {}
        }
    }
    Some(plan)
}
