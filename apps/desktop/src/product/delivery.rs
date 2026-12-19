use super::*;
use axiom_engine::{
    product::build::{Action as Control, Phase},
    profiles::Slot,
    settings::EffectiveSettings,
};
use std::path::PathBuf;

pub(super) fn phase(l: Language, phase: Phase) -> &'static str {
    match phase {
        Phase::Initializing => l.translated(
            "Creating local repository",
            "Creazione del repository locale",
        ),
        Phase::Ready => l.translated(
            "Ready for next increment",
            "Pronto per il prossimo incremento",
        ),
        Phase::Working => l.translated("Implementing", "Sviluppo in corso"),
        Phase::Reviewing => l.translated("Independent review", "Revisione indipendente"),
        Phase::Checkpointing => l.translated(
            "Recording verified changes",
            "Registrazione delle modifiche verificate",
        ),
        Phase::Packaging => {
            l.translated("Creating local package", "Creazione del pacchetto locale")
        }
        Phase::Complete => l.translated("Package ready", "Pacchetto pronto"),
        Phase::Paused => l.translated("Paused", "In pausa"),
        Phase::Blocked => l.translated("Needs attention", "Richiede attenzione"),
    }
}

fn fault(l: Language, e: Error) -> &'static str {
    match e {
        Error::Invalid=>l.translated("Check the empty destination, approved paths and commands.","Controlla la destinazione vuota, i percorsi approvati e i comandi."),
        Error::Stale=>l.translated("Refresh and compare the registered checkout and commit. Preserve all local edits.","Aggiorna e confronta la copia registrata e il commit. Conserva tutte le modifiche locali."),
        Error::Denied=>l.translated("Check approval, project limits, settings and pending reviews in Pipeline.","Controlla approvazione, limiti del progetto, impostazioni e revisioni in attesa in Pipeline."),
        Error::Storage=>l.translated("Check Git, folder permissions and available space.","Controlla Git, i permessi della cartella e lo spazio disponibile."),
        Error::ReviewTooLarge=>l.review_error(axiom_engine::feature::Error::ReviewTooLarge),
        Error::UnsupportedPatch=>l.review_error(axiom_engine::feature::Error::UnsupportedPatch),
        Error::PatchTooLarge=>l.review_error(axiom_engine::feature::Error::PatchTooLarge),
        Error::ArchiveTooLarge=>l.review_error(axiom_engine::feature::Error::ArchiveTooLarge),
        Error::Unavailable=>l.translated("Check the T3 Code connection and project agent profiles.","Controlla la connessione a T3 Code e i profili degli agenti del progetto."),
        Error::Uncertain=>l.translated("Inspect the existing operation. Do not initialize the directory or repeat a check manually.","Verifica l’operazione esistente. Non inizializzare la cartella né ripetere una verifica manualmente."),
    }
}

#[component]
fn AbandonSetup(l: Language, disabled: bool, submit: EventHandler<Control>) -> Element {
    let mut acknowledged = use_signal(|| false);
    rsx! {
        details {class:"product-fold",
            summary {{l.translated("Release stalled setup","Sblocca configurazione interrotta")}}
            div {class:"product-stack",
                p {class:"notice",{l.translated("Inspect the saved operation first. Release only if setup has stopped. Axiom leaves the directory and all files untouched. Your approvals remain valid. Starting again requires an empty folder and fresh authorization.","Verifica prima l’operazione salvata. Procedi solo se la configurazione si è interrotta. Axiom conserva la cartella e tutti i file. Le approvazioni restano valide. Per ricominciare servono una cartella vuota e una nuova autorizzazione.")}}
                label {class:"product-check",
                    input {r#type:"checkbox",disabled,checked:acknowledged(),onchange:move |e|acknowledged.set(e.checked())}
                    {l.translated("I inspected the original setup and want to release it.","Ho verificato la configurazione originale e voglio sbloccarla.")}
                }
                button {id:"release-product",disabled:disabled||!acknowledged(),onclick:move |_|{
                    if acknowledged()&&!disabled {acknowledged.set(false);submit.call(Control::AbandonInitialization);}
                },{l.translated("Release setup","Sblocca configurazione")}}
            }
        }
    }
}

#[component]
pub(super) fn Progress(
    l: Language,
    p: Product,
    online: bool,
    editor: Editor,
    locked: bool,
    changing: bool,
    track: EventHandler<RunId>,
) -> Element {
    let id = p.project;
    let seq = p.sequence;
    let submit = EventHandler::new(move |action: Control| {
        editor.dispatch(seq, Command::Build(id, seq, Box::new(action)))
    });
    let build = p.build.as_deref();
    let Some(plan) = &p.proposal else {
        return rsx! {};
    };
    let count = plan.increments.len();
    let done = plan
        .increments
        .iter()
        .filter(|item| build.is_some_and(|b| b.done(&item.id)))
        .count();
    let title = build.map_or_else(
        || l.translated("Ready to build", "Pronto per lo sviluppo"),
        |b| phase(l, b.phase),
    );
    let complete = build.is_some_and(|b| b.phase == Phase::Complete);
    let allowed = p.status == Status::Approved && !changing;
    rsx! {
        div {class:"product-stack",
            div {class:"product-card product-stack",
                div {class:"product-actions",
                    h2 {role:"status","{title}"}
                    span {{l.translated("Verified increments","Incrementi verificati")} " · {done} / {count}"}
                }
                progress {aria_label:l.translated("Verified increments","Incrementi verificati"),max:"{count}",value:"{done}"}
                if let Some(b)=build {
                    div {class:"product-actions",
                        if let Some(run)=b.active {
                            button {class:"primary",onclick:move |_|track.call(run),"{l.view(crate::canvas::WorkspaceView::Pipeline)} →"}
                            code {{b.batch.join(" · ")}}
                        }
                        if b.can_pause() {
                            button {id:"pause-product",disabled:locked,onclick:move |_|submit.call(Control::Pause),{l.translated("Pause","Pausa")}}
                        }
                        if p.status==Status::Approved {
                            button {id:"inspect-product",disabled:locked||changing,onclick:move |_|submit.call(Control::Inspect),
                                if complete {{l.translated("Verify package","Verifica pacchetto")}}
                                else {{l.translated("Inspect saved operation","Verifica operazione salvata")}}}
                        }
                    }
                    if b.can_pause() {
                        small {{l.translated("After an interruption, inspect the saved operation first. Resume only once it is paused.","Dopo un’interruzione, verifica prima l’operazione salvata. Riprendi solo quando è in pausa.")}}
                    }
                    if !complete {
                        small {if b.automatic {{l.translated("Automatic advance","Avanzamento automatico")}}else{{l.translated("One batch at a time","Un gruppo alla volta")}}
                            " · "{l.translated("Pausing stops new assignments. Work already started can finish.","La pausa blocca le nuove assegnazioni. Le attività già avviate possono terminare.")}}
                    }
                    if b.phase==Phase::Initializing && p.status==Status::Approved {
                        AbandonSetup {l,disabled:locked||changing,submit}
                    }
                    if let Some(e)=b.fault {
                        if let Some(run)=b.active && b.phase==Phase::Blocked {
                            Blocked {key:"{run}-{seq}",l,run,error:e}
                        } else {
                            p {role:"alert",class:"notice","{fault(l,e)}"}
                        }
                    }
                }
                if let Operation::Finished(Err(e))=(editor.operation)(){p {role:"alert",class:"notice","{fault(l,e)}"}}
                if !allowed {p {class:"notice",{l.translated("Save pending changes and approve the current roadmap before continuing.","Salva le modifiche in sospeso e approva il piano corrente prima di continuare.")}}}
            }
            div {class:"product-grid",
                div {class:"product-stack",
                    if let Some(b)=build {
                        div {class:"product-card product-stack",
                            if let Some(package)=&b.package && complete {
                                h2 {{l.translated("Local ZIP archive","Archivio ZIP locale")}}
                                details {class:"product-fold",
                                    summary {{l.translated("Show package path","Mostra percorso del pacchetto")}}
                                    input {readonly:true,aria_label:l.translated("Package path","Percorso pacchetto"),value:"{package.display()}"}
                                }
                                strong {{l.translated("Run instructions","Istruzioni di avvio")}}
                                code {class:"product-instructions","{plan.run}"}
                                small {{l.translated("Extract the archive before running. Verify the main journey in a clean environment.","Estrai l’archivio prima dell’avvio. Verifica il percorso principale in un ambiente pulito.")}}
                            }
                            details {class:"product-fold",
                                summary {{l.translated("Show repository path","Mostra percorso del repository")}}
                                input {readonly:true,aria_label:l.translated("Local repository","Repository locale"),value:"{b.directory.display()}"}
                            }
                            if let Some(head)=&b.base {code {"main · {head}"}}
                            if let Some(checkpoint)=&b.pending {
                                p {class:"notice",{l.translated("Pending checkpoint","Checkpoint in attesa")} " · {checkpoint.head}"}
                            }
                        }
                    }
                    if allowed && build.is_none_or(|b|b.can_resume()) {
                        if p.ready_to_package() {
                            LocalExport {l,locked,submit}
                        } else if !online && build.is_some() {
                            p {class:"notice","{l.workspace().offline}"}
                        } else {
                            Grant {l,p:p.clone(),online,locked,submit}
                        }
                    }
                    if let Some(b)=build {
                        for checkpoint in b.checkpoints.iter().rev(){
                            div {class:"product-card product-stack",
                                h3 {class:"status-Finished","✓ " {checkpoint.increments.join(" · ")}}
                                code {"{checkpoint.head}"}
                                p {{l.translated("Checkpoint","Checkpoint")} " v{checkpoint.sequence} · "
                                    {l.translated("Independent review","Revisione indipendente")} " v{checkpoint.review}"}
                                for cmd in &checkpoint.checks {code {"✓ {cmd}"}}
                                button {onclick:{let run=checkpoint.run;move |_|track.call(run)},
                                    {l.translated("Inspect evidence in Pipeline","Esamina le prove in Pipeline")} " →"}
                            }
                        }
                    }
                }
                div {class:"product-stack product-side",
                    div {class:"product-card product-stack",
                        h2 {{l.translated("Milestones","Tappe")}}
                        for item in &plan.increments {
                            div {class:if build.is_some_and(|b|b.done(&item.id)){"product-entry accepted"}else{"product-entry"},
                                h3 {"{item.milestone} · {item.title}"}
                                if build.is_some_and(|b|b.done(&item.id)) {
                                    small {"✓ " {l.translated("Verified","Verificato")}}
                                } else if build.is_some_and(|b|b.batch.contains(&item.id)) {
                                    small {"{title}"}
                                } else if p.next()==Some(item) {
                                    small {{l.translated("Next increment","Prossimo incremento")}}
                                }
                                p {"{item.objective}"}
                                details {summary {{l.translated("Acceptance criteria","Criteri di accettazione")}}
                                    for criterion in &item.criteria {p {"• {criterion}"}}
                                }
                            }
                        }
                    }
                    if p.reference().is_some() {
                        div {class:"product-card product-stack",design::Chosen {l,p:p.clone()}}
                    }
                    details {class:"product-card",summary {{l.translated("Risks and exclusions","Rischi ed esclusioni")}}
                        p {"{plan.risks}"} p {"{plan.exclusions}"}
                    }
                }
            }
        }
    }
}

#[component]
fn LocalExport(l: Language, locked: bool, submit: EventHandler<Control>) -> Element {
    let engine = crate::lifecycle::status();
    let ready = engine
        .read()
        .as_ref()
        .is_some_and(|s| !s.reconciling && !s.paused);
    rsx! {
        div {class:"product-card product-stack",
            p {{l.translated("All increments are verified. Export the recorded revision locally without starting an agent.","Tutti gli incrementi sono verificati. Esporta la revisione registrata in locale senza avviare agenti.")}}
            if !ready {small {{l.translated("Wait for the engine or resume it in Settings.","Attendi il motore o riattivalo nelle Impostazioni.")}}}
            button {class:"primary",disabled:locked||!ready,onclick:move |_|submit.call(Control::Resume{automatic:false}),
                {l.translated("Create local ZIP","Crea ZIP locale")}}
        }
    }
}

#[component]
fn Blocked(l: Language, run: RunId, error: Error) -> Element {
    let findings = use_resource(move || {
        crate::lifecycle::epoch();
        async move {
            let review = journal().await.ok()?.review(run).await.ok()??;
            let issues: Vec<_> = review
                .findings
                .into_iter()
                .filter(|f| f.blocking())
                .collect();
            (!issues.is_empty()).then_some(issues)
        }
    });
    let items = findings.read();
    let Some(Some(issues)) = items.as_ref() else {
        return rsx! {p {role:"alert",class:"notice","{fault(l,error)}"}};
    };
    rsx! {
        div {class:"product-stack", role:"alert",
            strong {class:"notice",{l.translated("Review blocked delivery. Open Pipeline to inspect or repair the findings.","La revisione ha bloccato la consegna. Apri Pipeline per esaminare o correggere i problemi.")}}
            for issue in issues {
                div {class:"product-entry",
                    strong {"{issue.path}"}
                    p {"{issue.description}"}
                    small {"{issue.impact}"}
                }
            }
        }
    }
}

#[component]
fn Grant(
    l: Language,
    p: Product,
    online: bool,
    locked: bool,
    submit: EventHandler<Control>,
) -> Element {
    let id = p.project;
    let policy = use_resource(move || {
        crate::lifecycle::epoch();
        async move {
            journal()
                .await
                .ok()?
                .settings(id)
                .await
                .ok()?
                .effective()
                .ok()
        }
    });
    let engine = crate::lifecycle::status();
    let state = engine.read();
    let ready = online && state.as_ref().is_some_and(|s| !s.reconciling && !s.paused);
    let instance = state.as_ref().map(|s| s.instance);
    rsx! {
        div {class:"product-card product-stack",
            if !online {p {class:"notice","{l.workspace().offline}"}}
            else if !ready {p {class:"notice",{l.translated("Wait for the engine or resume it in Settings.","Attendi il motore o riattivalo nelle Impostazioni.")}}}
            match policy.read().as_ref(){
                None=>rsx!{p {role:"status","{l.catalog().loading}"}},
                Some(None)=>rsx!{p {role:"alert",class:"notice",{l.translated("Project limits unavailable.","Limiti del progetto non disponibili.")}}},
                Some(Some(settings))=>rsx!{
                    for key in [(instance,settings.revision,ready)] {
                        Consent {key:"{key:?}",l,p:p.clone(),settings:settings.clone(),ready,locked,submit}
                    }
                }
            }
        }
    }
}

#[component]
fn Consent(
    l: Language,
    p: Product,
    settings: EffectiveSettings,
    ready: bool,
    locked: bool,
    submit: EventHandler<Control>,
) -> Element {
    let mut path = use_signal(String::new);
    let mut auto = use_signal(|| false);
    let mut confirmed = use_signal(|| false);
    let start = p.build.is_none();
    let available = ready && !locked && (!start || PathBuf::from(path()).is_absolute());
    let Some(plan) = p.proposal.as_ref() else {
        return rsx! {};
    };
    rsx! {
        h2 {if start {{l.translated("Choose an empty folder","Scegli una cartella vuota")}}else{{l.translated("Resume this build","Riprendi lo sviluppo")}}}
        if start {
            label {{l.translated("Absolute path to an existing empty folder","Percorso assoluto di una cartella vuota esistente")}
                input {id:"product-folder",disabled:locked,initial_value:"{path}",oninput:move |e|{confirmed.set(false);path.set(e.value());}}
            }
            small {{l.translated("Axiom will initialize Git on main, commit AGENTS.md and register this folder. Existing files or a parent repository block setup.","Axiom inizializzerà Git su main, registrerà AGENTS.md in un commit e collegherà la cartella. File esistenti o un repository superiore bloccano la creazione.")}}
        }
        if let Some(b)=&p.build {
            label {{l.translated("Authorized destination","Destinazione autorizzata")}
                input {readonly:true,value:"{b.directory.display()}"}
            }
        }
        strong {{l.translated("Write paths and checks","Percorsi di scrittura e verifiche")}}
        small {{l.translated("Agents may read the entire repository. A dot allows writes anywhere in the repository.","Gli agenti possono leggere l’intero repository. Un punto consente di scrivere ovunque nel repository.")}}
        for item in &plan.increments {
            div {class:"product-entry",
                h3 {"{item.title}"}
                code {{item.scope.join(" · ")}}
                for check in &item.checks {code {"$ {check}"}}
            }
        }
        p {{l.translated("Only approve trusted commands. They run with your local permissions. T3 Code receives the approved work for implementation and review. No push or paid fallback.","Approva solo comandi affidabili. Vengono eseguiti con i tuoi permessi locali. T3 Code riceve il lavoro approvato per sviluppo e revisione. Nessun push o ripiego a pagamento.")}}
        div {
            strong {{l.translated("Model routing preview","Anteprima dei modelli")}}
            for slot in [Slot::Worker,Slot::Reviewer] {
                p {"{l.slot(slot)} · "
                    if let Some(model)=settings.routing_preview(slot,None,false).and_then(|route|route.chosen) {
                        "{l.model(model)}"
                    } else {
                        {l.translated("No route confirmed. Check Agents.","Nessun percorso confermato. Controlla Agenti.")}
                    }
                }
            }
        }
        details {class:"product-fold",
            summary {"{l.history().policy} · v{settings.revision} · {l.autonomy(settings.autonomy.value)}"}
            for (limit,value) in &settings.limits {p {"{l.limit(*limit)} · {value.value}"}}
        }
        label {class:"product-check",
            input {r#type:"checkbox",id:"product-automatic",disabled:locked,checked:auto(),onchange:move |e|{confirmed.set(false);auto.set(e.checked());}}
            {l.translated("Continue automatically after verified checkpoints within project limits","Continua automaticamente dopo i checkpoint verificati entro i limiti del progetto")}
        }
        label {class:"product-check",
            input {r#type:"checkbox",id:"product-authorize",disabled:!available,checked:confirmed()&&available,onchange:move |e|confirmed.set(e.checked())}
            {l.translated("I verified my T3 Code subscription and authorize this destination, the listed checks and agent work.","Ho verificato l’abbonamento T3 Code e autorizzo questa destinazione, le verifiche elencate e il lavoro degli agenti.")}
        }
        button {id:"build-product",class:"primary",disabled:!available||!confirmed(),onclick:move |_|{
            if !confirmed()||!available{return;}
            confirmed.set(false);
            let automatic=auto();
            submit.call(if start {Control::Start{directory:PathBuf::from(path()),automatic}} else {Control::Resume{automatic}});
        },
            if start {{l.translated("Create repository and start","Crea repository e avvia")}}else{{l.translated("Resume","Riprendi")}}
        }
    }
}
