use super::*;

const MODELS: [Model; 4] = [
    Model::SolMedium,
    Model::SolHigh,
    Model::TerraHigh,
    Model::AstraHigh,
];

pub(super) fn model_key(model: Option<Model>) -> String {
    model.map_or_else(|| "Inherit".into(), |m| format!("{m:?}"))
}

fn copy_profile(profile: &Profile, preferred: Option<Model>) -> Change {
    let Some(model) = preferred else {
        return Change::Duplicate(profile.id);
    };
    let mut definition = profile.definition.clone();
    definition.preferred = Some(model);
    Change::Create(profile.role, definition)
}

#[component]
fn ModelChoice(language: Language, fallback: bool, mut draft: Signal<Definition>) -> Element {
    let (label, empty, current) = if fallback {
        (
            language.translated("Fallback", "Alternativa"),
            language.translated("None", "Nessuna"),
            draft.read().fallback,
        )
    } else {
        (
            language.translated("Preferred model", "Modello preferito"),
            language.translated("Use run selection", "Usa la scelta della richiesta"),
            draft.read().preferred,
        )
    };
    let id = if fallback {
        "agent-fallback"
    } else {
        "agent-preferred"
    };
    rsx! {
        label { "{label}"
            select {id, onchange:move |event| {
                let model=event.value().parse::<usize>().ok().and_then(|i| MODELS.get(i).copied());
                if fallback {draft.write().fallback=model;}else{draft.write().preferred=model;}
            },
                option {value:"",selected:current.is_none(),"{empty}"}
                for (i,model) in MODELS.into_iter().enumerate(){
                    option {value:"{i}",selected:Some(model)==current,"{language.model(model)}"}
                }
            }
        }
    }
}

fn lines(value: &str) -> Vec<String> {
    value
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

#[component]
fn Fields(
    language: Language,
    mut draft: Signal<Definition>,
    mut numbers: Signal<[String; 3]>,
) -> Element {
    let l = language;
    let d = draft.read();
    let titles = [
        l.translated("Launch timeout (s)", "Attesa avvio (s)"),
        l.translated("Launch budget", "Numero di avvii"),
        l.translated("Delegation depth", "Profondità di delega"),
    ];
    rsx! {
        div {class:"agent-fields",
            div {class:"agent-inputs identity",
                label {{l.translated("Icon","Icona")} input {id:"agent-icon",value:"{d.icon}",oninput:move |e|draft.write().icon=e.value()}}
                label {{l.translated("Name","Nome")} input {id:"agent-name",value:"{d.name}",oninput:move |e|draft.write().name=e.value()}}
            }
            label {{l.translated("Purpose","Scopo")} input {id:"agent-purpose",value:"{d.purpose}",oninput:move |e|draft.write().purpose=e.value()}}
            label {{l.translated("Instructions","Istruzioni")} textarea {id:"agent-instructions",rows:3,initial_value:"{d.instructions}",oninput:move |e|draft.write().instructions=e.value()}}
            div {class:"agent-inputs",
                ModelChoice {language, fallback:false,draft}
                ModelChoice {language, fallback:true,draft}
            }
            div {class:"agent-inputs",
                label {{l.translated("Target","Destinazione")}
                    select {id:"agent-target",onchange:move |e|draft.write().target=if e.value()=="local"{Target::Local}else{Target::Linked},
                        option {value:"local",selected:d.target==Target::Local,"{l.workspace().local}"}
                        option {value:"linked",selected:d.target==Target::Linked,"{l.workspace().linked}"}
                    }
                }
                label {{l.translated("Billing class","Fatturazione")}
                    select {id:"agent-billing",onchange:move |e|draft.write().billing=if e.value()=="included"{Billing::Subscription}else{Billing::Paid},
                        option {value:"included",selected:d.billing==Billing::Subscription,{l.translated("Subscription","Abbonamento")}}
                        option {value:"paid",selected:d.billing==Billing::Paid,{l.translated("Paid API · requires consent","API a pagamento · consenso necessario")}}
                    }
                }
            }
            div {class:"agent-inputs limits",
                for (index,title) in titles.into_iter().enumerate(){
                    label {"{title}"
                        input {id:"agent-limit-{index}",r#type:"number",min:if index==0{"1"}else{"0"},max:if index==0{"30"}else{"65535"},
                            value:"{numbers.read()[index]}", oninput:move |e|numbers.write()[index]=e.value()}
                    }
                }
            }
            small {{l.translated("Timeout 1–30 s. Limits 0–65535. Zero denies the action. Project ceilings still apply.","Attesa 1–30 s. Limiti 0–65535. Lo zero vieta l’azione. Restano validi i limiti del progetto.")}}
            fieldset {
                legend {{l.translated("Allowed tools","Strumenti consentiti")}}
                div {class:"agent-tools",
                    for tool in Tool::ALL {
                        label {input {id:"agent-tool-{tool:?}",r#type:"checkbox",checked:d.tools.contains(&tool),onchange:move |e|{
                            if e.checked(){draft.write().tools.insert(tool);}else{draft.write().tools.remove(&tool);}
                        }} "{l.tool(tool)}"}
                    }
                }
            }
            label {{l.translated("File scope","Ambito dei file")}
                textarea {id:"agent-files",rows:2,placeholder:l.translated("Relative paths, one per line. Blank uses provider defaults.","Percorsi relativi, uno per riga. Vuoto usa l’ambito del fornitore."),
                    initial_value:d.files.join("\n"),oninput:move |e|draft.write().files=lines(&e.value())}
            }
            div {class:"agent-inputs",
                label {{l.translated("Skills","Competenze")}
                    textarea {id:"agent-skills",rows:2,initial_value:d.skills.join("\n"),oninput: move |e|draft.write().skills=lines(&e.value())}
                }
                label {{l.translated("MCP servers","Server MCP")}
                    textarea {id:"agent-mcp",rows:2,initial_value:d.mcp.join("\n"),oninput:move |e|draft.write().mcp=lines(&e.value())}
                }
            }
            small {{l.translated("One binding ID per line. Do not enter credentials.","Un identificativo per riga. Non inserire credenziali.")}}
        }
    }
}

fn validated(mut definition: Definition, numbers: &[String; 3]) -> Option<Definition> {
    definition.timeout_secs = numbers[0].parse().ok()?;
    definition.budget = numbers[1].parse().ok()?;
    definition.depth = numbers[2].parse().ok()?;
    definition.validate().ok()?;
    Some(definition)
}

#[component]
pub(super) fn Editor(
    language: Language,
    profile: Profile,
    selected: Vec<Slot>,
    locked: bool,
    submit: EventHandler<Change>,
) -> Element {
    let l = language;
    let id = profile.id;
    let original = &profile.definition;
    let mut copy_model = use_signal(|| None);
    let draft = use_signal(|| original.clone());
    let numbers = use_signal(|| {
        [
            original.timeout_secs.to_string(),
            original.budget.to_string(),
            original.depth.to_string(),
        ]
    });
    let candidate = validated(draft.read().clone(), &numbers.read());
    let dirty = candidate.as_ref() != Some(original);
    let supported = candidate
        .as_ref()
        .is_some_and(|d| Slot::ALL.into_iter().any(|slot| d.supported(slot)));
    let name = l.agent_name(&profile);
    let role = l.agent_role(profile.role);
    let template = profile.clone();
    rsx! {
        div {class:"agent-panel","data-profile-id":"{id}","data-profile-version":"{profile.revision}",
            div {class:"agent-toolbar",
                div {class:"agent-heading",
                    span {class:"agent-symbol","{original.icon}"}
                    div {h2 { "{name}" } small {
                        if profile.builtin {{l.translated("Built-in profile","Profilo predefinito")}}
                        else {"{role.0} · " {l.translated("Project copy","Copia del progetto")}}
                        " · v{profile.revision}"
                    }}
                }
                if !profile.builtin {
                    button { id:"agent-duplicate", disabled:locked||dirty,onclick:move |_|submit.call(Change::Duplicate(id)),{l.translated("Duplicate","Duplica")}}
                }
            }
            div {class:"agent-use",
                h3 {{l.translated("Use for new runs","Usa per le prossime esecuzioni")}}
                div {class:"agent-actions",
                    for slot in Slot::ALL {
                        button {id:"agent-select-{slot:?}",disabled:locked||dirty||selected.contains(&slot),aria_pressed:selected.contains(&slot),
                            onclick:move |_|submit.call(Change::Select(slot,id)),
                            if selected.contains(&slot) {"✓ "}"{l.slot(slot)}"
                        }
                    }
                }
                if dirty {
                    small {{l.translated("Save the revision before assigning a role.", "Salva la revisione prima di assegnare un ruolo.")}}
                } else if !profile.builtin {
                    small {{l.translated("Custom planning needs a dedicated T3 worker profile. An unsupported selection blocks launch.","La pianificazione personalizzata richiede un profilo T3 dedicato. Una scelta non supportata blocca l’avvio.")}}
                }
            }
            if profile.builtin {
                p {"{role.1}"}
                p {{l.translated("Duplicate this profile to customize it. Its original settings stay available.","Duplica il profilo per personalizzarlo. Le impostazioni originali restano disponibili.")}}
                div {class:"agent-copy",
                    label {r#for:"agent-copy-model",{l.translated("Model for the project copy","Modello della copia del progetto")}}
                    select {id:"agent-copy-model",disabled:locked,onchange:move |event| {
                        copy_model.set(event.value().parse::<usize>().ok().and_then(|i|MODELS.get(i).copied()));
                    },
                        option {value:"",selected:copy_model().is_none(),{l.translated("Use run selection","Usa la scelta della richiesta")}}
                        for (i,model) in MODELS.into_iter().enumerate() {
                            option {value:"{i}",selected:Some(model)==copy_model(),"{l.model(model)}"}
                        }
                    }
                    button { id:"agent-duplicate",class:"primary", "data-model":model_key(copy_model()), disabled:locked,
                        onclick:move |_|submit.call(copy_profile(&template, copy_model())),
                        {l.translated("Duplicate","Duplica")}
                    }
                }
                div { class:"agent-baseline",
                    h3 {{l.translated("Execution defaults","Impostazioni di esecuzione")}}
                    dl {
                        dt {{l.translated("Model","Modello")}} dd {{l.translated("Run selection","Scelta della richiesta")}}
                        dt {{l.translated("Target","Destinazione")}} dd {"T3 Code · {l.workspace().local}"}
                        dt {{l.translated("Billing","Fatturazione")}} dd {{l.translated("Subscription","Abbonamento")}}
                        dt {{l.translated("Launch timeout","Attesa avvio")}} dd {"{original.timeout_secs} s"}
                        dt {{l.translated("Delegation","Delega")}} dd {{l.translated("Run ceiling","Limite di esecuzione")}}
                        dt {{l.translated("Tools","Strumenti")}} dd {{tool_names(l,original)}}
                    }
                    small {{l.translated("Provider defaults for files. No extra skills or MCP servers.","Ambito dei file del fornitore. Nessuna competenza o server MCP aggiuntivo.")}}
                }
            }else{
                fieldset {class:"agent-form",disabled:locked,Fields {language,draft,numbers}}
                if candidate.is_none(){
                    p {role:"alert",class:"notice","{l.agent_error(Error::Invalid)}"}
                }else if !supported {
                    p {id:"agent-unsupported",role:"status",class:"notice","{l.agent_error(Error::Unsupported)}"}
                }
                div {class:"agent-actions",
                    button {id:"agent-save",class:"primary",disabled:locked||!dirty||candidate.is_none(),onclick:move |_|{
                        if let Some(d)=validated(draft.peek().clone(),&numbers.peek()) {submit.call(Change::Save(id,d));}
                    },{l.translated("Save revision","Salva revisione")}}
                    button {id:"agent-reset",disabled:locked,onclick:move |_|submit.call(Change::Reset(id)),{l.translated("Reset to built-in","Ripristina predefinito")}}
                }
            }

        }
    }
}

pub(super) fn tool_names(l: Language, d: &Definition) -> String {
    if d.tools.is_empty() {
        return l.translated("None", "Nessuno").into();
    }
    d.tools
        .iter()
        .map(|t| l.tool(*t))
        .collect::<Vec<_>>()
        .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_copies_preserve_grants_and_need_independent_assignment() {
        let mut catalog = Catalog::default();
        for slot in [Slot::Worker, Slot::Reviewer] {
            let original = catalog.selected(slot).clone();
            let change = copy_profile(&original, Some(Model::TerraHigh));
            catalog = catalog.changed(change).unwrap();
            assert_eq!(catalog.selected(slot), &original);
            let copy = catalog.profiles.last().unwrap();
            let mut expected = original.definition;
            expected.preferred = Some(Model::TerraHigh);
            assert_eq!(copy.definition, expected);
            let id = copy.id;
            catalog = catalog.changed(Change::Select(slot, id)).unwrap();
        }
        let pins = catalog.pins();
        assert_ne!(
            pins.agents[&Slot::Worker].profile.id,
            pins.agents[&Slot::Reviewer].profile.id
        );
        for slot in Slot::ALL {
            assert_eq!(
                pins.agents[&slot].profile.definition.preferred,
                (slot != Slot::Planner).then_some(Model::TerraHigh)
            );
        }
    }

    #[test]
    fn invalid_numbers_do_not_reuse_the_last_valid_ceiling() {
        let d = Role::Developer.definition();
        for n in ["", "-1", "1.5", "65536"] {
            assert!(validated(d.clone(), &["30".into(), n.into(), "1".into()]).is_none());
        }
        let off = validated(d, &["1".into(), "0".into(), "0".into()]).unwrap();
        assert!(!off.supported(Slot::Worker));
    }
}
