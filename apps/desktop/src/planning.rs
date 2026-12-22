use axiom_background::workflows::{Command, NewPlan, Reply, Revision as Action};
pub(crate) mod automation;
mod inspector;
use crate::{
    discovery::Report,
    messages::Language,
    plan_graph::PlanGraph,
    profile_path,
    workspace::{Focus, RequestDraft, ready},
};
use automation::Consent;
use axiom_engine::{
    catalog::{Project, Repository, Target},
    clarification::{self, valid_input},
    decisions::DecisionId,
    ids::{RepositoryId, RequestId, RunId},
    planning::{
        Error, Generation, Journal, Model, Scope, State,
        review::{Disposition, Edit, Impact, Request},
    },
    settings::{EffectiveSettings, Flag},
};
use axiom_infrastructure::SqliteJournal;

use dioxus::prelude::*;
pub(crate) use inspector::check_evidence;
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

#[derive(Clone, Copy)]
pub(crate) struct Busy(pub Signal<bool>);

// Canvas owns each project's operation. Leaving a screen must not set
// feedback on a dead editor or navigate away from another project.
fn use_mounted() -> Rc<Cell<bool>> {
    let live = use_hook(|| Rc::new(Cell::new(true)));
    let on_exit = live.clone();
    use_drop(move || on_exit.set(false));
    live
}

struct Pending(Signal<bool>);

impl Drop for Pending {
    fn drop(&mut self) {
        if let Ok(mut locked) = self.0.try_write() {
            *locked = false;
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Options {
    model: Option<Model>,
    grants: BTreeMap<RepositoryId, Grant>,
    impacts: BTreeSet<Impact>,
    last_run: Option<RunId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Grant {
    repo: Repository,
    read: String,
    write: String,
}

impl Grant {
    fn new(repo: &Repository) -> Self {
        Self {
            repo: repo.clone(),
            read: ".".into(),
            write: String::new(),
        }
    }
}

impl Options {
    pub(crate) fn model(&self, settings: &EffectiveSettings) -> Model {
        self.model
            .or_else(|| {
                settings
                    .profiles
                    .as_ref()?
                    .agents
                    .get(&axiom_engine::profiles::Slot::Planner)?
                    .profile
                    .definition
                    .preferred
            })
            .unwrap_or(Model::SolMedium)
    }

    pub(crate) fn retain_unchanged(&mut self, current: &[Repository]) {
        self.grants.retain(|_, g| current.contains(&g.repo));
    }

    fn scopes(&self, project: &Project, selected: &[RepositoryId]) -> Result<Vec<Scope>, Error> {
        selected
            .iter()
            .map(|id| {
                let repo = project
                    .repositories
                    .iter()
                    .find(|r| r.id == *id)
                    .ok_or(Error::Stale)?;
                let grant = self
                    .grants
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| Grant::new(repo));
                if grant.repo != *repo {
                    return Err(Error::Stale);
                }
                Ok(Scope {
                    repository: *id,
                    read: lines(&grant.read),
                    write: lines(&grant.write),
                })
            })
            .collect()
    }
}

#[component]
pub(crate) fn Permissions(
    repo: Repository,
    mut draft: Signal<RequestDraft>,
    language: Language,
    disabled: bool,
) -> Element {
    let id = repo.id;
    let grant = draft
        .read()
        .planning
        .grants
        .get(&id)
        .cloned()
        .unwrap_or_else(|| Grant::new(&repo));
    let saved = grant.clone();
    let update = EventHandler::new(move |(write, value): (bool, String)| {
        let mut current = draft.write();
        if !current.repositories.contains(&id) {
            return;
        }
        let entry = current
            .planning
            .grants
            .entry(id)
            .or_insert_with(|| saved.clone());
        if write {
            entry.write = value;
        } else {
            entry.read = value;
        }
    });
    rsx! {
        fieldset {class:"plan-grant", disabled,
            legend {"{repository_label(&repo)}"}
            label {r#for:"plan-read-{id}","{language.inbox().read}"}
            textarea {id:"plan-read-{id}",rows:1,initial_value:"{grant.read}",oninput:move |e|update.call((false,e.value()))}
            label {r#for:"plan-write-{id}","{language.inbox().write}"}
            textarea {id:"plan-write-{id}",rows:1,placeholder:language.translated("Read-only unless you enter a path","Sola lettura senza un percorso"),initial_value:"{grant.write}",oninput:move |e|update.call((true,e.value()))}
            for check in &repo.registration.checks { code {"{check}"} }
        }
    }
}

pub(crate) fn repository_label(repo: &axiom_engine::catalog::Repository) -> String {
    let id = repo.id.to_string();
    let name = match &repo.registration.target {
        Target::Local(p) => p.file_name().unwrap_or_default().to_string_lossy(),
        Target::T3(_) => return id,
    };
    format!("{} · {}", name, &id[..8])
}

fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

async fn journal() -> Result<SqliteJournal, Error> {
    crate::open_journal(&profile_path().ok_or(Error::Storage)?)
        .await
        .map_err(|_| Error::Storage)
}

async fn send(command: Command) -> Result<(), Error> {
    match crate::lifecycle::submit(command).await {
        Ok(Reply::Plan(result)) => result,
        Err(axiom_background::Error::Paused) => Err(Error::Provider(clarification::Error::Paused)),
        _ => Err(Error::Provider(clarification::Error::Uncertain)),
    }
}

fn criteria(draft: &RequestDraft) -> Vec<String> {
    let explicit = lines(&draft.criteria);
    if explicit.is_empty() {
        vec![draft.brief.clone()]
    } else {
        explicit
    }
}

fn conventions(draft: &RequestDraft) -> String {
    let mut notes = if draft.conventions.trim().is_empty() {
        "Follow the existing repository conventions.".to_owned()
    } else {
        draft.conventions.clone()
    };
    if !draft.references.trim().is_empty() {
        notes.push_str("\nReferences (text only)\n");
        notes.push_str(&draft.references);
    }
    notes
}

async fn start(
    project: Project,
    draft: RequestDraft,
    settings: EffectiveSettings,
    automate: bool,
) -> Result<RunId, Error> {
    let model = draft.planning.model(&settings);
    let request = Request {
        request: RequestId::new(),
        run: RunId::new(),
        criteria: criteria(&draft),
        conventions: conventions(&draft),
        brief: draft.brief,
        repositories: draft.planning.scopes(&project, &draft.repositories)?,
        impacts: draft.planning.impacts,
    };
    let run = request.run;
    let input = Box::new(NewPlan {
        project,
        request,
        model,
        settings,
    });
    let result = send(if automate {
        Command::Automate(input)
    } else {
        Command::Plan(input)
    })
    .await;
    // A lost receipt leaves a recoverable launch. Route to the original run
    // instead of inviting a second start from the draft.
    if let Err(e) = result
        && journal().await?.generation(run).await?.is_none()
    {
        return Err(e);
    }
    Ok(run)
}

// This signal belongs to the project, even when the initiating form has
// unmounted. Keep later edits and only update the recovery link.
fn remember_launch(
    mut draft: Signal<RequestDraft>,
    mounted: &Cell<bool>,
    result: Result<RunId, Error>,
) -> Option<Result<RunId, Error>> {
    if let Ok(run) = result {
        draft.write().planning.last_run = Some(run);
    }
    mounted.get().then_some(result)
}

#[component]
pub(crate) fn Generate(
    project: Project,
    mut draft: Signal<RequestDraft>,
    language: Language,
    discovery: Report,
    settings: EffectiveSettings,
    review: EventHandler<RunId>,
) -> Element {
    let l = language.plan();
    let mut busy = use_context::<Busy>().0;
    let mounted = use_mounted();
    let mut error = use_signal(|| None);
    let mut authorized = use_signal(|| None::<Consent>);
    let text = draft.read();
    let confirmed = authorized
        .read()
        .as_ref()
        .is_some_and(|grant| grant.matches(&text, &project, &settings));
    // Restoring edited text must not silently restore a previous grant.
    use_effect(use_reactive((&confirmed,), move |(confirmed,)| {
        if !confirmed && authorized.peek().is_some() {
            authorized.set(None);
        }
    }));
    let automate = confirmed
        && authorized
            .read()
            .as_ref()
            .is_some_and(|grant| grant.automate);
    let destination = project.clone();
    let displayed = settings.clone();
    let options = &text.planning;
    let model = options.model(&settings);
    let invalid_target = project.local_t3.is_none()
        || project.repositories.iter().any(|r| {
            text.repositories.contains(&r.id) && !matches!(r.registration.target, Target::Local(_))
        });
    let invalid_agent = settings.profiles.as_ref().is_some_and(|pins| {
        let slot = axiom_engine::profiles::Slot::Planner;
        if settings.routing.is_some() {
            return settings
                .routing_preview(slot, Some(model), false)
                .is_none_or(|d| d.chosen != Some(model));
        }
        pins.agents.get(&slot).is_none_or(|pin| {
            pin.require(slot).is_err()
                || pin.profile.definition.preferred.is_some_and(|m| m != model)
        })
    });
    let incomplete = busy()
        || invalid_agent
        || project.archived
        || invalid_target
        || !ready(discovery)
        || text.repositories.is_empty()
        || !valid_input(&text.brief)
        || criteria(&text).iter().any(|c| !valid_input(c))
        || !valid_input(&conventions(&text));
    let blocked = incomplete || !confirmed;
    rsx! {
        div {class:"plan-generate",
            if let Some(run)=options.last_run {
                button {id:"reopen-planning",disabled:busy(),onclick:move |_|review.call(run),"{l.reopen} · " {run.to_string()[..8].to_owned()}}
            }
            if invalid_target {p {class:"notice","{l.missing}"}}
            if text.repositories.is_empty() && !project.repositories.is_empty() {
                small {{language.translated("Select a repository to set access.", "Seleziona un repository per definire gli accessi.")}}
            }
            if (!text.brief.trim().is_empty() && !valid_input(&text.brief)) || lines(&text.criteria).iter().any(|c| !valid_input(c)) || !valid_input(&conventions(&text)) {
                p {role:"alert",class:"notice",{language.translated("Shorten the request, criteria or combined notes to 4096 bytes per field.", "Riduci la richiesta, i criteri o le note complessive a 4096 byte per campo.")}}
            }
            label {r#for:"planning-model","{l.model}"}
            select {id:"planning-model", disabled:busy(), value:match model {
                    Model::SolMedium=>"sol",
                    Model::SolHigh=>"sol-high",
                    Model::TerraHigh=>"terra",
                    Model::AstraHigh=>"astra",
                },
                onchange:move |e| {
                    authorized.set(None);
                    let model=match e.value().as_str(){
                        "sol"=>Model::SolMedium,
                        "sol-high"=>Model::SolHigh,
                        "terra"=>Model::TerraHigh,
                        "astra"=>Model::AstraHigh,
                        _=>return,
                    };
                    draft.write().planning.model=Some(model);
                },
                option {value:"sol","{language.model(Model::SolMedium)}"}
                option {value:"sol-high","{language.model(Model::SolHigh)}"}
                option {value:"terra","{language.model(Model::TerraHigh)}"}
                option {value:"astra","{language.model(Model::AstraHigh)}"}
            }
            if invalid_agent {p {role:"alert",class:"notice",
                {language.translated("Check the planning profile’s model and permissions in Agents.","Controlla il modello e i permessi del profilo di pianificazione in Agenti.")}
            }}
            details {
                summary {"{l.impact} · {options.impacts.len()}"}
                for impact in [Impact::NewProduct,Impact::SharedContract,Impact::ConsequentialData] {
                    label {class:"plan-check",
                        input {r#type:"checkbox",disabled:busy(),checked:options.impacts.contains(&impact),onchange:move |e|{
                            let mut draft=draft.write();
                            if e.checked(){draft.planning.impacts.insert(impact);}else{draft.planning.impacts.remove(&impact);}
                        }}
                        "{language.impact(impact)}"
                    }
                }
            }
            if let Some(t3)=project.local_t3 {code {"T3 Code · {t3}"}}
            details {
                summary {{language.translated("Input and review limits","Limiti di input e revisione")}}
                small {{language.translated("Plan up to 16 KiB including instructions. Each worker allows 4,096 bytes per brief or criteria field, 7,500 combined. Independent review needs the full change and checks within 128 KiB or the model’s smaller limit. Split large changes before starting.","Piano fino a 16 KiB incluse le istruzioni. Ogni agente ammette 4.096 byte per richiesta o criteri, 7.500 in totale. La revisione indipendente richiede tutte le modifiche e verifiche entro 128 KiB o il limite inferiore del modello. Dividi le modifiche estese prima di avviare.")}}
            }
            small {"{l.billing}"}
            label {class:"plan-check",
                input {r#type:"checkbox",id:"plan-consent",disabled:incomplete,checked:confirmed,onchange:move|e|authorized.set(e.checked().then(||Consent::plan(draft.peek().clone(),destination.clone(),displayed.clone())))}
                "{l.consent}"
            }
            automation::OptIn {language,settings:settings.clone(),checked:automate,disabled:blocked,
                onchange:move|enabled| {
                    if !blocked && let Some(grant)=authorized.write().as_mut(){grant.automate=enabled;}
                }
            }
            if let Some(problem)=error.read().as_ref() {p {role:"alert",class:"notice","{language.plan_error(problem)}"}}
            button {id:"generate-plan",class:"primary",disabled:blocked,onclick:move |_|{
                if blocked || *busy.peek() || !authorized.peek().as_ref().is_some_and(|grant|grant.automate==automate && grant.matches(&draft.peek(),&project,&settings)){return;}
                let project=project.clone();
                let settings=settings.clone();
                let submitted=draft.peek().clone();
                busy.set(true);
                let pending=Pending(busy);
                authorized.set(None);
                error.set(None);
                let mounted=mounted.clone();
                crate::canvas::spawn_for_tool(busy,async move{
                    let result=start(project,submitted,settings,automate).await;
                    let visible=remember_launch(draft,&mounted,result);
                    drop(pending);
                    if let Some(result)=visible {match result {Ok(run)=>review.call(run),Err(e)=>error.set(Some(e))}}
                });
            },if busy(){"{language.messages().contacting}"}else if automate {{language.translated("Start feature","Avvia funzionalità")}}else{"{l.generate}"}}
        }
    }
}

async fn apply(expected: Generation, action: Action) -> Result<(), Error> {
    send(Command::Revise(Box::new(expected), action)).await
}

#[component]
pub(crate) fn Review(
    project: Project,
    run: RunId,
    language: Language,
    discovery: Report,
    focus: Signal<Focus>,
    back: EventHandler<()>,
    inbox: EventHandler<DecisionId>,
) -> Element {
    let l = language.plan();
    let id = project.id;
    let mut busy = use_context::<Busy>().0;
    let mounted = use_mounted();
    let mut feedback = use_signal(|| None);
    let mut snapshot = use_resource(move || {
        crate::lifecycle::epoch();
        async move {
            let db = journal().await?;
            let generation = db
                .generation(run)
                .await?
                .filter(|g| g.input.project == id)
                .ok_or(Error::Stale)?;
            let stale = generation.workspace.is_some()
                && !generation.current_grants(&db.catalog().await.map_err(|_| Error::Storage)?);
            Ok::<_, Error>((generation, stale))
        }
    });
    let mut reload = move || {
        snapshot.clear();
        snapshot.restart();
    };
    let dispatch = EventHandler::new(move |(g, action): (Generation, Action)| {
        if *busy.peek() || !matches!(snapshot.peek().as_ref(),Some(Ok((live,false))) if *live==g) {
            return;
        }
        busy.set(true);
        let pending = Pending(busy);
        feedback.set(None);
        let mounted = mounted.clone();
        crate::canvas::spawn_for_tool(busy, async move {
            let result = apply(g, action).await;
            drop(pending);
            if !mounted.get() {
                return;
            }
            if !matches!(result, Err(Error::Invalid(_))) {
                reload();
            }
            feedback.set(result.err());
        });
    });
    rsx! {
        style { {include_str!("planning.css")} }
        section {class:"workspace plan-review",
            div {class:"workspace-title",
                div {h1 {"{l.review}"} small {"{project.name} · " {run.to_string()[..8].to_owned()}}}
                div {class:"plan-toolbar",
                    button {disabled:busy(), onclick:move |_|back.call(()),"← {language.view(crate::canvas::WorkspaceView::Runs)}"}
                    button {disabled:busy(), onclick:move |_|{feedback.set(None);reload();},"{language.workspace().refresh}"}
                }
            }
            automation::Receipt { key:"{run}",run,language,
                repair:matches!(snapshot.read().as_ref(), Some(Ok((g,_))) if g.plan().is_some_and(|p|p.repair.is_some()))
            }
            if let Some(e)=feedback.read().as_ref(){p {role:"alert",class:"notice","{language.plan_error(e)}"}}
            match snapshot.read().as_ref(){
                None=>rsx!{ p {role:"status","{language.catalog().loading}"} },
                Some(Err(e))=>rsx!{p {role:"alert",class:"notice","{language.plan_error(e)}"}},
                Some(Ok((g,stale)))=>rsx!{ Content {key:"{run}-{g.sequence}",g:g.clone(),language,discovery,focus,inbox,dispatch,stale:*stale,feedback} },
            }
        }
    }
}

fn select_task(
    mut focus: Signal<Focus>,
    editing: Signal<bool>,
    run: RunId,
    id: axiom_engine::planning::TaskId,
) {
    if !*editing.peek() {
        focus.write().task = Some((run, id));
    }
}

#[component]
fn Content(
    g: Generation,
    language: Language,
    discovery: Report,
    focus: Signal<Focus>,
    inbox: EventHandler<DecisionId>,
    dispatch: EventHandler<(Generation, Action)>,
    stale: bool,
    feedback: Signal<Option<Error>>,
) -> Element {
    let l = language.plan();
    let busy = use_context::<Busy>().0();
    let blocked = busy || stale;
    let offline = !ready(discovery);
    let mut authorized = use_signal(|| false);
    let command = EventHandler::new({
        let original = g.clone();
        move |action| dispatch.call((original.clone(), action))
    });
    let run = g.input.run;
    let revision = g.revision.0;
    let display = crate::reported::localized_plan(&g, language);
    let plan = display.as_ref().or_else(|| g.plan());
    let editing = use_signal(|| false);
    let mut legacy_selected = use_signal(|| None);
    let selected = focus
        .read()
        .task
        .as_ref()
        .filter(|(r, _)| *r == run)
        .and_then(|(_, id)| plan?.tasks.iter().find(|t| t.id == *id))
        .or_else(|| plan?.tasks.first());
    let execution = crate::pipeline::use_snapshot(run, selected.map(|t| t.id.clone()), discovery);
    let data = execution.read();
    let snapshot = data.as_ref().and_then(|r| r.as_ref().ok());
    let schedule = snapshot.and_then(|s| s.schedule.as_ref());
    let eligibility = snapshot.map(|s| s.eligibility).unwrap_or_default();
    let automated = snapshot.is_some_and(|s| s.automated);
    let blocked = blocked || schedule.is_some() || automated;
    rsx! {
        if stale {p {id:"plan-stale",role:"alert",class:"notice","{l.outdated}"}}
        div {class:"plan-overview",
            div {
                strong {"{g.input.brief}"}
                if plan.is_some_and(|p| p.repair.is_some()) {
                    p {{language.translated("Fixed repair plan · No planning turn", "Piano di correzione fisso · Nessun turno di pianificazione")}}
                } else {
                    p {"{language.inbox().plan} v{revision} · T3 Code · Codex · {language.model(g.model)}"}
                }
                if let Some(w)=&g.workspace {
                    small {"{l.policy} · {language.autonomy(w.settings.autonomy.value)} · {language.history().policy} {w.settings.revision}"}
                    if w.settings.flags.get(&Flag::ConfirmEveryPlan).is_some_and(|f| f.value) { small {" · {language.flag(Flag::ConfirmEveryPlan)}"} }
                }
            }
            if let Some(p)=plan && g.state==State::Review {
                div {class:"plan-actions",
                    if !stale {strong {id:"plan-disposition","{language.disposition(p.disposition)}"}}
                    if p.disposition!=Disposition::Declined && schedule.is_none(){
                        button {id:"decline-plan",disabled:blocked||editing(),onclick:move |_|command.call(Action::Edit(Box::new(Edit::Decline))),"{l.decline}"}
                    }
                    if p.disposition==Disposition::Awaiting{
                        button {id:"approve-plan",class:"primary",disabled:blocked||editing(),onclick:move |_|command.call(Action::Edit(Box::new(Edit::Approve))),"{l.approve} v{revision}"}
                    }
                }
            }
        }
        if busy {p {role:"status","{language.messages().contacting}"}}
        if g.state.waiting_for_answer(){
            if let Ok(Some(decision))=g.decision(){
                button {class:"primary",disabled:blocked, onclick:move |_|inbox.call(decision.context.id),"{language.inbox().title} →"}
            }
        } else if g.state.pending(){
            if !automated { p {"{l.waiting}"} }
            if offline {p {class:"notice","{language.workspace().offline}"}}
            button {id:"inspect-plan",class:"primary",disabled:offline||blocked,onclick:move |_|command.call(Action::Inspect),"{l.inspect}"}
        } else if let State::Clarified(resolution)=&g.state {
            div {class:"plan-generate",
                strong {"{l.observed}"}
                if let Some(question)=&resolution.decision.question{
                    p {"{question.question}"}
                    if let Some(index)=resolution.answer.choice && let Some(choice)=question.choices.get(usize::from(index.saturating_sub(1))){strong {"{choice.label}"}}
                }
                p {"{resolution.answer.text}"}
                if g.workspace.is_some(){
                    if offline {p {class:"notice","{language.workspace().offline}"}}
                    code {"T3 Code · {g.t3_project}"}
                    details {
                summary {{language.translated("Input and review limits","Limiti di input e revisione")}}
                small {{language.translated("Plan up to 16 KiB including instructions. Each worker allows 4,096 bytes per brief or criteria field, 7,500 combined. Independent review needs the full change and checks within 128 KiB or the model’s smaller limit. Split large changes before starting.","Piano fino a 16 KiB incluse le istruzioni. Ogni agente ammette 4.096 byte per richiesta o criteri, 7.500 in totale. La revisione indipendente richiede tutte le modifiche e verifiche entro 128 KiB o il limite inferiore del modello. Dividi le modifiche estese prima di avviare.")}}
            }
            small {"{l.billing}"}
                    label {class:"plan-check",input {r#type:"checkbox",checked:authorized(),disabled:blocked,onchange:move |e|authorized.set(e.checked())}"{l.consent}"}
                    button {id:"continue-plan",class:"primary",disabled:blocked||offline||!authorized(),onclick:move |_|{
                        if *authorized.peek(){authorized.set(false);command.call(Action::Resume);}
                    },"{l.resume}"}
                }else{p {class:"notice","{l.legacy}"}}
            }
        } else if let State::Invalid(problem)=&g.state {
            p {role:"alert",class:"notice","{language.plan_error(&Error::Invalid(problem.clone()))}"}
        } else if g.state==State::Malformed {
            p {role:"alert",class:"notice","{l.malformed}"}
        } else if g.state==State::ModelRejected {
            p {role:"alert",class:"notice","{language.problem(clarification::Error::ModelUnavailable)}"}
        } else if matches!(g.state,State::Failed|State::Interrupted){
            p {role:"alert",class:"notice","{l.failed}"}
        } else if g.state==State::Review && let Some(p)=plan && let Some(task)=selected {
            if matches!(p.disposition,Disposition::Automatic|Disposition::Approved) && !stale {
                if let Some(view)=snapshot {
                    crate::pipeline::Controls{g:g.clone(),snapshot:view.clone(),language,discovery,disabled:editing()||busy}
                }else if let Some(Err(problem))=data.as_ref(){
                    p{role:"alert",{language.schedule_error(*problem)}}
                }
            }
            div {class:"plan-body",
                div {class:"plan-main",
                    div {class:"plan-reasons",
                        if p.impacts.is_empty(){small {"{l.simple}"}}
                        for impact in &p.impacts {small {"{language.impact(*impact)}"}}
                    }
                    fieldset {class:"plan-canvas",disabled:editing()||busy,
                        PlanGraph {language,schedule:schedule.cloned(),eligibility,tasks:p.tasks.clone(),selected:Some(task.id.clone()),onselect:move|id|select_task(focus,editing,run,id)}
                    }
                    p {"{p.rationale}"}
                    if schedule.is_none() && !automated {small {"{l.no_execution}"}}
                }
                inspector::Inspector {key:"{task.id}",execution:snapshot.cloned(),language,task:task.clone(),g:g.clone(),editing,stale,feedback,disabled:blocked,submit:move|edit|command.call(Action::Edit(Box::new(edit)))}
            }
        } else if let State::NonExecutable{rationale,tasks}=&g.state {
            p {class:"notice","{l.legacy}"}
            p {"{rationale}"}
            PlanGraph {language,tasks:tasks.clone(),selected:legacy_selected(),onselect:move|id|legacy_selected.set(Some(id))}
            if let Some(task)=tasks.iter().find(|t|Some(&t.id)==legacy_selected.read().as_ref()){
                div {class:"task-detail","data-legacy-task":"{task.id}",strong {"{task.title}"} p {"{task.objective}"}}
            }
        } else {p {class:"notice","{l.legacy}"}}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_engine::{catalog::Registration, clarification::ProjectId};
    use std::time::Duration;

    #[test]
    fn a_plain_request_keeps_its_criterion_and_references_never_change_scope() {
        let mut draft = RequestDraft {
            brief: "Support two dates\nincluding boundaries".into(),
            references: "src/notes.md".into(),
            ..Default::default()
        };
        assert_eq!(criteria(&draft), [draft.brief.clone()]);
        assert!(conventions(&draft).ends_with("src/notes.md"));
        assert!(draft.planning.grants.is_empty());
        draft.criteria = " A \n B".into();
        draft.conventions = "No new dependencies".into();
        assert_eq!(criteria(&draft), ["A", "B"]);
        assert!(conventions(&draft).starts_with("No new dependencies\n"));
    }

    #[test]
    fn permission_fields_keep_empty_writes_and_expire_on_reattachment() {
        let local = |name: &str| Repository {
            id: RepositoryId::new(),
            registration: Registration {
                profile: None,
                target: Target::Local(name.into()),
                base: "main".into(),
                checks: vec!["test".into()],
            },
        };
        let a = local("a");
        let b = local("b");
        let mut project = Project {
            id: ProjectId::parse("01111111-2222-4333-a444-555555555555").unwrap(),
            local_t3: None,
            name: "Example".into(),
            archived: false,
            repositories: vec![a.clone(), b.clone()],
        };
        let mut options = Options::default();
        options.grants.insert(
            a.id,
            Grant {
                repo: a.clone(),
                read: "docs".into(),
                write: String::new(),
            },
        );
        let scopes = options.scopes(&project, &[b.id, a.id]).unwrap();
        assert!(scopes[0].write.is_empty());
        assert_eq!(scopes[1].read, ["docs"]);
        assert!(scopes[1].write.is_empty());
        options.grants.insert(
            b.id,
            Grant {
                repo: b.clone(),
                read: "src".into(),
                write: "src/ui".into(),
            },
        );
        project.repositories[0].registration.base = "new".into();
        assert_eq!(options.scopes(&project, &[a.id]), Err(Error::Stale));
        options.retain_unchanged(&project.repositories);
        assert!(!options.grants.contains_key(&a.id));
        assert_eq!(
            options.scopes(&project, &[b.id]).unwrap()[0].write,
            ["src/ui"]
        );
    }

    #[tokio::test]
    async fn leaving_generation_recovers_the_original_run_without_switching_projects() {
        #[component]
        fn InitiatingForm(
            draft: Signal<RequestDraft>,
            mut visible: Signal<bool>,
            run: RunId,
        ) -> Element {
            let mounted = use_mounted();
            use_hook(move || {
                crate::canvas::spawn_for_tool(draft, async move {
                    visible.set(false);
                    while mounted.get() {
                        tokio::time::sleep(Duration::from_millis(1)).await;
                    }
                    assert!(remember_launch(draft, &mounted, Ok(run)).is_none());
                });
            });
            rsx! {}
        }
        fn shell(finished: Rc<Cell<bool>>) -> Element {
            let visible = use_signal(|| true);
            let mut first = use_signal(RequestDraft::default);
            let second = use_signal(RequestDraft::default);
            let run = use_hook(RunId::new);
            if visible() {
                rsx! {InitiatingForm{draft:first,visible,run}}
            } else {
                if first.peek().brief.is_empty() {
                    first.write().brief = "Later edit".into();
                }
                assert!(second.read().planning.last_run.is_none());
                if let Some(recovered) = first.read().planning.last_run {
                    assert_eq!(recovered, run);
                    assert_eq!(first.read().brief, "Later edit");
                    finished.set(true);
                }
                rsx! {}
            }
        }
        let finished = Rc::new(Cell::new(false));
        let mut dom = VirtualDom::new_with_props(shell, finished.clone());
        dom.rebuild_in_place();
        tokio::time::timeout(Duration::from_secs(2), async {
            while !finished.get() {
                dom.wait_for_work().await;
                dom.render_immediate(&mut dioxus_core::NoOpMutations);
            }
        })
        .await
        .unwrap();
    }

    #[test]
    fn queued_selection_does_not_unmount_an_editing_inspector() {
        fn shell() -> Element {
            let focus = use_signal(Focus::default);
            let mut editing = use_signal(|| false);
            use_hook(move || {
                let run = RunId::new();
                let a: axiom_engine::planning::TaskId = "one".to_owned().try_into().unwrap();
                let b: axiom_engine::planning::TaskId = "two".to_owned().try_into().unwrap();
                select_task(focus, editing, run, a.clone());
                editing.set(true);
                select_task(focus, editing, run, b.clone());
                assert_eq!(focus.peek().task, Some((run, a)));
                editing.set(false);
                select_task(focus, editing, run, b.clone());
                assert_eq!(focus.peek().task, Some((run, b)));
            });
            rsx! {}
        }
        VirtualDom::new(shell).rebuild_in_place();
    }
}
