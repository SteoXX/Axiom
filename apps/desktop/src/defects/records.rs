use super::*;
use std::collections::BTreeMap;

// Preserve journal order, newest first. Only a durable defect ID can group
// observations. A matching title or an unverified scenario is insufficient.
fn groups(rows: &[Observation]) -> Vec<Vec<&Observation>> {
    let mut index = BTreeMap::new();
    let mut groups = Vec::<Vec<_>>::new();
    for row in rows {
        let i = row
            .defect
            .map_or(groups.len(), |id| *index.entry(id).or_insert(groups.len()));
        if i == groups.len() {
            groups.push(vec![]);
        }
        groups[i].push(row);
    }
    groups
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

fn evidence(l: Language, row: &Observation) -> Element {
    let registration = &row.probe.repository.registration;
    rsx! {
        div {class:"defect-evidence",
            dl {
                dt {{l.translated("Repository", "Repository")}}
                dd {title:"{location(&registration.target)}", "{repository_name(&registration.target)} · {registration.base}"}
                dt {{l.translated("Revision", "Revisione")}}
                dd {code {"{row.base}"}}
                dt {{l.translated("Check", "Verifica")}}
                dd {code {"{row.probe.command}"}}
                if let Source::Reported {failure_line, ..} = &row.probe.source {
                    dt {{l.translated("Failure line", "Riga di errore")}}
                    dd {code {"{failure_line}"}}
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
            if row.receipts.is_empty() {
                p {class:"notice", {l.translated(
                    "No check result recorded. The check may still be running or may have been interrupted.",
                    "Nessun risultato registrato. La verifica potrebbe essere ancora attiva o essere stata interrotta."
                )}}
            } else if row.outcome == Outcome::Inconclusive {
                p {class:"notice", {l.translated(
                    "No reproducible result. Inspect the recorded attempts before running another check.",
                    "Nessun risultato riproducibile. Esamina i tentativi registrati prima di eseguire un’altra verifica."
                )}}
            }
            for (i, receipt) in row.receipts.iter().enumerate() {
                details {key:"{i}", class:"defect-attempt",
                    summary {
                        {l.translated("Attempt", "Tentativo")} " {i + 1} · "
                        if let Some(exit) = receipt.exit {
                            {l.translated("Exit", "Codice di uscita")} " {exit}"
                        } else {
                            {l.translated("Unknown exit", "Esito sconosciuto")}
                        }
                        " · {receipt.duration_ms} ms"
                        if receipt.changed {span {class:"notice", " · " {l.translated("Copy changed", "Copia modificata")}}}
                    }
                    if receipt.output.is_empty() {
                        small {{l.translated("No output", "Nessun output")}}
                    } else {
                        pre {tabindex:"0", "{receipt.output}"}
                    }
                }
            }
        }
    }
}

fn summary(l: Language, row: &Observation, count: usize) -> Element {
    let title = row.report.as_ref().map_or(&row.probe.command, |r| &r.title);
    let short = &row.base.as_str()[..8];
    rsx! {
        summary {
            span {class:"defect-state", "data-state":"{row.outcome:?}", "{status(l, row.outcome)}"}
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
pub(super) fn Records(
    rows: Vec<Observation>,
    language: Language,
    open: EventHandler<RunId>,
) -> Element {
    let l = language;
    let grouped = groups(&rows);
    let confirmed = grouped.iter().filter(|g| g[0].defect.is_some()).count();
    rsx! {
        div {class:"defect-log",
            h2 {{l.translated("Results", "Risultati")}}
            if grouped.is_empty() {
                p {{l.translated("No observations recorded for this project.", "Nessuna osservazione registrata per questo progetto.")}}
            } else {
                p {role:"status", {l.translated("Confirmed defects", "Difetti confermati")} " · {confirmed}   /   "
                    {l.translated("All observations", "Osservazioni totali")} " · {rows.len()}"
                }
                for group in grouped {
                    {{
                        let row = group[0];
                        rsx! {
                            details {key:"{row.operation}", class:"defect-record",
                                {summary(l, row, group.len())}
                                {evidence(l, row)}
                                if let Some(run) = row.repair {
                                    button {class:"text-link", onclick:move |_|open.call(run),
                                        {l.translated("Open repair", "Apri correzione")} " →"
                                    }
                                }
                                if row.repair.is_none() {
                                    crate::reported::RepairReport {key:"{row.operation}", observation:row.clone(), language, open}
                                }
                                for older in group.iter().skip(1) {
                                    details {key:"{older.operation}", class:"defect-previous",
                                        {summary(l, older, 1)}
                                        {evidence(l, older)}
                                        if older.repair.is_none() {
                                            crate::reported::RepairReport {key:"{older.operation}", observation:(*older).clone(), language, open}
                                        }
                                    }
                                }
                            }
                        }
                    }}
                }
            }
        }
    }
}
