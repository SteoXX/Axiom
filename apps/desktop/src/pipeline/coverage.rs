//! Present frozen choices and original receipts without changing admission.
use crate::{messages::Language, profile_path};
use axiom_engine::{
    checks::{Availability, Coverage, Reason},
    clarification::ProjectId,
    feature::Error,
    ids::{RepositoryId, RunId},
    planning::Journal,
};
use axiom_infrastructure::{
    SqliteJournal,
    coverage::{Report, Row},
};
use dioxus::prelude::*;
use std::collections::BTreeMap;

async fn journal() -> Result<SqliteJournal, Error> {
    crate::open_journal(&profile_path().ok_or(Error::Storage)?)
        .await
        .map_err(|_| Error::Storage)
}

pub(crate) fn use_inbox(
    project: Option<ProjectId>,
) -> Resource<Result<Vec<crate::inbox::RunTarget>, Error>> {
    use_resource(move || {
        crate::lifecycle::epoch();
        async move {
            journal().await?.coverage_inbox(project).await.map(|runs| {
                runs.into_iter()
                    .map(|(project, run)| crate::inbox::RunTarget {
                        project,
                        run,
                        task: None,
                    })
                    .collect()
            })
        }
    })
}

pub(crate) fn title(language: Language) -> &'static str {
    language.translated("Verification coverage", "Copertura delle verifiche")
}

pub(crate) fn status(language: Language, value: Coverage) -> &'static str {
    use Coverage::*;
    let tr = |en, it| language.translated(en, it);
    match value {
        Passed => tr("Passed", "Superata"),
        Failed => tr("Failed", "Fallita"),
        NotRun => tr("Not run", "Non eseguita"),
        NotApplicable => tr("Not applicable", "Non applicabile"),
        MissingPrerequisite => tr("Missing prerequisite", "Prerequisito mancante"),
        Insufficient => tr("Insufficient coverage", "Copertura insufficiente"),
        Inconclusive => tr("Inconclusive", "Inconcludente"),
        Stale => tr("Stale evidence", "Evidenze obsolete"),
    }
}

fn reason(language: Language, reason: Reason) -> &'static str {
    use Reason::*;
    let tr = |en, it| language.translated(en, it);
    match reason {
        NotApproved => tr("Approval needed", "Approvazione necessaria"),
        Platform => tr("Incompatible platform", "Piattaforma incompatibile"),
        Unrelated => tr(
            "Outside the affected scope",
            "Fuori dall’ambito interessato",
        ),
        Deferred => tr("Deferred to the full suite", "Rinviata alla suite completa"),
        Prerequisite => tr(
            "Required by another selected check",
            "Necessaria per un’altra verifica selezionata",
        ),
        Conservative => tr(
            "Scope or dependencies uncertain",
            "Ambito o dipendenze incerte",
        ),
        Affected => tr("Affected paths", "Percorsi interessati"),
        Dependency => tr("Affected dependency", "Dipendenza interessata"),
        Criterion => tr(
            "Linked acceptance criterion",
            "Criterio di accettazione associato",
        ),
        Regression => tr(
            "Regression or previous failure",
            "Regressione o errore precedente",
        ),
        Required => tr("Required by the profile", "Obbligatoria nel profilo"),
        FullSuite => tr("Part of the full suite", "Inclusa nella suite completa"),
        Ui => tr(
            "UI behavior in scope",
            "Comportamento dell’interfaccia nell’ambito",
        ),
    }
}

fn stage_labels(language: Language) -> [&'static str; 3] {
    [
        language.translated("Preflight", "Controllo preliminare"),
        language.translated("Task recommendations", "Suggerimenti per le attività"),
        language.translated("Integrated suite", "Suite integrata"),
    ]
}

struct View {
    reports: Vec<Report>,
    labels: BTreeMap<RepositoryId, String>,
    criteria: Vec<String>,
}

impl View {
    async fn load(run: RunId) -> Result<Option<Self>, Error> {
        let db = journal().await?;
        let reports = db.coverage(run).await?;
        if reports.is_empty() {
            return Ok(None);
        }
        let g = db
            .generation(run)
            .await
            .map_err(|_| Error::Storage)?
            .ok_or(Error::Stale)?;
        let labels = g
            .workspace
            .as_ref()
            .into_iter()
            .flat_map(|w| &w.registrations)
            .map(|r| (r.id, crate::planning::repository_label(r)))
            .collect();
        Ok(Some(Self {
            reports,
            labels,
            criteria: g.input.criteria,
        }))
    }
}

#[component]
pub(crate) fn Panel(language: Language, run: RunId) -> Element {
    let mut source = use_resource(move || {
        crate::lifecycle::epoch();
        View::load(run)
    });
    let tr = |en, it| language.translated(en, it);
    let source_view = source.read();
    let data = match source_view.as_ref() {
        Some(Ok(Some(data))) => data,
        None | Some(Ok(None)) => return rsx! {},
        Some(Err(error)) => {
            return rsx! {
                p { class: "notice", role: "alert", {title(language)} " · " {language.review_error(*error)} }
                button { onclick: move |_| source.restart(), {language.catalog().refresh} }
            };
        }
    };
    let stages = stage_labels(language);
    rsx! {
        style {{include_str!("coverage.css")}}
        section { class: "coverage-panel", aria_label: title(language),
            div {class: "coverage-heading",
                h3 { {title(language)} }
                button { class:"text-link", onclick: move |_| source.restart(),
                    {tr("Refresh evidence","Aggiorna evidenze")}
                }
            }
            p { {tr(
                "Preflight inspects configuration. Task recommendations help choose fast checks. Only recorded results count as execution.",
                "Il controllo preliminare esamina la configurazione. I suggerimenti aiutano a scegliere verifiche rapide. Solo i risultati registrati attestano l’esecuzione.",
            )} }
            for report in &data.reports {
                {{
                    let repo = data.labels.get(&report.repository).cloned().unwrap_or_else(|| report.repository.to_string());
                    let counts = counts(report);
                    rsx! {
                        section { key: "{report.repository}", class: "coverage-repository", aria_label: "{repo}",
                            h4 { "{repo}" }
                            small { {tr("Frozen profile revision","Revisione del profilo congelato")} " · {report.revision}" }
                            if report.stale {
                                p { class: "notice",
                                    strong { {status(language,Coverage::Stale)} " · " }
                                    {tr("Review the current profile in Projects before starting a new run.",
                                        "Verifica il profilo attuale in Progetti prima di avviare una nuova esecuzione.")}
                                }
                            }
                            if report.ui_gap {
                                p { class: "notice",
                                    strong { {status(language,Coverage::Insufficient)} " · " }
                                    {tr("No current successful functional or native UI check covers this scope.",
                                        "Nessuna verifica funzionale o dell’interfaccia nativa con esito positivo e ancora valida copre questo ambito.")}
                                }
                            }
                            if report.incomplete {
                                p { class: "notice",
                                    strong { {tr("Partial discovery","Analisi parziale")} " · " }
                                    {tr("Inspect the repository profile for checks that may be missing.",
                                        "Esamina il profilo del repository per individuare eventuali verifiche mancanti.")}
                                }
                            }
                            dl { class: "coverage-counts",
                                for (label, count) in stages.into_iter().zip(counts.selected) {
                                    dt { "{label}" } dd { "{count} / {report.rows.len()}" }
                                }
                                dt { {tr("Recorded executions","Esecuzioni registrate")} } dd { "{counts.executions}" }
                            }
                            for row in &report.rows {
                                {check(language, row, &data.criteria)}
                            }
                        }
                    }
                }}
            }
        }
    }
}

struct Counts {
    selected: [usize; 3],
    executions: usize,
}

fn counts(report: &Report) -> Counts {
    let mut selected = [0; 3];
    let mut executions = 0;
    for row in &report.rows {
        for (total, included) in
            selected
                .iter_mut()
                .zip([row.preflight.0, row.feedback.0, row.integrated.0])
        {
            *total += usize::from(included);
        }
        executions += row.results.len();
    }
    Counts {
        selected,
        executions,
    }
}

fn check(language: Language, row: &Row, criteria: &[String]) -> Element {
    let tr = |en, it| language.translated(en, it);
    let check = &row.check;
    let label = language.profile_check_name(check);
    let warning = matches!(
        row.status,
        Coverage::Failed
            | Coverage::MissingPrerequisite
            | Coverage::Stale
            | Coverage::Insufficient
            | Coverage::Inconclusive
    );
    rsx! {
        details { key: "{check.id.0}", class: "coverage-check", "data-check": "{check.id.0}",
            summary {
                strong { "{label}" }
                span { class: if warning { "notice" } else { "" }, {status(language,row.status)} }
            }
            code { "{check.command}" }
            small { {language.check_kind(check.kind)} " · "
                if check.required { {tr("Required","Obbligatoria")} } else { {tr("Optional","Facoltativa")} }
                " · " {tr("Working directory","Directory di lavoro")} " {check.cwd} · " {tr("Timeout","Timeout")} " {check.timeout_secs} s"
            }
            if let Availability::Missing(missing) = &check.availability {
                p { class: "notice", {status(language,Coverage::MissingPrerequisite)} " · " {missing.iter().map(|value| language.profile_prerequisite(value)).collect::<Vec<_>>().join(", ")} }
            }
            dl { class: "coverage-reasons",
                for (label, (selected, why)) in stage_labels(language).into_iter().zip([row.preflight, row.feedback, row.integrated]) {
                    dt { "{label}" }
                    dd {
                        if selected { {tr("Selected","Selezionata")} } else { {tr("Excluded","Esclusa")} }
                        " · " {reason(language,why)}
                    }
                }
            }
            if !row.results.is_empty() {
                ol { class: "coverage-receipts", aria_label: tr("Execution evidence","Evidenze di esecuzione"),
                    for (i, result) in row.results.iter().enumerate() {
                        li { key:"{i}",
                            strong { {status(language,result.status)} " · {result.duration_ms} ms" }
                            small { {tr("Task","Attività")} " · {result.task}" }
                            code { "SHA {result.sha}" }
                            for number in &result.criteria {
                                small { {tr("Criterion","Criterio")} " #{number}"
                                    if let Some(text)=criteria.get(usize::from(number.saturating_sub(1))) { " · {text}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_engine::checks::{CheckId, Definition, Kind};
    use axiom_infrastructure::coverage::ResultRow;

    fn row(id: &str, feedback: (bool, Reason), results: Vec<ResultRow>) -> Row {
        Row {
            check: Definition {
                id: CheckId(id.into()),
                name: id.into(),
                command: id.into(),
                origin: "fixture".into(),
                cwd: ".".into(),
                paths: vec![],
                prerequisites: vec![],
                platforms: vec![],
                kind: Kind::Unit,
                dependencies: vec![],
                timeout_secs: 30,
                approved: true,
                required: true,
                availability: Availability::Available,
            },
            preflight: (true, Reason::Affected),
            feedback,
            integrated: (true, Reason::Required),
            status: results
                .last()
                .map_or(Coverage::NotRun, |result| result.status),
            results,
        }
    }

    #[test]
    fn coverage_counts_separate_selections_from_receipts() {
        let receipt = ResultRow {
            task: "check".to_owned().try_into().unwrap(),
            status: Coverage::Stale,
            sha: "1".repeat(40).try_into().unwrap(),
            duration_ms: 17,
            criteria: vec![],
        };
        let report = Report {
            repository: RepositoryId::new(),
            revision: 1,
            stale: false,
            ui_gap: false,
            incomplete: false,
            rows: vec![
                row("compile", (false, Reason::Deferred), vec![]),
                row("test", (true, Reason::Affected), vec![receipt]),
            ],
        };
        let result = counts(&report);
        assert_eq!(result.selected, [2, 1, 2]);
        assert_eq!(result.executions, 1);
    }
}
