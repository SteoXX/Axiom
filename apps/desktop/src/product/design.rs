//! Local mockups contain only escaped text, trusted palette constants and the
//! journal's re-encoded raster. No provider, external URL or HTML interpreter.
use super::*;
use axiom_engine::product::{Concept, Design, Layout};
use std::{io::Read, path::Path};

fn layout(l: Language, form: Layout) -> (&'static str, &'static str) {
    match form {
        Layout::Sidebar => (
            l.translated("Workspace", "Area di lavoro"),
            l.translated(
                "Persistent navigation with a detailed task view",
                "Navigazione fissa con vista dettagliata dell’attività",
            ),
        ),
        Layout::Board => (
            l.translated("Board", "Bacheca"),
            l.translated(
                "A grid for scanning several sections together",
                "Una griglia per confrontare più sezioni",
            ),
        ),
        Layout::Focus => (
            l.translated("Focus", "In primo piano"),
            l.translated(
                "A single action first, with a guided sequence below",
                "Un’azione in primo piano e una sequenza guidata sotto",
            ),
        ),
    }
}

fn read_image(path: &Path) -> Option<Vec<u8>> {
    const LIMIT: u64 = 1024 * 1024;
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > LIMIT {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (!bytes.is_empty() && bytes.len() <= LIMIT as usize).then_some(bytes)
}

#[component]
fn Explore(l: Language, p: Product, editor: Editor, disabled: bool) -> Element {
    let id = p.project;
    let seq = p.sequence;
    let original = p
        .design
        .as_ref()
        .map(|d| d.style.clone())
        .unwrap_or_else(|| p.brief.get(Field::Style).into());
    let mut style = use_signal(|| {
        let draft = editor.draft.peek();
        draft
            .style
            .as_ref()
            .filter(|_| draft.sequence == Some(seq))
            .cloned()
            .unwrap_or_else(|| original.clone())
    });
    let mut image = use_signal(|| None::<Vec<u8>>);
    let mut reading = use_signal(|| false);
    let mut invalid = use_signal(|| false);
    let mut picker = use_signal(|| 0_u32);
    rsx! {
        div {class:"product-stack",
            label {{l.translated("Style and constraints","Stile e vincoli")}
                textarea {rows:2,disabled,value:"{style}",oninput:{let initial=original.clone();move |e:FormEvent|{style.set(e.value());editor.edit(seq,|d|d.style=(initial!=e.value()).then(||e.value()));}}}
            }
            if style()!=original {
                button {disabled,onclick:{let value=original.clone();move |_|{style.set(value.clone());editor.edit(seq,|d|d.style=None);}},"{l.catalog().cancel}"}
            }
            label {{l.translated("Optional reference · PNG or JPEG up to 1 MiB, 4096 × 4096","Riferimento facoltativo · PNG o JPEG fino a 1 MiB, 4096 × 4096")}
                for key in [picker()] {
                    input {key:"{key}",r#type:"file",accept:".png,.jpg,.jpeg",disabled:disabled||reading(),
                        onchange:move |evt|{
                            image.set(None);
                            invalid.set(false);
                            if let Some(file)=evt.files().first(){
                                let path=file.path();
                                reading.set(true);
                                spawn(async move{
                                    let data=tokio::task::spawn_blocking(move||read_image(&path)).await.ok().flatten();
                                    invalid.set(data.is_none());
                                    image.set(data);
                                    reading.set(false);
                                });
                            }
                        }}
                }
            }
            if invalid() {
                p {role:"alert",class:"notice",{l.translated("Select a smaller, readable image or remove the file.","Scegli un’immagine più piccola e leggibile o rimuovi il file.")}}
            }
            if image.read().is_some()||invalid(){
                button {onclick:move |_|{image.set(None);invalid.set(false);picker+=1;},{l.translated("Remove file","Rimuovi file")}}
            }
            small {{l.translated("Only the resized preview stays in your profile. Describe required details in the notes for implementation and review.","Solo l’anteprima ridimensionata resta nel profilo. Descrivi i dettagli necessari nelle note per sviluppo e revisione.")}}
            button {class:"primary explore-design",disabled:disabled||reading()||invalid(),
                onclick:move |_|editor.submit(id,seq,Action::Explore{style:style(),image:image()}),
                {l.translated("Create local layouts","Crea layout locali")}}
        }
    }
}

#[component]
pub(super) fn Compare(l: Language, p: Product, editor: Editor, disabled: bool) -> Element {
    let seq = p.sequence;
    let id = p.project;
    let restyling =
        editor.draft.read().sequence == Some(seq) && editor.draft.read().style.is_some();
    let mut enlarged = use_signal(|| None::<usize>);
    let pending = use_signal(|| {
        let draft = editor.draft.peek();
        draft
            .note
            .as_ref()
            .filter(|_| draft.sequence == Some(seq))
            .map(|(index, _)| *index)
    });
    rsx! {
        div {class:"product-stack",
            h2 {{l.translated("Explore visual directions","Esplora gli stili visivi")}}
            p {{l.translated("Local previews use your features and journey. No image service or paid call is used.","Le anteprime locali usano funzionalità e percorso utente. Nessun servizio di immagini o chiamata a pagamento.")}}
            if let Some(design)=&p.design {
                div {class:"product-actions",
                    strong {"{Page::Design.title(l)} · v{design.revision}"}
                    if !design.style.is_empty(){span {"{design.style}"}}
                }
                Reference {l,image:design.image.clone()}
                if design.accepted.is_some(){
                    p {class:"notice",{l.translated("Changing the selected design requires a new selection and roadmap approval.","Una modifica al design scelto richiede una nuova scelta e approvazione del piano.")}}
                }
                div {class:if enlarged().is_some(){"concept-grid enlarged"}else{"concept-grid"},
                    for (i,c) in design.concepts.iter().enumerate() {
                        if enlarged().is_none_or(|index|index==i) {
                            div {key:"{i}", class:"product-card product-stack concept-card","data-chosen":design.accepted==Some(i),
                                h3 {"{i+1} · {layout(l,c.layout).0}" if design.accepted==Some(i) {" ✓ " {l.translated("Selected","Selezionato")}}}
                                Preview {c:c.clone()}
                                p {"{layout(l,c.layout).1}"}
                                button {class:"enlarge",aria_expanded:enlarged()==Some(i),disabled:pending().is_some_and(|index|index!=i),
                                    onclick:move |_|enlarged.set(if enlarged().is_some(){None}else{Some(i)}),
                                    if enlarged().is_none() {{l.translated("Enlarge","Ingrandisci")}}else{{l.translated("Back to comparison","Torna al confronto")}}
                                }
                                Actions {l,c:c.clone(),i,editor,seq,accepted:design.accepted==Some(i),pending,disabled:disabled||restyling,
                                    submit:move |action|editor.submit(id,seq,action)}
                            }
                        }
                    }
                }
                details {class:"product-card",open:restyling,
                    summary {{l.translated("Start another design round","Avvia una nuova serie di design")}}
                    small {{l.translated("Earlier concepts and images remain in history. Attach a new reference if needed.","Le proposte precedenti e le immagini restano nella cronologia. Allega un nuovo riferimento se necessario.")}}
                    Explore {l,p:p.clone(),editor,disabled:disabled||pending().is_some()}
                }
            } else {
                div {class:"product-card", Explore {l,p:p.clone(),editor,disabled}}
            }
        }
    }
}

#[component]
fn Actions(
    l: Language,
    c: Concept,
    i: usize,
    editor: Editor,
    seq: i64,
    accepted: bool,
    mut pending: Signal<Option<usize>>,
    disabled: bool,
    submit: EventHandler<Action>,
) -> Element {
    let mut text = use_signal(|| {
        let draft = editor.draft.peek();
        draft
            .note
            .as_ref()
            .filter(|(index, _)| draft.sequence == Some(seq) && *index == i)
            .map(|(_, value)| value.clone())
            .unwrap_or_else(|| c.annotation.clone())
    });
    let dirty = *text.read() != c.annotation;
    let blocked = disabled || pending().is_some_and(|index| index != i);
    let rejected = !c.rejection.is_empty();
    rsx! {
        if rejected {
            p {class:"notice","{status(l,Status::Rejected)} · {c.rejection}"}
        } else {
            label {{l.translated("Notes or rejection reason","Note o motivo del rifiuto")}
                textarea {rows:2,disabled:blocked,value:"{text}",
                    oninput:{let original=c.annotation.clone();move |e:FormEvent|{let changed=original!=e.value();
                        pending.set(changed.then_some(i));
                        text.set(e.value());
                        editor.edit(seq,|d|d.note=changed.then(||(i,e.value())));}}
                }
            }
            div {class:"product-actions",
                if dirty {
                    button {disabled:blocked,onclick:{let original=c.annotation.clone(); move |_|{
                        text.set(original.clone());pending.set(None);editor.edit(seq,|d|d.note=None);
                    }},"{l.catalog().cancel}"}
                }
                button {class:"annotate",disabled:blocked||!dirty,onclick:move |_|submit.call(Action::Annotate(i,text())),{l.translated("Save notes","Salva note")}}
                button {class:"reject-concept",disabled:blocked||text.read().trim().is_empty(),onclick:move |_|submit.call(Action::RejectConcept(i,text())),{l.translated("Reject","Rifiuta")}}
            }
            if dirty {small {{l.translated("Save notes before choosing or varying this layout.","Salva le note prima di scegliere o variare il layout.")}}}
        }
        div {class:"product-actions",
            button {class:"vary",disabled:blocked||dirty,onclick:move |_|submit.call(Action::Vary(i)),{l.translated("Variation","Variante")}}
            if !rejected && !accepted {
                button {class:"primary choose",disabled:blocked||dirty,onclick:move |_|submit.call(Action::Choose(i)),{l.translated("Choose","Scegli")}}
            }
        }
    }
}

#[component]
fn Reference(l: Language, image: Option<String>) -> Element {
    rsx! {
        if let Some(url)=image && url.starts_with("data:image/png;base64,") {
            details {class:"product-card",
                summary {{l.translated("Supplied reference","Riferimento fornito")}}
                img {class:"concept-image",src:"{url}",alt:l.translated("Supplied visual reference","Riferimento visivo fornito")}
            }
        }
    }
}

#[component]
pub(super) fn Chosen(l: Language, p: Product) -> Element {
    rsx! {
        if let Some(d)=&p.design && let Some(i)=d.accepted && let Some(c)=d.concepts.get(i) {
            strong {{l.translated("Selected design","Design scelto")} " · v{d.revision} / {i+1}"}
            Preview {c:c.clone()}
            if !c.annotation.is_empty(){p {"{c.annotation}"}}
            details {summary {{l.translated("Implementation and visual QA reference","Riferimento per sviluppo e verifica visiva")}}
                code {{p.reference().unwrap_or_default()}}
            }
        }
    }
}

#[component]
pub(super) fn Archive(l: Language, design: Design) -> Element {
    rsx! {
        div {class:"product-stack",
            p {"{design.style}"}
            Reference {l,image:design.image}
            for (i,c) in design.concepts.iter().enumerate(){
                strong {"{i+1} · {layout(l,c.layout).0}" if design.accepted==Some(i) {" ✓ " {l.translated("Selected","Selezionato")}}}
                Preview {c:c.clone()}
                p {"{c.annotation}"}
                if !c.rejection.is_empty(){p {class:"notice","{status(l,Status::Rejected)} · {c.rejection}"}}
            }
        }
    }
}

#[component]
fn Preview(c: Concept) -> Element {
    let [bg, ink, accent] = c.palette.colors();
    rsx! {
        div {class:"concept-frame",style:"--paper:{bg}; --ink:{ink}; --brand:{accent}",
            match c.layout{
                Layout::Sidebar=>rsx!{
                    div {class:"concept mock-workspace",
                        div {class:"mock-nav",
                            svg {view_box:"0 0 24 24",width:20,height:20,fill:"currentColor","aria-hidden":"true",path {d:"M1 1h10v10H1zM13 1h10v10H13zM1 13h10v10H1zM13 13h10v10H13z"}}
                            for name in &c.sections {div {"{name}"}}
                        }
                        div {class:"mock-detail",
                            strong {"{c.title}"}
                            div {class:"mock-sheet",
                                b {"{c.sections.first().cloned().unwrap_or_default()}"}
                                div {class:"mock-lines","aria-hidden":"true"}
                            }
                            b {class:"mock-action","{c.action} →"}
                        }
                    }
                },
                Layout::Board=>rsx!{
                    div {class:"concept mock-board",
                        strong {"{c.title}"}
                        div {class:"mock-tiles",
                            for (i,name) in c.sections.iter().enumerate(){
                                div {b {"0{i+1}"} "{name}"}
                            }
                        }
                        b {class:"mock-action","＋ {c.action}"}
                    }
                },
                Layout::Focus=>rsx!{
                    div {class:"concept mock-focus",
                        div {class:"mock-orbit","aria-hidden":"true"}
                        strong {"{c.title}"}
                        b {class:"mock-action","{c.action} →"}
                        div {class:"mock-sequence",
                            for (i,name) in c.sections.iter().enumerate(){div {b {"{i+1}"} "{name}"}}
                        }
                    }
                },
            }
        }
    }
}
