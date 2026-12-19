use super::*;
use axiom_engine::{
    defects::{Pending, Receipt},
    ids::{DefectId, OperationId},
};

pub(super) fn pager(l: Language, mut page: Signal<usize>, pages: usize) -> Element {
    let n = page();
    rsx! {
        if pages > 1 || n > 0 {
            div {class:"defect-pages",
                button {disabled:n==0, onclick:move |_|page.set(n.saturating_sub(1)),
                    {l.translated("Previous", "Precedente")}}
                small {role:"status", {l.translated("Page", "Pagina")} " {n+1} / {pages}"}
                button {disabled:n+1>=pages, onclick:move |_|page.set(n+1),
                    {l.translated("Next", "Successiva")}}
            }
        }
    }
}

fn status(l: Language, outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Confirmed => l.translated("Confirmed", "Confermato"),
        Outcome::NeedsEvidence => l.translated("Needs evidence", "Servono prove"),
        Outcome::Inconclusive => l.translated("Inconclusive", "Inconcludente"),
        Outcome::Passed => l.translated("Passed", "Superato"),
    }
}

fn origin(l: Language, row: &Observation) -> &'static str {
    match row.probe.source {
        Source::Journey => l.translated("Journey", "Percorso"),
        Source::Reported { .. } => l.translated("User report", "Segnalazione utente"),
    }
}

fn evidence(l: Language, row: &Observation, changed: EventHandler<()>) -> Element {
    let registration = &row.probe.repository.registration;
    rsx! {
        div {class:"defect-evidence",
            dl {
                dt {{l.translated("Repository", "Repository")}}
                dd {title:"{location(&registration.target)}", "{repository_name(&registration.target)} · {registration.base}"}
                dt {{l.translated("Revision", "Revisione")}}
                dd {code {"{row.base}"}}
                if let Some(defect)=row.defect {
                    dt {{l.translated("Defect ID", "ID difetto")}}
                    dd {code {"{defect}"}}
                }
                dt {{l.translated("Operation ID", "ID operazione")}}
                dd {code {"{row.operation}"}}
                if !row.probe.command.is_empty() {
                    dt {{l.translated("Check", "Verifica")}}
                    dd {code {"{row.probe.command}"}}
                    if let Source::Reported {failure_line, ..} = &row.probe.source {
                        dt {{l.translated("Assertion", "Asserzione")}}
                        if failure_line.is_empty() {
                            dd {{l.translated("Generated exact output comparison", "Confronto generato dell’output esatto")}}
                        } else {
                            dd {details {class:"defect-line",
                                summary {{l.translated("Exact failure line", "Riga di errore esatta")}}
                                pre {tabindex:"0","{failure_line}"}
                            }}
                        }
                    }
                }
                if let Some(report) = &row.report {
                    for (label, value) in [
                        (l.translated("Scenario", "Scenario"), &report.scenario),
                        (l.translated("Description", "Descrizione"), &report.description),
                        (l.translated("Impact", "Impatto"), &report.impact),
                        (l.translated("Environment", "Ambiente"), &report.environment),
                        (l.translated("Steps", "Passaggi"), &report.steps),
                        (l.translated("Expected", "Risultato atteso"), &report.expected),
                        (l.translated("Observed", "Risultato osservato"), &report.observed),
                        (l.translated("Evidence", "Prove"), &report.evidence),
                    ] {
                        if !value.is_empty() {
                            dt {"{label}"}
                            dd {"{value}"}
                        }
                    }
                }
            }
            if row.probe.command.is_empty() {
                p {{l.translated("Report saved without a test. Reproduction evidence is still needed.", "Segnalazione salvata senza test. Servono ancora prove di riproduzione.")}}
            } else {
                for (i, receipt) in row.receipts.iter().enumerate() {
                    Attempt {key:"{row.operation}-{i}",project:row.probe.project,operation:row.operation,
                        attempt:(i+1) as u8,receipt:receipt.clone(),language:l}
                }
                if let Some(pending)=&row.pending {
                    Recovery {key:"{row.operation}-{pending.attempt}",project:row.probe.project,operation:row.operation,
                        pending:pending.clone(), language:l, changed}
                } else if row.receipts.is_empty() {
                    p {class:"notice", {l.translated(
                        "No result was saved. No check is pending. Verify the executable and registration.",
                        "Nessun risultato salvato. Nessuna verifica in sospeso. Controlla l’eseguibile e la registrazione."
                    )}}
                } else if row.outcome==Outcome::Inconclusive {
                    p {class:"notice", {l.translated(
                        "No reproducible result. Inspect the recorded attempts before running another check.",
                        "Nessun risultato riproducibile. Esamina i tentativi registrati prima di eseguire un’altra verifica."
                    )}}
                }
            }
        }
    }
}

#[component]
fn Attempt(
    project: ProjectId,
    operation: OperationId,
    attempt: u8,
    receipt: Receipt,
    language: Language,
) -> Element {
    let l = language;
    let mut requested = use_signal(|| false);
    rsx! {
        details {class:"defect-attempt",
            summary {onclick:move |_|requested.set(true),
                {l.translated("Attempt", "Tentativo")} " {attempt} · "
                if let Some(exit) = receipt.exit {
                    {l.translated("Exit", "Codice di uscita")} " {exit}"
                } else {
                    {l.translated("Unknown exit", "Esito sconosciuto")}
                }
                " · {receipt.duration_ms} ms"
                if receipt.changed {span {class:"notice", " · " {l.translated("Copy changed", "Copia modificata")}}}
            }
            if requested() { Output {project,operation,attempt,language} }
        }
    }
}

#[component]
fn Output(project: ProjectId, operation: OperationId, attempt: u8, language: Language) -> Element {
    let source = use_resource(move || async move {
        journal()
            .await
            .map_err(|_| Error::Storage)?
            .check_output(project, operation, attempt)
            .await
    });
    let l = language;
    match source.read().as_ref() {
        None => rsx! {small {role:"status", "{l.catalog().loading}"}},
        Some(Err(_)) => {
            rsx! {small {role:"alert", {l.translated("Output unavailable.", "Output non disponibile.")}}}
        }
        Some(Ok(text)) if text.is_empty() => {
            rsx! {small {{l.translated("No output", "Nessun output")}}}
        }
        Some(Ok(text)) => rsx! {pre {tabindex:"0", "{text}"}},
    }
}

#[component]
fn Recovery(
    project: ProjectId,
    operation: OperationId,
    pending: Pending,
    language: Language,
    changed: EventHandler<()>,
) -> Element {
    let l = language;
    let instance = crate::lifecycle::status()
        .read()
        .as_ref()
        .map(|s| s.instance);
    let active = instance.is_some() && instance == pending.owner;
    let mut verified = use_signal(|| false);
    let mut busy = use_signal(|| false);
    let mut error = use_signal(|| false);
    let attempt = pending.attempt;
    let release = move |_| {
        if *busy.peek() || !*verified.peek() || active || instance.is_none() {
            return;
        }
        busy.set(true);
        error.set(false);
        spawn(async move {
            let result =
                crate::lifecycle::submit(Command::AcknowledgeCheck(project, operation, attempt))
                    .await;
            if !matches!(result, Ok(Reply::Analysis(Ok(())))) {
                error.set(true);
                verified.set(false);
            }
            busy.set(false);
            changed.call(());
        });
    };
    rsx! {
        div {class:"defect-recovery",
            p {class:"notice", role:"status",
                {l.translated("Attempt", "Tentativo")} " {attempt} · "
                {l.translated("No check result recorded.", "Nessun risultato registrato.")}
                if active { " " {l.translated("The current engine owns this check.", "La verifica è in carico al motore attuale.")} }
            }
            if pending.checkout.is_some() || pending.output.is_some() {
                details {class:"defect-line",
                    summary {{l.translated("Inspect working folders", "Controlla le cartelle di lavoro")}}
                    if let Some(path)=&pending.checkout {
                        small {{l.translated("Check copy", "Copia di verifica")}}
                        pre {tabindex:"0", "{path.display()}"}
                    }
                    if let Some(path)=&pending.output {
                        small {{l.translated("Output folder", "Cartella di output")}}
                        pre {tabindex:"0", "{path.display()}"}
                    }
                }
            }
            if !active {
                p {{l.translated("Check the original process before releasing this attempt. Files will be retained. No check will restart.",
                    "Controlla il processo originale prima di chiudere il tentativo. I file saranno conservati. La verifica non verrà riavviata.")}}
                label {
                    input {r#type:"checkbox", checked:verified(), disabled:busy()||instance.is_none(),
                        onchange:move |e|verified.set(e.checked())}
                    {l.translated("I verified that the process has stopped.", "Ho verificato che il processo è terminato.")}
                }
                button {class:"release-check", disabled:!verified()||busy()||instance.is_none(), onclick:release,
                    {l.translated("Close as inconclusive", "Chiudi come inconcludente")}}
                if error() {p {role:"alert",class:"notice",
                    {l.translated("Could not confirm closure. Refresh the results.", "Chiusura non confermata. Aggiorna i risultati.")}}}
            }
        }
    }
}

fn summary(l: Language, row: &Observation, count: usize) -> Element {
    let title = row.report.as_ref().map_or(&row.probe.command, |r| &r.title);
    let short = &row.base.as_str()[..8];
    rsx! {
        summary {
            span {class:"defect-state", "data-state":"{row.outcome:?}",
                if let Some(pending) = &row.pending {
                    {l.translated("Pending attempt", "Tentativo in sospeso")} " {pending.attempt}"
                } else { "{status(l, row.outcome)}" }
            }
            if let Some(report) = &row.report {
                span {class:"defect-severity", "{l.severity(report.severity)}"}
            }
            strong {"{title}"}
            small {"{origin(l, row)} · {repository_name(&row.probe.repository.registration.target)} · {row.probe.repository.registration.base} · {short}"
                if count > 1 { " · {count} " {l.translated("observations", "osservazioni")} }
            }
        }
    }
}

#[component]
pub(super) fn Record(
    row: Observation,
    count: usize,
    language: Language,
    open: EventHandler<RunId>,
    changed: EventHandler<()>,
) -> Element {
    let l = language;
    let mut earlier = use_signal(|| false);
    rsx! {
        details {class:"defect-record",
            {summary(l,&row,count)}
            {evidence(l,&row,changed)}
            if row.pending.is_none() && !row.probe.command.is_empty() {
                if let Some(run) = row.repair {
                    button {class:"text-link", onclick:move |_|open.call(run),
                        {l.translated("Open repair", "Apri correzione")} " →"
                    }
                } else {
                    crate::reported::RepairReport {key:"{row.operation}", observation:row.clone(), language, open}
                }
            }
            if count > 1 && let Some(defect) = row.defect {
                details {class:"defect-history",
                    summary {onclick:move |_|earlier.set(true),
                        {l.translated("Earlier observations","Osservazioni precedenti")} " · {count-1}"}
                    if earlier() {Earlier {project:row.probe.project,defect,head:row.operation,language,open,changed}}
                }
            }
        }
    }
}

#[component]
fn Earlier(
    project: ProjectId,
    defect: DefectId,
    head: OperationId,
    language: Language,
    open: EventHandler<RunId>,
    changed: EventHandler<()>,
) -> Element {
    let l = language;
    let page = use_signal(|| 0usize);
    let source = use_resource(move || {
        crate::lifecycle::epoch();
        let number = page();
        async move {
            journal()
                .await
                .map_err(|_| Error::Storage)?
                .observation_page(project, number, Some((defect, head)))
                .await
        }
    });
    match source.read().as_ref() {
        None => rsx! {small {role:"status", "{l.catalog().loading}"}},
        Some(Err(_)) => {
            rsx! {small {role:"alert", {l.translated("Could not load previous observations.", "Impossibile caricare le osservazioni precedenti.")}}}
        }
        Some(Ok(result)) => rsx! {
            for (row,_) in &result.entries {
                details {key:"{row.operation}",class:"defect-previous",
                    {summary(l,row,1)}
                    {evidence(l,row,changed)}
                    if row.pending.is_none() && row.repair.is_none() && !row.probe.command.is_empty() {
                        crate::reported::RepairReport {key:"{row.operation}", observation:row.clone(), language, open}
                    }
                }
            }
            {pager(l,page,result.pages)}
        },
    }
}
