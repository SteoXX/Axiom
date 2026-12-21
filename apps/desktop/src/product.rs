//! Per-project drafts live in Canvas. Commands always refer to the displayed
//! journal revision. Reopening a project or a decision never resubmits work.
mod delivery;
mod design;
mod questions;
mod roadmap;

use crate::{
    canvas::spawn_for_tool,
    discovery::Report,
    messages::Language,
    workspace::{journal, ready},
};
use axiom_background::workflows::{Command, Reply};
use axiom_engine::{
    catalog::Project,
    clarification::ProjectId,
    ids::RunId,
    planning::Model,
    product::{Action, Brief, Error, Field, Product, Proposal, Status},
};
use dioxus::prelude::*;
pub(crate) use questions::{Decisions, needs_decision, pending_count, use_pending};

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Editor {
    operation: Signal<Operation>,
    draft: Signal<Draft>,
}

#[derive(Default)]
struct Draft {
    sequence: Option<i64>,
    brief: Option<Brief>,
    proposal: Option<Proposal>,
    answers: Vec<String>,
    rejection: String,
    note: Option<(usize, String)>,
    style: Option<String>,
}

impl Draft {
    fn conflicts_with_design(&self, p: &Product) -> bool {
        self.sequence == Some(p.sequence)
            && (self.proposal.is_some()
                || self.brief.as_ref().is_some_and(|b| b != &p.brief)
                || !self.rejection.is_empty())
    }
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Operation {
    #[default]
    Idle,
    Pending,
    Inspected,
    Finished(Result<(), Error>),
}

impl Editor {
    pub fn new() -> Self {
        Self {
            operation: Signal::new(Operation::Idle),
            draft: Signal::new(Draft::default()),
        }
    }

    fn edit(mut self, sequence: i64, update: impl FnOnce(&mut Draft)) {
        if *self.operation.peek() == Operation::Pending {
            return;
        }
        let mut draft = self.draft.write();
        if draft.sequence.is_some_and(|s| s > sequence) {
            return;
        }
        if draft.sequence != Some(sequence) {
            *draft = Draft {
                sequence: Some(sequence),
                ..Default::default()
            };
        }
        update(&mut draft);
    }

    // A final input and a click can arrive in one WebView batch. Read
    // the latest fields at the click, not from the preceding render.
    fn submit_draft(
        self,
        project: ProjectId,
        sequence: i64,
        action: impl FnOnce(&Draft) -> Option<Action>,
    ) {
        let draft = self.draft.peek();
        if draft.sequence == Some(sequence)
            && let Some(value) = action(&draft)
        {
            self.submit(project, sequence, value);
        }
    }

    fn submit(self, project: ProjectId, sequence: i64, action: Action) {
        self.dispatch(
            sequence,
            Command::Product(project, sequence, Box::new(action)),
        );
    }

    fn dispatch(mut self, sequence: i64, command: Command) {
        if *self.operation.peek() == Operation::Pending {
            return;
        }
        self.operation.set(Operation::Pending);
        spawn_for_tool(self.operation, async move {
            let inspecting = matches!(&command,Command::Build(_,_,action) if matches!(action.as_ref(),axiom_engine::product::build::Action::Inspect));
            let response = crate::lifecycle::submit(command).await;
            let result = match response {
                Ok(Reply::Product(result)) => result,
                Err(axiom_background::Error::Paused | axiom_background::Error::Reconciling) => {
                    Err(Error::Denied)
                }
                _ => Err(Error::Uncertain),
            };
            if result.is_ok() && self.draft.peek().sequence == Some(sequence) {
                self.draft.set(Draft::default());
            }
            self.operation.set(if inspecting && result.is_ok() {
                Operation::Inspected
            } else {
                Operation::Finished(result)
            });
        });
    }
}

fn message(l: Language, operation: Operation) -> &'static str {
    match operation {
        Operation::Idle => "",
        Operation::Inspected => l.translated("Inspection complete", "Verifica completata"),
        Operation::Pending => l.translated("Waiting for the engine…","In attesa del motore…"),
        Operation::Finished(Ok(())) => l.translated("Revision recorded","Revisione registrata"),
        Operation::Finished(Err(error)) => match error {
            Error::Stale => l.translated("This revision changed. Refresh and review the latest version.","Revisione modificata. Aggiorna e controlla l’ultima versione."),
            Error::ReviewTooLarge => l.review_error(axiom_engine::feature::Error::ReviewTooLarge),
            Error::UnsupportedPatch => l.review_error(axiom_engine::feature::Error::UnsupportedPatch),
            Error::PatchTooLarge => l.review_error(axiom_engine::feature::Error::PatchTooLarge),
            Error::ArchiveTooLarge => l.review_error(axiom_engine::feature::Error::ArchiveTooLarge),
            Error::Unavailable => l.translated("Check T3 Code, the planning model and project access.","Verifica T3 Code, il modello di pianificazione e l’accesso al progetto."),
            Error::Storage => l.translated("Could not read the journal. Check the profile and refresh.","Impossibile leggere il registro. Verifica il profilo e aggiorna."),
            Error::Denied => l.translated("Check the engine status, project permissions and required decisions.","Verifica lo stato del motore, i permessi del progetto e le decisioni richieste."),
            Error::Uncertain => l.translated("Outcome unknown. Inspect the saved operation before continuing.","Esito incerto. Verifica l’operazione salvata prima di continuare."),
            Error::Invalid => l.translated("Check required fields, dependencies, commands and any supplied image. An invalid planning response also stops generation.","Controlla campi obbligatori, dipendenze, comandi ed eventuali immagini. Anche una risposta non valida interrompe la generazione."),
        }
    }
}

fn status(l: Language, s: Status) -> &'static str {
    match s {
        Status::Draft => l.translated("Draft", "Bozza"),
        Status::Planning => l.translated("Planning", "Pianificazione"),
        Status::Questions => l.translated("Needs input", "Decisioni richieste"),
        Status::Proposed => l.translated("Ready for review", "Da esaminare"),
        Status::Rejected => l.translated("Rejected", "Rifiutata"),
        Status::Approved => l.translated("Approved", "Approvata"),
    }
}

fn label(l: Language, field: Field) -> &'static str {
    match field {
        Field::Idea => l.translated("What do you want to build?", "Cosa vuoi creare?"),
        Field::Goals => l.translated("Goals", "Obiettivi"),
        Field::Users => l.translated("Who will use it?", "Chi lo userà?"),
        Field::Features => l.translated("Essential features", "Funzionalità essenziali"),
        Field::Journey => l.translated("Main user journey", "Percorso utente principale"),
        Field::Functional => l.translated("Functional requirements", "Requisiti funzionali"),
        Field::Quality => l.translated("Quality and performance", "Qualità e prestazioni"),
        Field::Platforms => l.translated("Target platforms", "Piattaforme di destinazione"),
        Field::Technology => l.translated("Technology preferences", "Preferenze tecnologiche"),
        Field::Style => l.translated("Visual direction", "Stile visivo"),
        Field::Assumptions => l.translated("Assumptions", "Ipotesi"),
        Field::Exclusions => l.translated("Out of scope", "Fuori ambito"),
        Field::Acceptance => l.translated(
            "How will you verify success?",
            "Come verificherai il risultato?",
        ),
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Page {
    Brief,
    Roadmap,
    Design,
    Delivery,
    History,
}

impl Page {
    fn title(self, l: Language) -> &'static str {
        match self {
            Self::Brief => l.translated("Brief", "Requisiti"),
            Self::Roadmap => l.translated("Roadmap", "Piano di sviluppo"),
            Self::Design => l.translated("Design", "Design"),
            Self::Delivery => l.translated("Build and delivery", "Sviluppo e consegna"),
            Self::History => l.translated("Decision history", "Cronologia decisioni"),
        }
    }
}

#[component]
pub(crate) fn Studio(
    project: Project,
    language: Language,
    discovery: Report,
    editor: Editor,
    track: EventHandler<RunId>,
) -> Element {
    let l = language;
    let id = project.id;
    let mut source = use_resource(move || {
        crate::lifecycle::epoch();
        editor.operation.read();
        async move {
            journal()
                .await
                .map_err(|_| Error::Storage)?
                .product(id)
                .await
        }
    });
    let op = (editor.operation)();
    rsx! {
        section {class:"workspace product",
            style {{include_str!("product/style.css")} {include_str!("product/design.css")}}
            div {class:"workspace-title",
                div {
                    h1 {{l.view(crate::canvas::WorkspaceView::Product)}}
                    p {"{project.name}" if project.archived {" · {l.catalog().archived}"}}
                }
                div {class:"product-actions",
                    if op!=Operation::Idle {
                        small {role:if matches!(op,Operation::Finished(Err(_))){"alert"}else{"status"},
                            class:if matches!(op,Operation::Finished(Err(_))){"notice"},
                            "{message(l,op)}"
                        }
                    }
                    button {id:"product-refresh", onclick:move |_|source.restart(), "{l.workspace().refresh}"}
                }
            }
            match source.read().as_ref(){
                None=>rsx!{p {role:"status","{l.catalog().loading}"}},
                Some(Err(e))=>rsx!{p {role:"alert",class:"notice","{message(l,Operation::Finished(Err(*e)))}"}},
                Some(Ok(p))=>rsx!{
                    for key in [(id,p.sequence)] {
                        Revision {key:"{key:?}", l, p:p.clone(), editor, online:ready(discovery), archived:project.archived,track}
                    }
                }
            }
        }
    }
}

#[component]
fn Revision(
    l: Language,
    p: Product,
    editor: Editor,
    online: bool,
    archived: bool,
    track: EventHandler<RunId>,
) -> Element {
    let seq = p.sequence;
    let id = p.project;
    let mut page = use_signal(|| {
        if p.status == Status::Approved {
            Page::Delivery
        } else if p
            .design
            .as_ref()
            .is_some_and(|d| d.revision == seq && d.accepted.is_none())
        {
            Page::Design
        } else if p.proposal.is_some()
            && matches!(
                p.status,
                Status::Proposed | Status::Approved | Status::Rejected
            )
        {
            Page::Roadmap
        } else {
            Page::Brief
        }
    });
    let locked = (editor.operation)() == Operation::Pending || archived;
    let disabled = locked || p.build.as_ref().is_some_and(|b| !b.editable());
    let designing = editor.draft.read().sequence == Some(seq)
        && (editor.draft.read().note.is_some() || editor.draft.read().style.is_some());
    let busy = disabled || designing;
    let editing =
        editor.draft.read().sequence == Some(seq) && editor.draft.read().proposal.is_some();
    let changing = editor.draft.read().sequence == Some(seq)
        && editor
            .draft
            .read()
            .brief
            .as_ref()
            .is_some_and(|b| b != &p.brief);
    rsx! {
        div {class:"product-tabs",
            for tab in [Page::Brief,Page::Roadmap,Page::Design,Page::Delivery,Page::History].into_iter().filter(|tab|*tab!=Page::Design || p.brief.visual) {
                button {"data-product-page":"{tab:?}",aria_pressed:page()==tab, disabled:(tab==Page::Delivery && p.status!=Status::Approved && p.build.is_none())||(tab==Page::Roadmap && seq==0)||(tab==Page::Design && !matches!(p.status,Status::Proposed|Status::Approved)),
                    onclick:move |_|page.set(tab), "{tab.title(l)}"
                    if (tab==Page::Brief && changing)||(tab==Page::Roadmap && editing)||(tab==Page::Design && designing) {" *"}
                }
            }
            span {class:"product-state", "v{seq} · {status(l,p.status)}"}
        }
        if designing && page()!=Page::Design {
            p {class:"notice",{l.translated("Save or discard your design edits before continuing.","Salva o annulla le modifiche al design prima di continuare.")}}
        }
        if p.status==Status::Draft && seq>1 {PlanningOutcome {l,id,seq}}
        if page()==Page::History {
            roadmap::History {l,current:p.clone()}
        } else if page()==Page::Delivery {
            delivery::Progress {l,p:p.clone(),online,editor,locked,changing:editing||changing||designing,track}
        } else if page()==Page::Design {
            if editor.draft.read().conflicts_with_design(&p){
                p {class:"notice",{l.translated("Finish your brief or roadmap edits before choosing a design.","Completa le modifiche ai requisiti o al piano prima di scegliere un design.")}}
            }
            design::Compare {l,p:p.clone(),editor,disabled:disabled||editor.draft.read().conflicts_with_design(&p)}
        } else {
            if p.status==Status::Questions {
                questions::Group {l,p:p.clone(),editor,busy:busy||changing}
            }
            div {class:"product-grid",
                div {class:"product-stack",
                    if page()==Page::Brief {
                        BriefForm {l,p:p.clone(),editor, disabled:busy||editing||p.status==Status::Planning}
                    } else {
                        roadmap::Plan {l,p:p.clone(),editor,disabled:busy||changing||matches!(p.status,Status::Questions|Status::Planning)}
                    }
                }
                div {class:"product-stack product-side",
                    if let Some(next)=p.next() {
                        div {class:"product-card",
                            small {{l.translated("Next milestone","Prossima tappa")}}
                            h2 {"{next.milestone} · {next.title}"}
                            p {"{next.objective}"}
                        }
                    }
                    if !p.rejection.is_empty(){
                        div {class:"product-card",
                            strong {{l.translated("Requested changes","Modifiche richieste")}}
                            p {"{p.rejection}"}
                        }
                    }
                    if p.status==Status::Planning {
                        div {class:"product-card",
                            h2 {{l.translated("Check the original turn","Verifica il turno originale")}}
                            if let Some(run)=p.planning {code {"{run}"}}
                            button {disabled:busy,onclick:move |_|editor.submit(id,seq,Action::Inspect),
                                {l.translated("Inspect in T3 Code","Verifica in T3 Code")}}
                            if !online {p {class:"notice","{l.workspace().offline}"}}
                        }
                    } else if !archived && p.status!=Status::Questions {
                        if page()==Page::Roadmap && p.proposal.is_some() && !editing {
                            if p.brief.visual && matches!(p.status,Status::Proposed|Status::Approved) {
                                div {class:"product-card product-stack",
                                    if p.reference().is_some(){
                                        design::Chosen {l,p:p.clone()}
                                    } else {
                                        strong {{l.translated("Choose a design before approval","Scegli un design prima dell’approvazione")}}
                                    }
                                    button {id:"open-design", onclick:move |_|page.set(Page::Design),
                                        {l.translated("Compare designs","Confronta design")}}
                                }
                            }
                            roadmap::Decision {l,p:p.clone(),editor,disabled:busy||changing}
                        }
                        Planner {l,p:p.clone(),online,editor,disabled:busy||changing||editing}
                    }
                    if !p.answers.is_empty() {
                        details {class:"product-card",summary {{l.translated("Clarifications","Chiarimenti")} " · {p.answers.len()}"}
                            for (q,a) in &p.answers {strong {"{q}"} p {"{a}"}}
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn BriefForm(l: Language, p: Product, editor: Editor, disabled: bool) -> Element {
    use Field::*;
    let seq = p.sequence;
    let id = p.project;
    let draft = editor.draft.read();
    let b = draft
        .brief
        .as_ref()
        .filter(|_| draft.sequence == Some(seq))
        .unwrap_or(&p.brief);
    let visual = b.visual;
    let changed = b != &p.brief;
    let impact = p.impact(b);
    let saved = p.brief.clone();
    let groups = [
        (
            l.translated("Audience and goals", "Destinatari e obiettivi"),
            &[Users, Goals, Features, Journey][..],
        ),
        (
            l.translated("Requirements and constraints", "Requisiti e vincoli"),
            &[Functional, Quality, Platforms, Technology, Style],
        ),
        (
            l.translated("Scope and acceptance", "Ambito e accettazione"),
            &[Assumptions, Exclusions, Acceptance],
        ),
    ];
    rsx! {
        div {class:"product-card product-stack",
            h2 {label {r#for:"product-idea","{label(l,Idea)}"}}
            textarea {id:"product-idea",rows:5,disabled,required:true,initial_value:"{b.get(Idea)}",
                placeholder:l.translated("Describe the idea in a few words. You can refine it later.","Descrivi l’idea in poche parole. Potrai perfezionarla più avanti."),
                oninput:{let initial=saved.clone(); move |e:FormEvent|editor.edit(seq,|d|{d.brief.get_or_insert_with(||initial.clone()).fields.insert(Idea,e.value());})}
            }
            label {class:"product-check",
                input {id:"product-visual","data-visual":"{visual}",r#type:"checkbox",disabled,checked:visual,onchange:move |e|editor.edit(seq,|d|d.brief.get_or_insert_with(||saved.clone()).visual=e.checked())}
                {l.translated("Include a user interface and compare designs","Includi un’interfaccia e confronta i design")}
            }
            for (name,fields) in groups {
                details {class:"product-fold",
                    summary {"{name}" span {"{fields.iter().filter(|f|!b.get(**f).trim().is_empty()).count()} / {fields.len()}"}}
                    div {class:"product-fields",
                        for f in fields.iter().copied() {
                            label {"{label(l,f)}"
                                textarea {rows:2,disabled,initial_value:"{b.get(f)}",
                                    oninput:{let initial=p.brief.clone(); move |e:FormEvent|editor.edit(seq,|d| {
                                        let b=d.brief.get_or_insert_with(||initial.clone());
                                        if e.value().is_empty(){b.fields.remove(&f);}else{b.fields.insert(f,e.value());}
                                    })}
                                }
                            }
                        }
                    }
                }
            }
            if changed && p.proposal.is_some() {
                p {role:"status",class:"notice",
                    {l.translated("Affected increments","Incrementi interessati")} " · "
                    if impact.is_empty() {{l.translated("None","Nessuno")}}else{{impact.into_iter().collect::<Vec<_>>().join(", ")}}
                    {l.translated(". Review the roadmap again after saving.",". Riesamina il piano dopo il salvataggio.")}
                }
            }
            div {class:"product-actions",
                button {id:"save-brief",class:"primary",disabled:disabled||!changed||b.get(Idea).trim().is_empty(),
                    onclick:move |_|editor.submit_draft(id,seq,|draft|draft.brief.clone().map(Action::Save)),
                    {l.translated("Save brief","Salva requisiti")}}
                small {if changed {{l.translated("Unsaved changes","Modifiche non salvate")}} else {{l.translated("Local draft · no repository needed","Bozza locale · nessun repository richiesto")}}}
            }
        }
    }
}

#[component]
fn Planner(l: Language, p: Product, editor: Editor, online: bool, disabled: bool) -> Element {
    let mut model = use_signal(|| Model::SolMedium);
    let mut authorized = use_signal(|| false);
    let seq = p.sequence;
    let id = p.project;
    let blocked = disabled || !online || seq == 0;
    rsx! {
        div {class:"product-card product-stack",
            h2 {{l.translated("Plan with T3 Code","Pianifica con T3 Code")}}
            p {{l.translated("Save your idea first. The planner can ask questions or propose milestones, tradeoffs and checks.","Salva prima l’idea. Il pianificatore può fare domande o proporre tappe, compromessi e verifiche.")}}
            label {"{l.plan().model}"
                select {disabled, onchange:move |e|{
                    authorized.set(false);
                    model.set(match e.value().as_str(){"1"=>Model::SolHigh,"2"=>Model::TerraHigh,"3"=>Model::AstraHigh,_=>Model::SolMedium});
                },
                    for (i,m) in [Model::SolMedium,Model::SolHigh,Model::TerraHigh,Model::AstraHigh].into_iter().enumerate(){
                        option {value:"{i}",selected:m==model(),"{l.model(m)}"}
                    }
                }
            }
            if !online {p {class:"notice","{l.workspace().offline}"}}
            small {{l.translated("Sends saved inputs to T3 Code. Axiom registers a private project folder if needed. Verify your account and billing first.","Invia i dati salvati a T3 Code. Se necessario, Axiom registra una cartella privata del progetto. Verifica prima account e costi.")}}
            label {class:"product-check",
                input {r#type:"checkbox",disabled:blocked,checked:authorized()&&!blocked,onchange:move |e|authorized.set(e.checked())}
                {l.translated("Authorize one planning turn","Autorizza un turno di pianificazione")}
            }
            button {id:"generate-product",class:"primary",disabled:blocked||!authorized(),
                onclick:move |_|{
                    if blocked || !authorized(){return;}
                    authorized.set(false);
                    let draft=editor.draft.peek();
                    if draft.sequence==Some(seq) && (draft.proposal.is_some() || draft.brief.as_ref().is_some_and(|b|b!=&p.brief)) {return;}
                    editor.submit(id,seq,Action::Generate(model()));
                },
                if p.proposal.is_some() {{l.translated("Regenerate roadmap","Rigenera piano")}}
                else {{l.translated("Generate roadmap","Genera piano")}}
            }
        }
    }
}

#[component]
fn PlanningOutcome(l: Language, id: ProjectId, seq: i64) -> Element {
    // Older proposals may still be visible. Never imply that a failed
    // generation produced them.
    let failed = use_resource(move || async move {
        let previous = journal().await.ok()?.product_at(id, seq - 1).await.ok()?;
        previous
            .planning
            .filter(|_| previous.status == Status::Planning)
    });
    rsx! {
        if let Some(Some(run))=failed.read().as_ref(){
            p {role:"alert",class:"notice",
                {l.translated("The planning turn failed or returned an invalid proposal. Check the original run before authorizing a new turn.","Il turno di pianificazione non è riuscito o ha restituito una proposta non valida. Controlla l’esecuzione originale prima di autorizzare un nuovo turno.")}
                " · {run}"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answer_drafts_ignore_late_events_and_do_not_cross_revisions_or_projects() {
        fn test_panel() -> Element {
            let mut first = use_hook(Editor::new);
            let second = use_hook(Editor::new);
            first.edit(3, |draft| draft.answers.push("A".into()));
            second.edit(3, |draft| draft.answers.push("B".into()));
            first.edit(4, |draft| draft.rejection = "Refine the outline".into());
            first.edit(3, |draft| draft.answers.push("expired".into()));
            assert!(first.draft.peek().answers.is_empty());
            assert_eq!(second.draft.peek().answers, ["B"]);
            first.operation.set(Operation::Pending);
            first.edit(4, |draft| draft.rejection.clear());
            assert_eq!(first.draft.peek().rejection, "Refine the outline");
            rsx! {}
        }
        VirtualDom::new(test_panel).rebuild_in_place();
    }
}
