//! Offline project metrics. Projections carry observations only.
mod export;
mod time;
mod turns;

use crate::{
    canvas::WorkspaceView,
    messages::Language,
    workspace::{Focus, journal},
};
use axiom_engine::{
    analytics::{Error, Provider, Report, Run, Totals, Usage},
    clarification::ProjectId,
    ids::RunId,
};
use dioxus::prelude::*;

impl Language {
    fn analytics_error(self, e: Error) -> &'static str {
        match e {
            Error::Stale=>self.translated("The time entry changed. Refresh and check it before saving.","Il tempo è cambiato. Aggiorna e controlla prima di salvare."),
            Error::Missing=>self.translated("This run is no longer available for the project.","Questa esecuzione non è più disponibile per il progetto."),
            Error::Storage=>self.translated("Could not verify the saved data. Refresh to check the original entry.","Impossibile verificare i dati salvati. Aggiorna per controllare la voce originale."),
            Error::Invalid=>self.translated("Enter whole, non-negative seconds or clear the field.","Inserisci secondi interi non negativi o svuota il campo."),
        }
    }

    fn unknown_metric(self) -> &'static str {
        self.translated("Unknown", "Sconosciuto")
    }
    fn amount(self, value: Option<u64>, unit: &str) -> String {
        match value {
            None => self.unknown_metric().into(),
            Some(v) if unit.is_empty() => v.to_string(),
            Some(v) => format!("{v} {unit}"),
        }
    }
}

#[component]
fn Summary(language: Language, totals: Totals) -> Element {
    let l = language;
    let t = totals;
    let measured = l.amount(t.measured_secs, "s");
    let estimated = l.amount(t.estimated_secs, "s");
    rsx! {
        div {class:"metric-grid",
            div {
                small {{l.translated("Measured hands-on time","Tempo di intervento misurato")}}
                strong {id:"analytics-measured","{measured}"}
                small {{l.translated("Estimated","Stimato")}" · {estimated}"}
                small {{l.translated("Runs without time","Esecuzioni senza tempo")}" · {t.active_missing}"}
            }
            div {
                small {{l.translated("Operator actions","Azioni utente")}}
                strong {{l.amount(t.operator_actions,"")}}
                small {{l.translated("Test actions","Azioni di test")}" · "{l.amount(t.test_actions,"")}}
            }
            div {
                small {{l.translated("Retries","Nuovi tentativi")}}
                strong {"{t.retries}"}
                small {{l.translated("Fixes","Correzioni")}" · {t.fixes}"}
            }
            div {
                small {{l.translated("Passed checks","Verifiche superate")}}
                strong {class:if t.checks_passed>0{"metric-positive"}else{""},"{t.checks_passed}"}
                small {{l.translated("Failed checks","Verifiche fallite")}" · {t.checks_failed}"}
            }
        }
    }
}

#[component]
fn Providers(language: Language, rows: Vec<Usage>, single: bool) -> Element {
    let l = language;
    let heading = l.translated("Provider usage", "Consumi per fornitore");
    rsx! {
        div {class:"usage-group",
            if !single {div {class:"analytics-row",h2 {"{heading}"} small {{l.translated("Across selected runs","Nelle esecuzioni selezionate")}}}}
            if rows.is_empty(){small {{l.translated("No provider activity recorded.","Nessuna attività del fornitore registrata.")}}}
            else {
                div {class:"usage-table",tabindex:"0",role:"region",aria_label:heading,
                    table {aria_label:heading,
                        thead {tr {
                            th {scope:"col",{l.translated("Provider · requested model","Fornitore · modello richiesto")}}
                            th {scope:"col",{l.translated("Reserved","Prenotati")}}
                            th {scope:"col",{l.translated("Confirmed turns","Turni confermati")}}
                            th {scope:"col",{l.translated("Tokens","Token")}}
                            th {scope:"col",{l.translated("Charged","Addebitato")}}
                            th {scope:"col",{l.translated("Estimated cost","Costo stimato")}}
                        }}
                        tbody {
                            for (i,u) in rows.iter().enumerate(){
                                tr {key:"{i}",
                                    th {scope:"row",
                                        if u.provider==Provider::T3Codex {"T3 Code · Codex"}else if u.provider==Provider::Simulation {{l.translated("Simulation","Simulazione")}}else{"{l.unknown_metric()}"}
                                        small {if let Some(model)=u.model {"{l.model(model)}"} else {"{l.unknown_metric()}"}}
                                    }
                                    td {"{u.reservations}"} td {"{u.confirmed_turns}"}
                                    td {{l.amount(u.tokens,"")}}
                                    td {{l.amount(u.charged_micros,"µUSD")}}
                                    td {{l.amount(u.estimated_micros,"µUSD")}}
                                }
                            }
                        }
                    }
                }
            }
            small {{l.translated("A reservation can precede a receipt. Missing usage stays unknown. 1 µUSD is one millionth of a US dollar.","Una prenotazione può precedere la conferma. I consumi assenti restano sconosciuti. 1 µUSD equivale a un milionesimo di dollaro USA.")}}
        }
    }
}

#[component]
fn Detail(
    project: ProjectId,
    run: Run,
    selection: Option<turns::Selection>,
    language: Language,
    archived: bool,
    saved: EventHandler<()>,
    navigate: EventHandler<WorkspaceView>,
    mut focus: Signal<Focus>,
) -> Element {
    let l = language;
    let id = run.run;
    let accepted = match run.accepted {
        Some(true) => l.translated("Accepted", "Accettato"),
        Some(false) => l.translated("Rejected", "Rifiutato"),
        None => l.unknown_metric(),
    };
    rsx! {
        div {class:"analytics-detail","data-run-metrics":"{id}",
            div {class:"analytics-row",
                h2 {"{l.workflow(run.workflow)}"}
                button {class:"text-link",onclick:move |_|{
                    focus.write().run=Some(id); navigate.call(WorkspaceView::Runs);
                },"{l.view(WorkspaceView::Runs)} →"}
            }
            code {"{id}"}
            div {class:"analytics-facts",
                span {small {{l.translated("Elapsed","Tempo trascorso")}} {l.amount(run.elapsed_secs,"s")}}
                span {small {{l.translated("Operator actions","Azioni utente")}} {l.amount(run.inputs.map(|i|i.operator_actions),"")}}
                span {small {{l.translated("Retries / fixes","Tentativi ripetuti / correzioni")}} "{run.retries} / {run.fixes}"}
                span {small {{l.translated("Checks passed / failed","Verifiche superate / fallite")}} "{run.checks_passed} / {run.checks_failed}"}
                span {small {{l.translated("Independent acceptance","Accettazione indipendente")}} "{accepted}"}
                if let Some(inputs)=run.inputs {
                    span {small {{l.translated("Steering interventions","Interventi di guida")}} "{inputs.interventions}"}
                    span {small {{l.translated("Automatic repair batches","Cicli di correzione automatici")}} "{inputs.automatic_correction_batches}"}
                }
            }
            {turns::detail(l,&run,selection)}
            details {class:"run-usage",
                summary {{l.translated("Decisions and permissions","Decisioni e autorizzazioni")}}
                if let Some(i)=run.inputs {
                    small {{l.translated("One action may grant several permissions. Do not add these counts together.","Una singola azione può concedere più autorizzazioni. Non sommare questi conteggi.")}}
                    div {class:"analytics-facts",
                        for (label, count) in [
                            (l.translated("Plan approvals","Approvazioni del piano"),i.policy_approvals),
                            (l.translated("Execution consents","Consensi di esecuzione"),i.execution_consents),
                            (l.translated("Review consents","Consensi di revisione"),i.review_consents),
                            (l.translated("Repair consents","Consensi di correzione"),i.correction_consents),
                            (l.translated("Clarification answers","Risposte ai chiarimenti"),i.clarification_answers),
                            (l.translated("Manual plan edits","Modifiche manuali al piano"),i.plan_edits),
                            (l.translated("Manual retry requests","Richieste di ripetizione manuali"),i.manual_retry_requests),
                            (l.translated("Automatic retries","Ripetizioni automatiche"),i.automatic_retries),
                            (l.translated("Automatic plan approvals","Approvazioni automatiche del piano"),i.automatic_plan_approvals),
                            (l.translated("Test actions","Azioni di test"),i.test_actions)
                        ] {
                            span {small {"{label}"} "{count}"}
                        }
                    }
                } else {
                    small {{l.translated("Unknown. This run lacks a complete record of who authorized each action.","Sconosciuto. Manca una registrazione completa di chi ha autorizzato ogni azione.")}}
                    small {{l.translated("Recorded interventions / approvals (all sources)","Interventi / approvazioni registrati (tutte le fonti)")}" · {run.interventions} / {run.approvals}"}
                }
            }
            details {class:"run-usage",
                summary {{l.translated("Usage for this run","Consumi dell’esecuzione")}}
                Providers {language,rows:run.providers.clone(),single:true}
            }
            crate::pipeline::coverage::Panel {language,run:id}
            crate::routing::Records {language,run:id}
            for work in [run.work] {
                time::OperatorTime {key:"{id}-{work.revision}",project,run:id,work,language,archived,saved}
            }
        }
    }
}

#[component]
pub(crate) fn Analytics(
    project: ProjectId,
    name: String,
    archived: bool,
    language: Language,
    mut focus: Signal<Focus>,
    navigate: EventHandler<WorkspaceView>,
) -> Element {
    let mut source = use_resource(move || {
        crate::lifecycle::epoch();
        async move {
            journal()
                .await
                .map_err(|_| Error::Storage)?
                .analytics(project)
                .await
        }
    });
    let mut cohort = use_signal(|| None::<Provider>);
    let mut matching = use_signal(|| None::<turns::Selection>);
    let selection = use_memo(move || {
        source.read().as_ref().map(|result| {
            let filter = cohort();
            result
                .as_ref()
                .map(|report| Report {
                    runs: report
                        .runs
                        .iter()
                        .filter(|run| {
                            filter.is_none_or(|provider| {
                                run.providers.iter().any(|u| u.provider == provider)
                                    || provider == Provider::Unknown && run.providers.is_empty()
                            })
                        })
                        .cloned()
                        .collect(),
                })
                .map_err(|e| *e)
        })
    });
    let mut exporting = use_signal(|| false);
    let mut receipt = use_signal(|| None);
    let export = move |_| {
        if *exporting.peek() {
            return;
        }
        let Some(Ok(report)) = selection.read().as_ref().cloned() else {
            return;
        };
        exporting.set(true);
        receipt.set(None);
        spawn(async move {
            receipt.set(Some(export::save(report).await));
            exporting.set(false);
        });
    };
    let l = language;
    let active = focus.read().run;
    let page = selection.read();
    rsx! {
        section {class:"workspace analytics",
            style {{include_str!("analytics/style.css")}}
            div {class:"workspace-title",
                div {h1 {"{l.view(WorkspaceView::Analytics)}"}
                    p {"{name}" if let Some(Ok(report))=page.as_ref() {" · {report.runs.len()} {l.view(WorkspaceView::Runs)}"}}
                }
                div {class:"analytics-row",
                    label {class:"analytics-filter",
                        {l.translated("Runs by provider","Esecuzioni per fornitore")}
                        select {id:"analytics-provider",value:match cohort(){None=>"all",Some(Provider::T3Codex)=>"t3",Some(Provider::Simulation)=>"simulation",_=>"unknown"},
                            onchange:move|e|{
                                matching.set(None);cohort.set(match e.value().as_str(){"simulation"=>Some(Provider::Simulation),"t3"=>Some(Provider::T3Codex),"unknown"=>Some(Provider::Unknown),_=>None});receipt.set(None);
                            },
                            option {value:"all",{l.translated("All","Tutti")}}
                            option {value:"t3","T3 Code · Codex"}
                            option {value:"simulation",{l.translated("Simulation","Simulazione")}}
                            option {value:"unknown",{l.translated("Unattributed","Non attribuite")}}
                        }
                    }
                    button {class:"text-link",onclick:move |_|source.restart(),"{l.workspace().refresh}"}
                    button {class:"primary",id:"analytics-export",disabled:exporting()||!matches!(page.as_ref(),Some(Ok(_))),onclick:export,
                        {l.translated("Export local JSON","Esporta JSON locale")}}
                }
            }
            if cohort().is_some() {small {{l.translated("Metrics and exports cover complete runs matching the provider filter.","Le metriche e le esportazioni includono le esecuzioni complete che corrispondono al filtro.")}}}
            if let Some(result)=receipt.read().as_ref(){
                match result{
                    Ok(path)=>rsx!{p {id:"analytics-receipt",role:"status",{l.translated("Saved report","Report salvato")}" · "{path.display().to_string()}}},
                    Err(_)=>rsx!{p {class:"notice",role:"alert",{l.translated("Could not save the export. Check the local profile folder.","Esportazione non riuscita. Controlla la cartella del profilo locale.")}}},
                }
            }
            match page.as_ref(){
                None=>rsx!{p {role:"status","{l.catalog().loading}"}},
                Some(Err(e))=>rsx!{p {role:"alert",class:"notice","{l.analytics_error(*e)}"}},
                Some(Ok(report)) if report.runs.is_empty()=>rsx!{p {role:"status",{l.translated("No runs in this selection.","Nessuna esecuzione in questa selezione.")}}},
                Some(Ok(report))=>{
                    let totals=report.totals();
                    let group=matching();
                    let runs=report.runs.iter().filter(|r|group.is_none_or(|g|g.includes(r))).collect::<Vec<_>>();
                    let selected=runs.iter().copied().find(|r|Some(r.run)==active).or_else(||runs.first().copied());
                    rsx!{
                        Summary {language,totals:totals.clone()}
                        turns::Breakdown {language,report:report.clone(),matching}
                        details {class:"run-usage",
                            summary {{l.translated("Provider usage and billing","Consumi per fornitore e fatturazione")}}
                            Providers {language,rows:totals.providers,single:false}
                        }
                        div {class:"analytics-split",
                            div {class:"analytics-list",
                                h2 {{l.translated("Inspect a run","Esamina un’esecuzione")}}
                                if group.is_some() {
                                    button {id:"analytics-all-runs",class:"text-link",onclick:move |_|matching.set(None),
                                        {l.translated("Show all runs","Mostra tutte le esecuzioni")}
                                    }
                                }
                                for item in runs {
                                    {{
                                        let id=item.run;
                                        let label=id.to_string();
                                        rsx!{
                                            button {key:"{id}",aria_pressed:selected.is_some_and(|r|r.run==id),onclick:move |_|focus.write().run=Some(id),
                                                span {"{l.workflow(item.workflow)}" small {"{l.run_status(item.status)}"}}
                                                code {title:"{label}","{&label[..5]}…{&label[30..]}"}
                                            }
                                        }
                                    }}
                                }
                            }
                            if let Some(current)=selected {
                                Detail {key:"{current.run}",project,run:current.clone(),selection:group,language,archived,saved:move |_|source.restart(),navigate,focus}
                            }
                        }
                    }
                }
            }
        }
    }
}
