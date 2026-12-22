//! Group original operations locally. No report identifiers enter the export.
use super::*;
use axiom_engine::analytics::{Measurement, Role, Start};
use std::collections::BTreeMap;

fn role(l: Language, value: Role) -> &'static str {
    match value {
        Role::Planning => l.translated("Planning", "Pianificazione"),
        Role::Worker => l.translated("Implementation", "Implementazione"),
        Role::Repair => l.translated("Correction", "Correzione"),
        Role::Review => l.translated("Review", "Revisione"),
        Role::Clarification => l.translated("Clarification", "Chiarimento"),
    }
}

fn prompt(s: &Start) -> Option<u64> {
    s.prepared_prompt_bytes
        .or_else(|| s.measurement?.prompt_bytes)
}

fn sum(starts: &[&Start], value: impl Fn(&Start) -> Option<u64>) -> Option<u64> {
    starts
        .iter()
        .try_fold(0_u64, |total, s| total.checked_add(value(s)?))
}

#[derive(Copy, Clone, PartialEq)]
enum Axis {
    Role,
    Agent,
    Feature,
    Model,
    Observed,
    Executed,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Role(Role),
    Agent(Option<axiom_engine::ids::ProfileId>, Option<u32>),
    Feature(axiom_engine::ids::RequestId),
    Run(RunId),
    Model(Option<axiom_engine::planning::Model>),
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Selection {
    axis: Axis,
    simulated: bool,
    key: Key,
}

impl Selection {
    fn new(axis: Axis, run: &Run, s: &Start) -> Self {
        let simulated = s.measurement.is_some_and(|m| m.simulated);
        let key = match axis {
            Axis::Agent => Key::Agent(s.agent_id, s.agent_revision),
            Axis::Feature => run
                .request
                .filter(|_| !run.request_alias)
                .map_or(Key::Run(run.run), Key::Feature),
            Axis::Role => Key::Role(s.role),
            Axis::Model => Key::Model(s.requested),
            Axis::Observed => Key::Model(s.measurement.and_then(|m| m.observed)),
            Axis::Executed => Key::Model(s.measurement.and_then(|m| m.executed)),
        };
        Self {
            axis,
            simulated,
            key,
        }
    }

    pub(super) fn includes(self, run: &Run) -> bool {
        run.starts
            .iter()
            .any(|s| Self::new(self.axis, run, s) == self)
    }
}

fn group_label(l: Language, key: Key, run: &Run, s: &Start) -> (String, String) {
    match key {
        Key::Agent(id, revision) => {
            let name = s.agent.as_deref().unwrap_or(l.unknown_metric());
            let revision = revision.map(|r| format!(" · v{r}")).unwrap_or_default();
            (
                format!("{name}{revision}"),
                id.map(|id| id.to_string()).unwrap_or_default(),
            )
        }
        Key::Model(model) => (
            model.map_or(l.unknown_metric(), |m| l.model(m)).to_owned(),
            String::new(),
        ),
        Key::Feature(request) => (l.workflow(run.workflow).to_owned(), request.to_string()),
        Key::Run(id) => (
            format!(
                "{} · {}",
                l.workflow(run.workflow),
                l.translated("Run", "Esecuzione")
            ),
            id.to_string(),
        ),
        Key::Role(value) => (role(l, value).to_owned(), String::new()),
    }
}

fn retry_count(l: Language, values: impl Iterator<Item = Option<bool>>) -> String {
    let (known, missing) = values.fold((0_usize, false), |(known, missing), v| {
        (known + usize::from(v == Some(true)), missing || v.is_none())
    });
    if !missing {
        known.to_string()
    } else if known > 0 {
        format!("{} {known}", l.translated("At least", "Almeno"))
    } else {
        l.unknown_metric().to_owned()
    }
}

fn cells(l: Language, starts: &[&Start]) -> Element {
    let count = starts.iter().filter(|s| s.reserved).count();
    let bound = starts.iter().filter(|s| s.binding.is_some()).count();
    let corrections = starts.iter().filter(|s| s.role == Role::Repair).count();
    let retries = retry_count(l, starts.iter().map(|s| s.retry));
    let coverage = starts
        .iter()
        .filter(|s| s.measurement.and_then(Measurement::tokens).is_some())
        .count();
    rsx! {
        td { "{count} / {bound}" }
        td { "{corrections} / {retries}" }
        td { {l.amount(sum(starts,prompt),"")} }
        td { {l.amount(sum(starts,|s|s.measurement?.response_bytes),"")} }
        td { {l.amount(sum(starts,|s|s.elapsed_secs),"s")} }
        td { {l.amount(sum(starts,|s|s.measurement?.input),"")} }
        td { {l.amount(sum(starts,|s|s.measurement?.cached),"")} }
        td { {l.amount(sum(starts,|s|s.measurement?.uncached()),"")} }
        td { {l.amount(sum(starts,|s|s.measurement?.output),"")} }
        td { {l.amount(sum(starts,|s|s.measurement?.reasoning),"")} }
        td { "{coverage} / {starts.len()}" }
    }
}

#[component]
pub(super) fn Breakdown(
    language: Language,
    report: Report,
    mut matching: Signal<Option<Selection>>,
) -> Element {
    let l = language;
    let mut axis = use_signal(|| Axis::Role);
    let labels = [
        (Axis::Role, "role", l.translated("Phase", "Fase")),
        (Axis::Agent, "agent", l.translated("Agent", "Agente")),
        (
            Axis::Feature,
            "feature",
            l.translated("Feature request", "Richiesta di funzionalità"),
        ),
        (
            Axis::Model,
            "model",
            l.translated("Requested model", "Modello richiesto"),
        ),
        (
            Axis::Observed,
            "observed",
            l.translated("Configuration read back", "Configurazione rilevata"),
        ),
        (
            Axis::Executed,
            "executed",
            l.translated("Executed model", "Modello eseguito"),
        ),
    ];
    let by = labels
        .iter()
        .find(|(kind, _, _)| *kind == axis())
        .unwrap()
        .1;
    let title = l.translated("AI usage", "Consumi IA");
    let mut groups = BTreeMap::new();
    for run in &report.runs {
        for s in &run.starts {
            let selection = Selection::new(axis(), run, s);
            let section = groups
                .entry(selection.simulated)
                .or_insert_with(BTreeMap::new);
            section
                .entry(selection.key)
                .or_insert_with(Vec::new)
                .push((run, s));
        }
    }
    rsx! {
        section {class:"usage-group ai-usage","data-axis":"{by}",aria_label:title,
            div {class:"analytics-row",
                h2 {"{title}"}
                label {class:"analytics-filter",
                    {l.translated("Group by","Raggruppa per")}
                    select {id:"analytics-group", value:by,onchange:move|e|{
                            if let Some((kind,_,_))=labels.iter().find(|(_,key,_)|*key==e.value()) {
                                axis.set(*kind);
                                matching.set(None);
                            }
                        },
                        for (_,value,label) in labels { option {value,"{label}"} }
                    }
                }
            }
            if groups.is_empty() {
                small {{l.translated("No start receipts in this selection.","Nessuna ricevuta di avvio in questa selezione.")}}
            }
            for (simulated,rows) in &groups {
                {{
                    let source=if *simulated {l.translated("Simulation","Simulazione")}else{l.translated("Journal","Registro")};
                    let all=rows.values().flatten().map(|(_,s)|*s).collect::<Vec<_>>();
                    rsx! {
                        div {class:"usage-table",tabindex:"0",role:"region",aria_label:source,
                            table {aria_label:source,
                                thead {tr {
                                    th {scope:"col","{source}"}
                                    for label in [
                                        l.translated("Reserved / bound","Prenotati / confermati"),
                                        l.translated("Correction starts / retries","Avvii di correzione / nuovi tentativi"),
                                        l.translated("Prompt (B)","Prompt (B)"),
                                        l.translated("Reply (B)","Risposta (B)"),
                                        l.translated("Elapsed","Durata"),
                                        "Input",l.translated("Cached","In cache"),l.translated("Uncached","Fuori cache"),
                                        "Output",l.translated("Reasoning","Ragionamento"),l.translated("Token coverage","Copertura token")
                                    ] {th {scope:"col","{label}"}}
                                }}
                                tbody {
                                    tr {class:"ai-total",th {scope:"row",{l.translated("Selection","Selezione")}} {cells(l,&all)}}
                                    for (key,starts) in rows {
                                        {{
                                            let selection=Selection{axis:axis(),key:*key,simulated:*simulated};
                                            let (name,id)=group_label(l,*key,starts[0].0,starts[0].1);
                                            let active=matching()==Some(selection);
                                            let entries=starts.iter().map(|(_,s)|*s).collect::<Vec<_>>();
                                            rsx! {
                                                tr {th {scope:"row",
                                                    button {class:"text-link group-runs",aria_pressed:active,
                                                        onclick:move |_|matching.set((!active).then_some(selection)),
                                                        "{name}" if !id.is_empty() {small {code {"{id}"}}}
                                                    }
                                                } {cells(l,&entries)}}
                                            }
                                        }}
                                    }
                                }
                            }
                        }
                    }
                }}
            }
            small {{l.translated("Select a row to inspect matching runs below. Totals and export keep the full selection. Time spans launch intent to terminal receipt. Token coverage counts starts with both input and output. Cached input and reasoning are included in their totals. Missing values stay unknown.",
                "Seleziona una riga per esaminare le esecuzioni corrispondenti. Totali ed esportazione mantengono la selezione completa. Il tempo va dalla richiesta di avvio alla ricevuta finale. La copertura conta gli avvii con input e output misurati. Cache e ragionamento sono inclusi nei rispettivi totali. I dati mancanti restano sconosciuti.")}}
        }
    }
}

fn receipt(l: Language, s: &Start) -> Element {
    let m = s.measurement.unwrap_or_default();
    let model = |v: Option<_>| v.map_or(l.unknown_metric(), |v| l.model(v));
    let source = if m.simulated {
        l.translated("Simulation", "Simulazione")
    } else if m.echoed {
        l.translated("T3 message", "Messaggio T3")
    } else {
        l.translated("Journal", "Registro")
    };
    rsx! {
        details {class:"run-usage ai-start",
            summary {
                "{role(l,s.role)} · {source} · {l.amount(prompt(s),\"B\")}"
                if let Some(task)=&s.task { " · {task}" }
                if s.retry==Some(true) {" · " {l.translated("Retry","Nuovo tentativo")}}
                if s.continuation {" · " {l.translated("Continuation","Continuazione")}}
            }
            div {class:"analytics-facts",
                span {small {{l.translated("Agent","Agente")}} {s.agent.as_deref().unwrap_or(l.unknown_metric())} if let Some(r)=s.agent_revision {" · v{r}"}}
                span {small {{l.translated("Requested","Richiesto")}} {model(s.requested)}}
                span {small {{l.translated("Configuration read back","Configurazione rilevata")}} {model(m.observed)}}
                span {small {{l.translated("Executed","Eseguito")}} {model(m.executed)}}
                for (label,value,unit) in [
                    (l.translated("Prepared prompt","Prompt preparato"),s.prepared_prompt_bytes,"B"),
                    (l.translated("Echoed prompt","Prompt rilevato"),m.prompt_bytes.filter(|_|m.echoed),"B"),
                    (l.translated("Final reply","Risposta finale"),m.response_bytes,"B"),
                    (l.translated("Journal time","Tempo da registro"),s.elapsed_secs,"s"),
                    (l.translated("Provider time","Tempo del fornitore"),m.duration_ms,"ms"),
                    (l.translated("Tool calls","Chiamate agli strumenti"),m.tool_calls,""),
                    ("Input",m.input,""),(l.translated("Cached","In cache"),m.cached,""),
                    (l.translated("Uncached","Fuori cache"),m.uncached(),""),
                    ("Output",m.output,""),(l.translated("Reasoning","Ragionamento"),m.reasoning,"")
                ] {span {small {"{label}"} {l.amount(value,unit)}}}
            }
            if let Some(op)=s.operation {small {{l.translated("Operation","Operazione")}" · " code {"{op}"}}}
            if let Some(binding)=&s.binding {
                small {"Thread · " code {"{binding.thread}"}}
                small {{l.translated("Turn","Turno")}" · " code {"{binding.turn.0}"}}
            } else {
                small {{l.translated("No confirmed turn","Turno non confermato")}}
            }
        }
    }
}

pub(super) fn detail(l: Language, run: &Run, selection: Option<Selection>) -> Element {
    let b = &run.budget;
    rsx! {
        section {class:"ai-budget",
            h3 {{l.translated("AI starts and limits","Avvii e limiti IA")}}
            if let Some(request)=run.request {small {{l.translated("Request","Richiesta")}" · " code {"{request}"}}}
            if b.requires_tokens {small {class:"notice",{l.translated("Mandatory accounting blocks starts on T3 CLI 0.1.16.","Conteggio obbligatorio. Avvii bloccati con la CLI T3 0.1.16.")}}}
            if let Some(n)=b.remaining_starts {
                strong {{l.translated("Remaining starts","Avvii residui")}" · {n}"}
                if b.independent_review_reserved { small {{l.translated("One start is required for independent review before further work.","Prima di altro lavoro occorre riservare un avvio per la revisione indipendente.")}} }
            }
            if let Some(n)=b.remaining_minutes {small {{l.translated("Remaining start window","Finestra di avvio residua")}" · {n} min"}}
            if let Some(n)=b.max_prompt_bytes {small {{l.translated("Maximum prompt","Prompt massimo")}" · {n} B"}}
            if !b.remaining_by_role.is_empty() {
                small {{l.translated("Role balances also depend on the time window, total cap and review reserve.","I saldi per ruolo dipendono anche da finestra temporale, limite complessivo e riserva per la revisione.")}}
            }
            for (phase,n) in &b.remaining_by_role {small {"{role(l,*phase)} · {n} " {l.translated("remaining","residui")}}}
            if let Some(n)=b.token_warning {
                small {{l.translated("Observed tokens / alert","Token rilevati / avviso")}" · " {l.amount(b.observed_tokens,"")} " / {n}"}
                if b.token_warning_reached {small {role:"status",class:"notice",{l.translated("Token threshold reached","Soglia di token raggiunta")}}}
            }
            if run.starts.is_empty() { small {{l.translated("No recorded AI starts.","Nessun avvio IA registrato.")}} }
            for start in run.starts.iter().filter(|s|selection.is_none_or(|filter|Selection::new(filter.axis,run,s)==filter)) { {receipt(l,start)} }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn incomplete_retry_evidence_preserves_a_known_lower_bound() {
        for (l, expected) in [
            (Language::English, "At least 1"),
            (Language::Italian, "Almeno 1"),
        ] {
            assert_eq!(
                retry_count(l, [Some(false), None, Some(true)].into_iter()),
                expected
            );
            assert_eq!(
                retry_count(l, [Some(false), None].into_iter()),
                l.unknown_metric()
            );
            assert_eq!(retry_count(l, [Some(false)].into_iter()), "0");
        }
    }
}
