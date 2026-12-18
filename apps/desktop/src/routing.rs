//! Offline policy preview and inspection of the original decision inputs.
mod editor;
mod labels;
pub(crate) use editor::Routing;

use crate::{messages::Language, workspace::journal};
use axiom_engine::{
    ids::RunId,
    planning::Model,
    profiles::{Billing, Slot},
    routing::{Alternative, Decision, Error, Measurement, Mode, Point, Reason, Record, Source},
};
use dioxus::prelude::*;

pub(crate) const STYLES: &str = include_str!("routing/style.css");

#[component]
fn Evidence(language: Language, entry: Alternative, chosen: bool) -> Element {
    let l = language;
    let c = entry.candidate;
    let provider = match c.adapter {
        axiom_engine::routing::Adapter::Direct => l.translated("Direct", "Diretto"),
        axiom_engine::routing::Adapter::T3 => "T3 Code",
    };
    let location = match c.target {
        axiom_engine::linked::Target::Local => l.workspace().local,
        _ => l.workspace().linked,
    };
    let billing = match c.billing {
        Billing::Subscription => l.translated("Subscription", "Abbonamento"),
        Billing::Paid => l.translated("Paid API", "API a pagamento"),
    };
    let quota_unit = l.translated("turns", "turni");
    let available = c
        .available
        .map_or(l.translated("Configured only", "Solo configurato"), |v| {
            l.availability(Some(v))
        });
    rsx! {
        details {class:"route-entry","data-chosen":"{chosen}",
            summary {
                span {class:"route-model",
                    if chosen {strong {{l.translated("Selected", "Scelto")}}}
                    "{l.model(entry.model)}"
                }
                span {class:"route-cause", "{l.route_reason(entry.reason)}"}
                if let Some(rank)=entry.score {code {{l.translated("Score","Punti")}" {rank}"}}
            }
            div {class:"route-metrics",
                span {small {{l.translated("Adapter","Adattatore")}} "{provider} · {location} · {available}"}
                span {small {{l.translated("Account access","Accesso account")}} "{l.availability(c.access)} · {billing}"}
                span {small {{l.translated("Tools and permissions","Strumenti e permessi")}} "{l.availability(Some(c.tools))}"}
                span {small {{l.translated("Context limit","Limite di contesto")}}
                    {c.context_tokens.map_or_else(||l.route_unknown().into(),|v|format!("{v} token"))}
                }
                span {small {{l.translated("Available slots","Posti disponibili")}}
                    {c.capacity.map_or_else(||l.route_unknown().into(),|v|v.to_string())}
                }
                span {small {{l.translated("Remaining quota","Quota residua")}} {l.measure(c.quota_remaining,quota_unit)}}
                span {small {{l.translated("Task cost","Costo attività")}} {l.measure(c.cost_micros,"µUSD")}}
                span {small {{l.translated("Elapsed time","Tempo trascorso")}} {l.measure(c.latency_ms,"ms")}}
                span {small {{l.translated("Success rate","Tasso di successo")}} {l.measure(c.success_per_mille,"‰")}}
            }
        }
    }
}

#[component]
pub(crate) fn Explanation(language: Language, decision: Decision) -> Element {
    let l = language;
    let r = decision.request;
    let mode = decision.policy.mode;
    let none = l.translated("None", "Nessuno");
    let as_label = |m: Option<Model>| m.map_or(none, |m| l.model(m));
    let order = decision
        .policy
        .order
        .iter()
        .map(|m| l.model(*m))
        .collect::<Vec<_>>()
        .join(" → ");
    let allowed = if decision.policy.allow_fallback {
        l.translated("Allowed", "Abilitata")
    } else {
        l.translated("Disabled", "Disabilitata")
    };
    rsx! {
        div {class:"route-decision",
            small {"{l.routing_mode(mode)} · r{decision.policy.revision} · {l.strategy(mode)}"}
            if r.scoring==axiom_engine::routing::Scoring::Integration {small {{l.translated("Integration task · higher uncertainty","Attività di integrazione · incertezza maggiore")}}}
            if mode==Mode::Custom {small {"{order}"}}
            small {
                {l.translated("Requested","Richiesto")}" · {as_label(r.explicit)}  / "
                {l.translated("Preferred","Preferito")}" · {as_label(r.preferred)}  / "
                {l.translated("Fallback","Alternativa")}" · {as_label(r.fallback)} · {allowed}"
            }
            if decision.chosen.is_none() {p {role:"status",class:"notice","{l.route_reason(decision.reason)}"}}
            for (i,entry) in decision.alternatives.iter().enumerate(){
                Evidence {key:"{i}-{entry.model:?}",language,entry:*entry,chosen:decision.chosen==Some(entry.model)}
            }
            small {{l.translated("Lower scores win. Ties follow the order shown. Only comparable measurements affect scores.", "Vince il punteggio più basso. A parità vale l’ordine mostrato. Contano solo misure confrontabili.")}}
        }
    }
}

fn point(l: Language, record: &Record) -> String {
    match &record.point {
        Point::Planning(revision) => format!("{} · v{}", l.slot(Slot::Planner), revision.0),
        Point::Worker {
            operation,
            task,
            fix,
        } => {
            let label = if *fix {
                l.translated("Fix", "Correzione")
            } else {
                l.translated("Implementation", "Sviluppo")
            };
            format!("{label} · {task} · {}", &operation.to_string()[..8])
        }
        Point::Review(id) => format!("{} · {}", l.slot(Slot::Reviewer), &id.to_string()[..8]),
    }
}

#[component]
pub(crate) fn Records(language: Language, run: RunId) -> Element {
    let mut source = use_resource(move || {
        crate::lifecycle::epoch();
        async move {
            journal()
                .await
                .map_err(|_| Error::Storage)?
                .routes(run)
                .await
        }
    });
    let l = language;
    rsx! {
        style {{STYLES}}
        details {class:"route-history",
            summary {{l.translated("Routing decisions","Scelte di instradamento")}
                if let Some(Ok(list))=source.read().as_ref() {" · {list.len()}"}
            }
            button {class:"text-link",onclick:move |_|source.restart(),"{l.workspace().refresh}"}
            match source.read().as_ref() {
                Some(Ok(list)) if list.is_empty()=>rsx!{small {{l.translated("No routing decision recorded.","Nessuna scelta di instradamento registrata.")}}},
                Some(Ok(list))=>rsx!{
                    for (i,item) in list.iter().enumerate(){
                        details {key:"{i}-{item.point:?}",class:"route-log",
                            summary { strong {{point(l,item)}} if let Some(model)=item.decision.chosen {small {"{l.model(model)} · {l.route_reason(item.decision.reason)}"}} }
                            Explanation {language, decision:item.decision.clone()}
                        }
                    }
                },
                Some(Err(e))=>rsx!{small {class:"notice",role:"alert","{l.routing_error(*e)}"}},
                None=>rsx!{small {role:"status","{l.catalog().loading}"}},
            }
        }
    }
}
