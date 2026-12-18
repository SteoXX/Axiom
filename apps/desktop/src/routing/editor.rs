use super::*;
use axiom_background::workflows::{Command, Reply};
use axiom_engine::{clarification::ProjectId, profiles::Pins, routing::Policy};

#[component]
pub(crate) fn Routing(project: ProjectId, language: Language, pins: Pins) -> Element {
    let mut source = use_resource(move || async move {
        journal()
            .await
            .map_err(|_| Error::Storage)?
            .routing(project)
            .await
    });
    let l = language;
    let expanded = use_signal(|| false);
    let mut refresh = use_signal(|| 0u64);
    rsx! {
        style {{STYLES}}
        section {class:"routing",
            match source.read().as_ref(){
                None=>rsx!{small {role:"status","{l.catalog().loading}"}},
                Some(Err(e))=>rsx!{
                    small {role:"alert","{l.routing_error(*e)}"}
                    button {onclick:move |_|source.restart(),"{l.workspace().refresh}"}
                },
                Some(Ok(policy))=>rsx!{
                    for current in [policy] {
                        Editor {key:"{project}-{current.revision}-{refresh}",project, language, pins:pins.clone(), initial:current.clone(),expanded, reload:move |_|{refresh+=1;source.restart();}}
                    }
                }
            }
        }
    }
}

#[component]
fn Priority(language: Language, mut draft: Signal<Policy>) -> Element {
    let l = language;
    let order = draft.read().order.clone();
    rsx! {
        div {class:"priority",
            for (index,model) in order.iter().copied().enumerate() {
                div {key:"{model:?}", class:"priority-choice",
                    strong {"{index+1}. {l.model(model)}"}
                    button {disabled:index==0,aria_label:"{l.translated(\"Move up\",\"Sposta su\")} {l.model(model)}",
                        onclick:move |_|{if index>0 {draft.write().order.swap(index,index-1);}},"↑"}
                    button {disabled:index+1==order.len(),aria_label:"{l.translated(\"Move down\",\"Sposta giù\")} {l.model(model)}",
                        onclick:move |_|{if index+1<draft.peek().order.len() {draft.write().order.swap(index,index+1);}},"↓"}
                    button {aria_label:"{l.translated(\"Remove\",\"Rimuovi\")} {l.model(model)}",
                        onclick:move |_|draft.write().order.retain(|m|*m!=model),"×"}
                }
            }
            div {class:"priority-add",
                for model in [Model::SolMedium,Model::TerraHigh,Model::SolHigh,Model::AstraHigh] {
                    if !order.contains(&model){
                        button {key:"{model:?}","data-add":"{model:?}",onclick:move |_|{
                            if !draft.peek().order.contains(&model){draft.write().order.push(model);}
                        },"+ {l.model(model)}"}
                    }
                }
            }
        }
    }
}

#[component]
fn Editor(
    project: ProjectId,
    language: Language,
    pins: Pins,
    initial: Policy,
    mut expanded: Signal<bool>,
    reload: EventHandler<()>,
) -> Element {
    let mut draft = use_signal(|| initial.clone());
    let mut saved = use_signal(move || initial);
    let mut slot = use_signal(|| Slot::Worker);
    let mut busy = use_signal(|| false);
    let mut feedback = use_signal(|| None);
    let l = language;
    let policy = draft.read();
    let changed = *policy != *saved.read();
    let mode = policy.mode;
    let invalid = policy.validate().err();
    let current = slot();
    let pin = &pins.agents[&current];
    let choice = policy.preview(current, pin, None);
    let save = move |_| {
        if *busy.peek() || draft.peek().validate().is_err() {
            return;
        }
        let proposed = draft.peek().clone();
        busy.set(true);
        feedback.set(None);
        spawn(async move {
            let result =
                match crate::lifecycle::submit(Command::Routing(project, Box::new(proposed))).await
                {
                    Ok(Reply::Routing(result)) => *result,
                    _ => Err(Error::Storage),
                };
            match result {
                Ok(data) => {
                    saved.set(data.clone());
                    draft.set(data);
                    feedback.set(Some(Ok(())));
                }
                Err(e) => feedback.set(Some(Err(e))),
            }
            busy.set(false);
        });
    };
    let title = l.translated("Model routing", "Instradamento dei modelli");
    rsx! {
        button {id:"routing-open",class:"route-bar",aria_expanded:expanded(),"data-routing-revision":"{saved.read().revision}",
            onclick:move |_|expanded.toggle(),
            strong {"{title}"} span {"{l.routing_mode(saved.read().mode)} · r{saved.read().revision}"}
            if changed {small {{l.translated("Unsaved","Modifiche non salvate")}}}
            span {aria_hidden:"true",if expanded() {"−"}else{"+"}}
        }
        if expanded(){
            fieldset {class:"route-layout",disabled:busy(),
                div {
                    h2 {{l.translated("Execution profile","Profilo di esecuzione")}}
                    div {class:"route-modes",
                        for item in Mode::ALL {
                            button {key:"{item:?}","data-mode":"{item:?}",aria_pressed:item==mode,
                                onclick:move |_|{draft.write().mode=item;feedback.set(None);},"{l.routing_mode(item)}"}
                        }
                    }
                    p {"{l.strategy(mode)}"}
                    if mode==Mode::Custom {Priority {language,draft}}
                    label {class:"route-permit",
                        input {id:"routing-fallback",r#type:"checkbox",checked:policy.allow_fallback,onchange:move|e|{
                            draft.write().allow_fallback=e.checked();feedback.set(None);
                        }}
                        {l.translated("Allow the profile’s named fallback","Consenti l’alternativa indicata nel profilo")}
                    }
                    small {{l.translated("Only within the same target and subscription. No automatic retry.","Solo per la stessa destinazione e lo stesso abbonamento. Nessun nuovo tentativo automatico.")}}
                    div {class:"route-actions",
                        button {class:"primary",id:"routing-save",disabled:!changed||invalid.is_some(),onclick:save,
                            {l.translated("Save routing","Salva regole")}}
                        button {class:"text-link",onclick:move |_|reload.call(()),"{l.workspace().refresh}"}
                    }
                    if let Some(e)=invalid.or_else(||feedback().and_then(Result::err)){
                        small {role:"alert",class:"notice","{l.routing_error(e)}"}
                    }else if !changed && feedback()==Some(Ok(())) {
                        small {role:"status",{l.translated("Saved for future runs.","Salvato per le prossime esecuzioni.")}}
                    }
                }
                div {class:"route-preview",
                    h2 {{l.translated("Configuration preview","Anteprima configurazione")}}
                    div {class:"route-roles",
                        for item in Slot::ALL {
                            button {key:"{item:?}",aria_pressed:item==current,onclick:move |_|slot.set(item),"{l.slot(item)}"}
                        }
                    }
                    small {{l.translated("Before discovery, history and the explicit planning selection. Expand a model for its inputs.","Prima della verifica di disponibilità, della cronologia e della scelta del modello di pianificazione. Espandi un modello per i dettagli.")}}
                    Explanation {language,decision:choice}
                }
            }
        }
    }
}
