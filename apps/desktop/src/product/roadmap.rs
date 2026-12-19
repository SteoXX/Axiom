use super::*;
use axiom_engine::product::Increment;

// Share labels and ordering between the editable plan and historical snapshots.
type Section = (&'static str, fn(&mut Proposal) -> &mut String);
fn sections(l: Language) -> [Section; 13] {
    [
        (l.translated("Specification", "Specifica"), |p| {
            &mut p.specification
        }),
        (l.translated("Architecture", "Architettura"), |p| {
            &mut p.architecture
        }),
        (l.translated("Technology stack", "Tecnologie"), |p| {
            &mut p.stack
        }),
        (l.translated("Rationale", "Motivazione"), |p| {
            &mut p.rationale
        }),
        (l.translated("Alternatives", "Alternative"), |p| {
            &mut p.alternatives
        }),
        (l.translated("Tradeoffs", "Compromessi"), |p| {
            &mut p.tradeoffs
        }),
        (label(l, Field::Assumptions), |p| &mut p.assumptions),
        (label(l, Field::Exclusions), |p| &mut p.exclusions),
        (l.translated("Test strategy", "Strategia di test"), |p| {
            &mut p.testing
        }),
        (
            l.translated("Definition of done", "Criteri di completamento"),
            |p| &mut p.completion,
        ),
        (l.translated("Risks", "Rischi"), |p| &mut p.risks),
        (
            l.translated("Run instructions", "Istruzioni di avvio"),
            |p| &mut p.run,
        ),
        (
            l.translated(
                "Open questions · leave blank if resolved",
                "Questioni aperte · lascia vuoto se risolte",
            ),
            |p| &mut p.open,
        ),
    ]
}

#[component]
pub(super) fn Plan(l: Language, p: Product, editor: Editor, disabled: bool) -> Element {
    let seq = p.sequence;
    let id = p.project;
    let draft = editor.draft.read();
    let edited = draft
        .proposal
        .as_ref()
        .filter(|_| draft.sequence == Some(seq));
    let editing = edited.is_some();
    let Some(mut plan) = edited.or(p.proposal.as_ref()).cloned() else {
        let manual = Proposal {
            specification: p.brief.get(Field::Idea).to_owned(),
            assumptions: p.brief.get(Field::Assumptions).to_owned(),
            exclusions: p.brief.get(Field::Exclusions).to_owned(),
            stack: p.brief.get(Field::Technology).to_owned(),
            completion: p.brief.get(Field::Acceptance).to_owned(),
            increments: vec![Increment {
                fields: p.uncovered().into_iter().collect(),
                ..Default::default()
            }],
            ..Default::default()
        };
        return rsx! {div { class:"product-card product-stack",
            h2 {{l.translated("Plan your first milestone","Pianifica la prima tappa")}}
            p {{l.translated("Use T3 Code for a proposal or write the roadmap offline.","Usa T3 Code per una proposta o scrivi il piano offline.")}}
            button {id:"manual-roadmap",disabled,onclick:move |_|editor.edit(seq,|d|d.proposal=Some(manual.clone())),
                {l.translated("Write a roadmap","Scrivi un piano")}}
        }};
    };
    let valid = plan.validate().is_ok();
    let count = plan.increments.len();
    rsx! {
        div {class:"product-card product-stack",
            div {class:"product-actions",
                h2 {"{Page::Roadmap.title(l)} · {count}"}
                if editing {
                    button {disabled,onclick:move |_|editor.edit(seq,|d|d.proposal=None),"{l.catalog().cancel}"}
                } else {
                    button {id:"edit-roadmap",disabled,onclick:{let original=plan.clone();move |_|editor.edit(seq,|d|d.proposal=Some(original.clone()))},
                        {l.translated("Edit roadmap","Modifica piano")}}
                }
            }
            if editing {
                p {{l.translated("Complete each section. Enter one criterion, command, dependency or relative path per line. Use unique IDs and depend only on earlier increments.","Completa ogni sezione. Inserisci un criterio, comando, dipendenza o percorso relativo per riga. Usa ID univoci e solo dipendenze da incrementi precedenti.")}}
                for (title,get) in sections(l) {
                    label {"{title}"
                        textarea {rows:2,disabled,initial_value:"{get(&mut plan)}",oninput:move |e|editor.edit(seq,|d|{
                            if let Some(plan)=&mut d.proposal {*get(plan)=e.value();}
                        })}
                    }
                }
                for (index,increment) in plan.increments.iter().enumerate() {
                    IncrementForm {key:"{index}-{count}",l,increment:increment.clone(),index,disabled,
                        change:move |next:Option<Increment>|editor.edit(seq,|d|{
                            if let Some(plan)=&mut d.proposal && let Some(item)=plan.increments.get_mut(index) {
                                if let Some(value)=next {*item=value;} else {plan.increments.remove(index);}
                            }
                        })}
                }
                button {disabled,onclick:move |_|editor.edit(seq,|d|if let Some(plan)=&mut d.proposal{plan.increments.push(Increment::default());}),
                    {l.translated("Add increment","Aggiungi incremento")}}
                if !valid {p {class:"notice",role:"status",{l.translated("Check required sections, IDs, field coverage, paths, commands and dependencies.","Verifica sezioni obbligatorie, ID, copertura dei campi, percorsi, comandi e dipendenze.")}}}
                button {class:"primary",id:"save-roadmap",disabled:disabled||!valid,onclick:move |_|editor.submit_draft(id,seq,|draft|draft.proposal.clone().map(Action::Edit)),
                    {l.translated("Save revision for review","Salva revisione da esaminare")}}
            } else {
                Overview {l,p}
            }
        }
    }
}

fn lines(value: String) -> Vec<String> {
    value
        .lines()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
        .collect()
}

#[component]
fn IncrementForm(
    l: Language,
    increment: Increment,
    index: usize,
    disabled: bool,
    change: EventHandler<Option<Increment>>,
) -> Element {
    // One local value collects rapid consecutive DOM events between renders.
    let mut entry = use_signal(|| increment.clone());
    let titles = [
        "ID",
        l.translated("Milestone", "Tappa"),
        l.translated("Title", "Titolo"),
        l.translated("Objective", "Obiettivo"),
        l.translated("Acceptance criteria", "Criteri di accettazione"),
        l.translated("Dependencies · optional IDs", "Dipendenze · ID facoltativi"),
        l.translated("Allowed paths", "Percorsi consentiti"),
        l.translated("Check commands", "Comandi di verifica"),
    ];
    let values = [
        increment.id.to_string(),
        increment.milestone,
        increment.title,
        increment.objective,
        increment.criteria.join("\n"),
        increment.depends.join("\n"),
        increment.scope.join("\n"),
        increment.checks.join("\n"),
    ];
    rsx! {
        fieldset {class:"product-stack", disabled,
            legend {{l.translated("Increment","Incremento")} " {index+1}"}
            div {class:"product-fields",
                for (i,text) in values.into_iter().enumerate(){
                    label {"{titles[i]}"
                        textarea {rows:2,initial_value:"{text}",oninput:move |e|{
                            let mut value=entry.write();
                            match i{
                                0=>value.id=e.value().into(),
                                1=>value.milestone=e.value(),
                                2=>value.title=e.value(),
                                3=>value.objective=e.value(),
                                4=>value.criteria=lines(e.value()),
                                5=>value.depends=lines(e.value()).into_iter().map(Into::into).collect(),
                                6=>value.scope=lines(e.value()),
                                _=>value.checks=lines(e.value()),
                            }
                            change.call(Some(value.clone()));
                        }}
                    }
                }
            }
            strong {{l.translated("Requirements covered","Requisiti coperti")}}
            div {class:"product-fields",
                for f in Field::ALL {
                    label {class:"product-check",
                        input {r#type:"checkbox",checked:increment.fields.contains(&f),onchange:move |e|{
                            let mut value=entry.write();
                            value.fields.retain(|field|*field!=f);
                            if e.checked(){value.fields.push(f);}
                            change.call(Some(value.clone()));
                        }}
                        "{label(l,f)}"
                    }
                }
            }
            button {onclick:move |_|change.call(None),{l.translated("Remove increment","Rimuovi incremento")}}
        }
    }
}

#[component]
fn Overview(l: Language, p: Product) -> Element {
    let Some(mut plan) = p.proposal else {
        return rsx! {};
    };
    rsx! {
        p {"{plan.specification}"}
        strong {"{plan.stack}"}
        for item in &plan.increments {
            div {class:if p.approved.contains(&item.id){"product-entry accepted"}else{"product-entry"},
                h3 {"{item.milestone} · {item.title}"}
                code {"{item.id}" if p.approved.contains(&item.id) {" · {status(l,Status::Approved)}"}}
                p {"{item.objective}"}
                for criterion in &item.criteria {p {"• {criterion}"}}
                details {summary {{l.translated("Scope, dependencies and checks","Ambito, dipendenze e verifiche")}}
                    p {{item.fields.iter().map(|f|label(l,*f)).collect::<Vec<_>>().join(" · ")}}
                    if !item.depends.is_empty() {p {"{l.workspace().depends} · " {item.depends.join(", ")}}}
                    code {{item.scope.join(" · ")}}
                    for check in &item.checks {code {"$ {check}"}}
                }
            }
        }
        for (title,get) in sections(l).into_iter().skip(1) {
            if !get(&mut plan).is_empty() {
                div {strong {"{title}"} p {"{get(&mut plan)}"}}
            }
        }
    }
}

#[component]
pub(super) fn Decision(l: Language, p: Product, editor: Editor, disabled: bool) -> Element {
    let seq = p.sequence;
    let id = p.project;
    let draft = editor.draft.read();
    let reason = if draft.sequence == Some(seq) {
        draft.rejection.clone()
    } else {
        String::new()
    };
    let missing = p.uncovered();
    let open = p
        .proposal
        .as_ref()
        .is_some_and(|plan| !plan.open.trim().is_empty());
    rsx! {
        if p.status==Status::Proposed {
            div {class:"product-card product-stack",
                h2 {{l.translated("Review this revision","Esamina questa revisione")}}
                small {{l.translated("Approval confirms the specification and milestones. Repository creation and execution require separate permission.","L’approvazione conferma la specifica e le tappe. La creazione del repository e l’esecuzione richiedono un’autorizzazione separata.")}}
                if open {p {class:"notice",{l.translated("Resolve open questions in Edit roadmap.","Risolvi le questioni aperte in Modifica piano.")}}}
                if !missing.is_empty(){
                    p {class:"notice",{l.translated("Assign these fields to increments","Assegna questi campi agli incrementi")} " · "
                        {missing.iter().map(|f|label(l,*f)).collect::<Vec<_>>().join(", ")}}
                }
                button {id:"approve-roadmap",class:"primary",disabled:disabled||open||!missing.is_empty()||(p.brief.visual && p.reference().is_none()),onclick:move |_|editor.submit(id,seq,Action::Approve),
                    {l.translated("Approve roadmap","Approva piano")}}
                details {class:"product-fold",summary {{l.translated("Request changes","Richiedi modifiche")}}
                    label {{l.translated("Reason","Motivo")}
                        textarea {rows:3,initial_value:"{reason}",disabled,oninput:move |e|editor.edit(seq,|d|d.rejection=e.value())}
                    }
                    button {disabled:disabled||reason.trim().is_empty(),onclick:move |_|editor.submit_draft(id,seq,|draft|Some(Action::Reject(draft.rejection.clone()))),
                        {l.translated("Reject this revision","Rifiuta questa revisione")}}
                }
            }
        } else if p.status!=Status::Approved {
            p {class:"notice",{l.translated("Edit and save the roadmap or regenerate it before approval.","Modifica e salva il piano o rigeneralo prima di approvarlo.")}}
        }
    }
}

#[component]
pub(super) fn History(l: Language, current: Product) -> Element {
    let id = current.project;
    let history = use_resource(move || async move {
        journal()
            .await
            .map_err(|_| Error::Storage)?
            .product_sequences(id)
            .await
    });
    let mut selected = use_signal(|| None::<i64>);
    rsx! {
        match history.read().as_ref(){
            Some(Ok(rows)) if rows.is_empty()=>rsx!{p {{l.translated("Save the brief to start its history.","Salva i requisiti per iniziare la cronologia.")}}},
            Some(Ok(rows))=>{
                let earlier=rows.iter().rev().copied().filter(|seq|*seq<current.sequence);
                let previous=earlier.clone().find(|seq|selected().is_none_or(|s|*seq==s));
                rsx!{
                    div {class:"product-stack",
                        if let Some(before)=previous {
                            label {{l.translated("Compare with an earlier revision","Confronta con una revisione precedente")}
                                select {onchange:move |e|selected.set(e.value().parse().ok()),
                                    for row in earlier {
                                        option {value:"{row}",selected:row==before,"v{row}"}
                                    }
                                }
                            }
                        }
                        div {class:"product-comparison",
                            for seq in previous {Earlier {key:"{seq}",l,id,seq}}
                            Snapshot {l,p:current.clone()}
                        }
                    }
                }
            },
            Some(Err(e))=>rsx!{p {class:"notice","{message(l,Operation::Finished(Err(*e)))}"}},
            None=>rsx!{p {role:"status","{l.catalog().loading}"}},
        }
    }
}

#[component]
fn Earlier(l: Language, id: ProjectId, seq: i64) -> Element {
    let source = use_resource(move || async move {
        journal()
            .await
            .map_err(|_| Error::Storage)?
            .product_at(id, seq)
            .await
    });
    rsx! {
        match source.read().as_ref(){
            Some(Ok(p))=>rsx!{Snapshot {l,p:p.clone()}},
            Some(Err(e))=>rsx!{p {role:"alert",class:"notice","{message(l,Operation::Finished(Err(*e)))}"}},
            None=>rsx!{p {role:"status","{l.catalog().loading}"}},
        }
    }
}

#[component]
fn Snapshot(l: Language, p: Product) -> Element {
    rsx! {
        div {class:"product-card product-stack",
            h2 {"v{p.sequence} · {status(l,p.status)}"}
            if let Some(run)=p.planning {code {"T3 Code · {run}"}}
            if let Some(build)=&p.build {
                div {class:"product-entry",
                    h3 {"{delivery::phase(l,build.phase)}"}
                    if let Some(run)=build.active {code {"{run}"}}
                    for checkpoint in &build.checkpoints {
                        strong {{checkpoint.increments.join(" · ")}}
                        code {"{checkpoint.head}"}
                        for check in &checkpoint.checks {code {"✓ {check}"}}
                    }
                }
            }
            for f in Field::ALL {
                if !p.brief.get(f).is_empty(){div {strong {"{label(l,f)}"} p {"{p.brief.get(f)}"}}}
            }
            if p.brief.visual {strong {{l.translated("Visual product","Prodotto con interfaccia")}}}
            for question in &p.questions {
                div {strong {"{question.question}"} p {"{question.reason}"}
                    for choice in &question.choices {p {"{choice.label} · {choice.consequence}"}}
                }
            }
            for (q,a) in &p.answers {div {strong {"{q}"} p {"{a}"}}}
            if !p.rejection.is_empty(){p {class:"notice","{p.rejection}"}}
            if let Some(design)=&p.design {
                details {class:"product-fold",summary {"{Page::Design.title(l)} · v{design.revision}"}
                    design::Archive {l,design:design.clone()}
                }
            }
            Overview {l,p}
        }
    }
}
