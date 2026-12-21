use super::*;
use crate::workspace::Sessions;
use axiom_engine::decisions::Question;

type Pending = Resource<Result<Vec<(String, Product)>, Error>>;

pub(crate) fn needs_decision(p: &Product) -> bool {
    p.status == Status::Questions
        || (p.status == Status::Proposed && p.brief.visual && p.reference().is_none())
}

pub(crate) fn use_pending(project: Option<ProjectId>) -> Pending {
    use_resource(move || {
        crate::lifecycle::epoch();
        async move {
            let db = journal().await.map_err(|_| Error::Storage)?;
            let catalog = db.catalog().await.map_err(|_| Error::Storage)?;
            let mut rows = Vec::new();
            for entry in catalog.projects {
                if entry.archived || project.is_some_and(|id| entry.id != id) {
                    continue;
                }
                let p = db.product(entry.id).await?;
                if needs_decision(&p) {
                    rows.push((entry.name, p));
                }
            }
            Ok(rows)
        }
    })
}

pub(crate) fn pending_count(products: Pending) -> usize {
    products
        .read()
        .as_ref()
        .and_then(|v| v.as_ref().ok())
        .map_or(0, Vec::len)
}

#[component]
pub(crate) fn Decisions(language: Language, products: Pending) -> Element {
    let l = language;
    let sessions = use_context::<Sessions>();
    rsx! {
        match products.read().as_ref(){
            Some(Ok(rows))=>rsx!{
                for (name,p) in rows {
                    if let Some(session)=sessions.existing(p.project){
                        PendingProduct {key:"{p.project}-{p.sequence}",l,name:name.clone(),p:p.clone(),editor:session.product}
                    }
                }
            },
            Some(Err(e))=>rsx!{p {class:"notice",role:"alert","{message(l,Operation::Finished(Err(*e)))}"}},
            None=>rsx!{},
        }
    }
}

#[component]
fn PendingProduct(l: Language, name: String, p: Product, editor: Editor) -> Element {
    let op = (editor.operation)();
    let busy = op == Operation::Pending;
    let draft = editor.draft.read();
    let changed = draft.conflicts_with_design(&p);
    let seq = p.sequence;
    rsx! {
        div {class:"product product-decision","data-revision":"{seq}",
            style {{include_str!("style.css")} {include_str!("design.css")}}
            h2 {"{name} · {l.view(crate::canvas::WorkspaceView::Product)}"}
            if p.status==Status::Questions {
                Group {l,p,editor,busy}
            } else {
                if changed {
                    p {class:"notice",{l.translated("Finish your edits in New software before choosing a design.","Completa le modifiche in Nuovo software prima di scegliere un design.")}}
                }
                design::Compare {l,p,editor,disabled:busy||changed}
            }
            small {role:"status","{message(l,op)}"}
        }
    }
}

#[component]
pub(super) fn Group(l: Language, p: Product, editor: Editor, busy: bool) -> Element {
    let seq = p.sequence;
    let id = p.project;
    let n = p.questions.len();
    let draft = editor.draft.read();
    let answers = if draft.sequence == Some(seq) && draft.answers.len() == n {
        draft.answers.clone()
    } else {
        vec![String::new(); n]
    };
    let changed =
        draft.sequence == Some(seq) && draft.brief.as_ref().is_some_and(|b| b != &p.brief);
    rsx! {
        div {class:"product-card product-stack product-questions",
            h2 {{l.translated("Clarify your brief","Chiarisci i requisiti")} " · v{seq}"}
            p {"{p.brief.get(Field::Idea)}"}
            for (i,q) in p.questions.iter().enumerate(){
                Prompt {key:"{id}-{seq}-{i}",l,q:q.clone(),value:answers[i].clone(),disabled:busy||changed,edit:move |answer|{
                    editor.edit(seq,|d|{d.answers.resize(n,String::new());d.answers[i]=answer;})
                }}
            }
            if changed {p {class:"notice",{l.translated("Saving your edited brief will close these questions.","Il salvataggio dei requisiti modificati chiuderà queste domande.")}}}
            div {class:"product-actions",
                button {class:"primary",disabled:busy||changed||answers.iter().any(|a|a.trim().is_empty()),
                    onclick:move |_|editor.submit_draft(id,seq,|draft|Some(Action::Answer(draft.answers.clone()))),
                    {l.translated("Save answers","Salva risposte")}}
                small {{l.translated("Continue in New software when ready. No turn starts now.","Continua in Nuovo software quando vuoi. Nessun turno viene avviato ora.")}}
            }
        }
    }
}

#[component]
fn Prompt(
    l: Language,
    q: Question,
    value: String,
    disabled: bool,
    edit: EventHandler<String>,
) -> Element {
    rsx! {
        fieldset {class:"product-stack",disabled,
            legend {"{q.question}"}
            p {"{q.reason}"}
            div {class:"product-fields",
                for (i,option) in q.choices.iter().enumerate() {
                    button {class:"product-stack",aria_pressed:value==option.label,
                        onclick:{let text=option.label.clone();move |_|edit.call(text.clone())},
                        strong {"{option.label}" if Some(i as u8+1)==q.recommended {" · {l.inbox().suggested}"}}
                        span {"{option.consequence}"}
                        if let Some(preview)=&option.preview {
                            span {{preview.fields.join(" · ")}}
                        }
                    }
                }
            }
            label {"{l.inbox().answer}"
                textarea {rows:2,value:"{value}",oninput:move |e|edit.call(e.value())}
            }
        }
    }
}
