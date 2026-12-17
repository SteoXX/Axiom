mod inspector;
use crate::{
    discovery::Report,
    messages::Language,
    plan_graph::PlanGraph,
    profile_path,
    workspace::{Focus, RequestDraft, ready},
};
use axiom_engine::{
    catalog::{Project, Target},
    clarification::{self, valid_input},
    decisions::DecisionId,
    ids::{RequestId, RunId},
    planning::{
        Error, Generation, Journal, Model, Planner, State,
        review::{self, Disposition, Edit, Impact, Request},
    },
    settings::{EffectiveSettings, Flag},
};
use axiom_infrastructure::SqliteJournal;
use axiom_providers::{LocalCli, T3};
use dioxus::prelude::*;
use std::{cell::Cell, collections::BTreeSet, rc::Rc};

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Options {
    model: Model,
    read: String,
    write: String,
    impacts: BTreeSet<Impact>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            model: Model::SolMedium,
            read: ".".into(),
            write: ".".into(),
            impacts: BTreeSet::new(),
        }
    }
}

fn repository_label(repo: &axiom_engine::catalog::Repository) -> String {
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
    SqliteJournal::open(&profile_path().ok_or(Error::Storage)?)
        .await
        .map_err(|_| Error::Storage)
}

async fn provider() -> Result<LocalCli, Error> {
    let (_, cli) = T3
        .local()
        .await
        .map_err(|_| Error::Provider(clarification::Error::Unavailable))?;
    cli.ok_or(Error::Provider(clarification::Error::Unavailable))
}

async fn start(
    project: Project,
    draft: RequestDraft,
    settings: EffectiveSettings,
) -> Result<RunId, Error> {
    let request = Request {
        request: RequestId::new(),
        run: RunId::new(),
        brief: draft.brief,
        criteria: lines(&draft.criteria),
        conventions: draft.conventions,
        repositories: draft.repositories,
        read: lines(&draft.planning.read),
        write: lines(&draft.planning.write),
        impacts: draft.planning.impacts,
    };
    let run = request.run;
    let planner = Planner {
        journal: journal().await?,
        threads: provider().await?,
    };
    let result = planner
        .request(&project, request, draft.planning.model, settings)
        .await;
    // A lost receipt leaves a recoverable launch. Route to the original run
    // instead of inviting a second start from the draft.
    if let Err(e) = result
        && planner.journal.generation(run).await?.is_none()
    {
        return Err(e);
    }
    Ok(run)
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
    let mut authorized = use_signal(|| None::<RequestDraft>);
    let text = draft.read();
    let options = &text.planning;
    let invalid_target = project.local_t3.is_none()
        || project.repositories.iter().any(|r| {
            text.repositories.contains(&r.id) && !matches!(r.registration.target, Target::Local(_))
        });
    let blocked = busy()
        || authorized.read().as_ref() != Some(&*text)
        || project.archived
        || invalid_target
        || !ready(discovery)
        || text.repositories.is_empty()
        || !valid_input(&text.brief)
        || lines(&text.criteria).is_empty()
        || !valid_input(&text.conventions);
    rsx! {
        style { {include_str!("planning.css")} }
        div {class:"plan-generate",
            if invalid_target {p {class:"notice","{l.missing}"}}
            label {r#for:"planning-model","{l.model}"}
            select {id:"planning-model", disabled:busy(), value:if options.model==Model::SolMedium{"sol"}else{"astra"},
                onchange:move |e| {
                    authorized.set(None);
                    draft.write().planning.model=if e.value()=="astra"{Model::AstraHigh}else{Model::SolMedium};
                },
                option {value:"sol","{language.model(Model::SolMedium)}"}
                option {value:"astra","{language.model(Model::AstraHigh)}"}
            }
            details {
                summary {"{l.grants}"}
                small {"{l.scope_hint}"}
                label {r#for:"plan-read","{language.inbox().read}"}
                textarea {id:"plan-read",rows:2,disabled:busy(),initial_value:"{options.read}",oninput:move |e|{authorized.set(None); draft.write().planning.read=e.value();}}
                label {r#for:"plan-write","{language.inbox().write}"}
                textarea {id:"plan-write",rows:2,disabled:busy(),initial_value:"{options.write}",oninput:move |e|{authorized.set(None); draft.write().planning.write=e.value();}}
                for repo in &project.repositories {
                    if text.repositories.contains(&repo.id){
                        strong { "{repository_label(repo)}" }
                        for check in &repo.registration.checks { code {"{check}"} }
                    }
                }
            }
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
            small {"{l.billing}"}
            label {class:"plan-check",
                input {r#type:"checkbox",id:"plan-consent",disabled:busy()||invalid_target,checked:authorized.read().as_ref()==Some(&*text),onchange:move|e|authorized.set(e.checked().then(||draft.peek().clone()))}
                "{l.consent}"
            }
            if let Some(problem)=error.read().as_ref() {p {role:"alert",class:"notice","{language.plan_error(problem)}"}}
            button {id:"generate-plan",class:"primary",disabled:blocked,onclick:move |_|{
                if blocked || *busy.peek() || authorized.peek().as_ref()!=Some(&*draft.peek()){return;}
                let project=project.clone();
                let settings=settings.clone();
                let draft=draft.peek().clone();
                busy.set(true);
                let pending=Pending(busy);
                authorized.set(None);
                error.set(None);
                let mounted=mounted.clone();
                crate::canvas::spawn_for_tool(busy,async move{
                    let result=start(project,draft,settings).await;
                    drop(pending);
                    if mounted.get(){match result {Ok(run)=>review.call(run),Err(e)=>error.set(Some(e))}}
                });
            },if busy(){"{language.messages().contacting}"}else{"{l.generate}"}}
        }
    }
}

enum Action {
    Inspect,
    Resume,
    Edit(Box<Edit>),
}

async fn apply(expected: Generation, action: Action) -> Result<(), Error> {
    let db = journal().await?;
    if db.generation(expected.input.run).await?.as_ref() != Some(&expected) {
        return Err(Error::Stale);
    }
    match action {
        Action::Edit(change) => {
            review::edit(&db, &expected, *change).await?;
        }
        Action::Inspect | Action::Resume => {
            let planner = Planner {
                journal: db,
                threads: provider().await?,
            };
            match action {
                Action::Inspect => {
                    planner.inspect_exact(&expected).await?;
                }
                _ => {
                    planner.continue_after_answer(&expected).await?;
                }
            }
        }
    }
    Ok(())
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
    let mut snapshot = use_resource(move || async move {
        journal()
            .await?
            .generation(run)
            .await?
            .filter(|g| g.input.project == id)
            .ok_or(Error::Stale)
    });
    let mut reload = move || {
        snapshot.clear();
        snapshot.restart();
    };
    let dispatch = EventHandler::new(move |(g, action): (Generation, Action)| {
        if *busy.peek() || snapshot.peek().as_ref().and_then(|r| r.as_ref().ok()) != Some(&g) {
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
            if let Some(e)=feedback.read().as_ref(){p {role:"alert",class:"notice","{language.plan_error(e)}"}}
            match snapshot.read().as_ref(){
                None=>rsx!{ p {role:"status","{language.catalog().loading}"} },
                Some(Err(e))=>rsx!{p {role:"alert",class:"notice","{language.plan_error(e)}"}},
                Some(Ok(g))=>rsx!{ Content {key:"{run}-{g.sequence}",g:g.clone(),language,discovery,focus,inbox,dispatch,archived:project.archived} },
            }
        }
    }
}

#[component]
fn Content(
    g: Generation,
    language: Language,
    discovery: Report,
    mut focus: Signal<Focus>,
    inbox: EventHandler<DecisionId>,
    dispatch: EventHandler<(Generation, Action)>,
    archived: bool,
) -> Element {
    let l = language.plan();
    let busy = use_context::<Busy>().0();
    let blocked = busy || archived;
    let offline = !ready(discovery);
    let mut authorized = use_signal(|| false);
    let command = EventHandler::new({
        let original = g.clone();
        move |action| dispatch.call((original.clone(), action))
    });
    let run = g.input.run;
    let revision = g.revision.0;
    let plan = g.plan();
    let editing = use_signal(|| false);
    let mut legacy_selected = use_signal(|| None);
    let selected = focus
        .read()
        .task
        .as_ref()
        .filter(|(r, _)| *r == run)
        .and_then(|(_, id)| plan?.tasks.iter().find(|t| t.id == *id))
        .or_else(|| plan?.tasks.first());
    rsx! {
        div {class:"plan-overview",
            div {
                strong {"{g.input.brief}"}
                p {"{language.inbox().plan} v{revision} · T3 Code · Codex · {language.model(g.model)}"}
                if let Some(w)=&g.workspace {
                    small {"{l.policy} · {language.autonomy(w.settings.autonomy.value)} · {language.history().policy} {w.settings.revision}"}
                    if w.settings.flags.get(&Flag::ConfirmEveryPlan).is_some_and(|f| f.value) { small {" · {language.flag(Flag::ConfirmEveryPlan)}"} }
                }
            }
            if let Some(p)=plan && g.state==State::Review {
                div {class:"plan-actions",
                    strong {id:"plan-disposition","{language.disposition(p.disposition)}"}
                    if p.disposition!=Disposition::Declined{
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
                button {class:"primary",disabled:busy, onclick:move |_|inbox.call(decision.context.id),"{language.inbox().title} →"}
            }
        } else if g.state.pending(){
            p {"{l.waiting}"}
            if offline {p {class:"notice","{language.workspace().offline}"}}
            button {id:"inspect-plan",class:"primary",disabled:offline||busy,onclick:move |_|command.call(Action::Inspect),"{l.inspect}"}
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
            div {class:"plan-body",
                div {class:"plan-main",
                    div {class:"plan-reasons",
                        if p.impacts.is_empty(){small {"{l.simple}"}}
                        for impact in &p.impacts {small {"{language.impact(*impact)}"}}
                    }
                    fieldset {class:"plan-canvas",disabled:editing()||busy,
                        PlanGraph {language,tasks:p.tasks.clone(),selected:Some(task.id.clone()),onselect:move|id|focus.write().task=Some((run,id))}
                    }
                    p {"{p.rationale}"}
                    small {"{l.no_execution}"}
                }
                inspector::Inspector {key:"{task.id}",language,task:task.clone(),g:g.clone(),editing,disabled:blocked,submit:move|edit|command.call(Action::Edit(Box::new(edit)))}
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
