use super::*;

#[component]
pub(crate) fn Recorded(run: RunId, language: Language, planning: Option<Model>) -> Element {
    let source = use_resource(move || async move {
        journal()
            .await
            .map_err(|_| Error::Storage)?
            .run_settings(run)
            .await
            .map_err(|_| Error::Storage)
    });
    let lang = language;
    rsx! {
        crate::routing::Records {language,run}
        match source.read().as_ref(){
            Some(Ok(Some(settings))) if settings.profiles.is_some()=>rsx!{Restrictions {language,settings:settings.clone(),planning}},
            Some(Ok(_))=>rsx!{small {{lang.translated("No agent snapshot recorded","Nessuna configurazione degli agenti registrata")}}},
            Some(Err(error))=>rsx!{small {class:"notice","{lang.agent_error(*error)}"}},
            None=>rsx!{small {"{lang.catalog().loading}"}},
        }
    }
}

#[component]
pub(crate) fn Restrictions(
    language: Language,
    settings: axiom_engine::settings::EffectiveSettings,
    planning: Option<Model>,
) -> Element {
    let l = language;
    let Some(pins) = settings.profiles.as_deref() else {
        return rsx! {};
    };
    let none = l.translated("None", "Nessuno");
    let list = |entries: &[String]| {
        if entries.is_empty() {
            none.to_owned()
        } else {
            entries.join(" · ")
        }
    };
    rsx! {
        details {class:"agent-restrictions",
            summary {"{l.view(WorkspaceView::Agents)} · r{pins.revision} · " {l.translated("Tools & limits","Strumenti e limiti")}}
            for (slot,pin) in &pins.agents {
                {{
                    let profile=&pin.profile;
                    let d=&profile.definition;
                    let selected=if *slot==Slot::Planner{planning}else{None};
                    let decision=settings.routing_preview(*slot, selected,false);
                    let model=decision.as_ref().map_or_else(||selected.or(d.preferred),|r|r.chosen);
                    let blocked=decision.as_ref().map_or_else(||!d.supported(*slot),|r|r.chosen.is_none());
                    let target=if d.target==Target::Linked {l.workspace().linked}else{l.workspace().local};
                    let billing=if d.billing==Billing::Subscription{l.translated("Subscription","Abbonamento")}else{l.translated("Paid API","API a pagamento")};
                    rsx!{
                        div { key:"{slot:?}",
                            small {"{l.slot(*slot)}"} strong {"{l.agent_name(profile)} · v{profile.revision}"}
                            small {
                                if *slot==Slot::Worker && decision.is_some() {
                                    {l.translated("Standard task preview","Anteprima attività standard")}" · "
                                }
                                {model.map(|m|l.model(m)).unwrap_or(l.translated("Routing policy","Regole di instradamento"))}" · {target} · {billing}"}
                            small {{l.translated("Allowed tools","Strumenti consentiti")}" · "{tool_names(l,d)}}
                            small {{l.translated("File scope","Ambito dei file")}" · " if d.files.is_empty() {{l.translated("Provider default","Predefinito del fornitore")}}else{{list(&d.files)}}}
                            small {{l.translated("Skills","Competenze")}" · "{list(&d.skills)}" / MCP · "{list(&d.mcp)}}
                            small {{l.translated("Depth","Profondità")}" {pin.depth} · "{l.translated("Launches","Avvii")}" {d.budget} · {d.timeout_secs} s"}
                            if let Some(model)=d.fallback {small {{l.translated("Fallback","Alternativa")}" · {l.model(model)}"}}
                            if blocked {small {class:"notice","{l.agent_error(Error::Unsupported)}"}}
                        }
                    }
                }}
            }
            small {{l.translated("New project launches require a dedicated Linux T3 server. Task grants can narrow scope further. T3 has no per-file sandbox.","I nuovi avvii di progetto richiedono un server T3 Linux dedicato. Le autorizzazioni dell’attività possono restringere l’ambito. T3 non isola i singoli file.")}}
        }
    }
}
