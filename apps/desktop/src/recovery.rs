use crate::{inbox::RunTarget, messages::Language, profile_path};
use axiom_background::workflows::{Command, Reply};
use axiom_engine::{clarification::ProjectId, decisions::Error};
use axiom_infrastructure::recovery::{Cause, Notice, Target};
use dioxus::prelude::*;

pub(crate) fn use_items(project: Option<ProjectId>) -> Resource<Result<Vec<Notice>, Error>> {
    use_resource(move || {
        let _ = crate::lifecycle::epoch();
        async move {
            crate::open_journal(&profile_path().ok_or(Error::Storage)?)
                .await
                .map_err(|_| Error::Storage)?
                .recovery_inbox(project)
                .await
                .map_err(|_| Error::Storage)
        }
    })
}

pub(crate) fn title(language: Language, target: Target) -> &'static str {
    match target {
        Target::Clarification(_) => language.translated("Clarification", "Chiarimento"),
        Target::Planning(..) => language.translated("Plan generation", "Generazione del piano"),
        Target::Implementation(_) => language.translated("Implementation", "Implementazione"),
        Target::Draft(_) => language.translated("Draft pull request", "Bozza di pull request"),
        Target::Worker(..) => language.translated("Task recovery", "Ripristino dell’attività"),
        Target::Review(..) => language.translated("Independent review", "Revisione indipendente"),
        Target::Publication(..) => language.translated("Publication", "Pubblicazione"),
    }
}

fn guidance(language: Language, cause: Cause) -> &'static str {
    let tr = |en, it| language.translated(en, it);
    match cause {
        Cause::ProviderUnavailable => tr(
            "Reconnect the original T3 profile, then check its recorded session.",
            "Riconnetti il profilo T3 originale, poi controlla la sessione registrata.",
        ),
        Cause::Timeout => tr(
            "The original session did not respond in time. Check its status again when T3 responds.",
            "La sessione originale non ha risposto in tempo. Controlla lo stato quando T3 risponde.",
        ),
        Cause::Quota => tr(
            "The provider reported exhausted quota. Wait for quota on the original route.",
            "Il provider ha segnalato che la quota è esaurita. Attendi che si ripristini sul percorso originale.",
        ),
        Cause::Capacity => tr(
            "The configured capacity is occupied. Inspect the recorded session before another attempt.",
            "La capacità configurata è occupata. Controlla la sessione registrata prima di un altro tentativo.",
        ),
        Cause::OriginalSession => tr(
            "Inspect the original thread and turn in T3, then check their status.",
            "Controlla il thread e il turno originali in T3, poi verifica lo stato.",
        ),
        Cause::LinkedTarget => tr(
            "Open the original linked environment in T3 to inspect its session.",
            "Apri l’ambiente collegato originale in T3 per controllarne la sessione.",
        ),
        Cause::CancelRequested => tr(
            "Check that the original turn has stopped in T3, then verify its status.",
            "Accertati in T3 che il turno originale si sia fermato, poi verifica lo stato.",
        ),
        Cause::CheckoutChanged => tr(
            "Inspect the original worktree and branch. Keep any external changes and review the recorded revision before retrying.",
            "Controlla il worktree e il branch originali. Conserva le modifiche esterne e riesamina la revisione registrata prima di riprovare.",
        ),
        Cause::InterruptedCheck => tr(
            "Check whether the original process has exited. Keep its worktree and outputs for inspection.",
            "Verifica se il processo originale è terminato. Conserva il worktree e i suoi risultati per poterli controllare.",
        ),
        Cause::UnconfirmedCommit => tr(
            "Inspect the original branch for the candidate commit, then check its recorded status.",
            "Cerca il commit candidato nel branch originale, poi verifica lo stato registrato.",
        ),
        Cause::VerificationReady => tr(
            "The original turn has stopped. Open Implementation to verify its candidate.",
            "Il turno originale è terminato. Apri Implementazione per verificare il candidato.",
        ),
        Cause::UnconfirmedPreparation => tr(
            "Inspect the original worktree and any T3 project before reconciling this attempt.",
            "Controlla il worktree originale e l’eventuale progetto T3 prima di riconciliare il tentativo.",
        ),
        Cause::UnconfirmedDelivery => tr(
            "Inspect the recorded branch and pull request on GitHub, then check the original delivery again.",
            "Controlla il branch e la pull request registrati su GitHub, poi verifica di nuovo la pubblicazione originale.",
        ),
        Cause::DeliveryReady => tr(
            "The original push is confirmed. Open Implementation to continue the draft explicitly.",
            "Il push originale è confermato. Apri Implementazione per proseguire esplicitamente con la bozza.",
        ),
    }
}

#[component]
pub(crate) fn Items(
    language: Language,
    notices: Vec<Notice>,
    open_run: EventHandler<RunTarget>,
) -> Element {
    rsx! {
        for notice in notices {
            Item { key: "{notice.target:?}", language, notice, open_run }
        }
    }
}

#[component]
fn Item(language: Language, notice: Notice, open_run: EventHandler<RunTarget>) -> Element {
    let mut busy = use_signal(|| false);
    let mut feedback = use_signal(|| None);
    let target = notice.target;
    let run = target.run();
    let task = notice.task.clone();
    let open = match target {
        Target::Worker(..)
        | Target::Review(..)
        | Target::Planning(..)
        | Target::Publication(..) => notice.project.map(|project| RunTarget {
            project,
            run,
            task: notice.task,
        }),
        _ => None,
    };
    let title = title(language, target);
    let description = guidance(language, notice.cause);
    let checking = language.translated(
        "Checking original status…",
        "Verifica dello stato originale…",
    );
    let checked = language.translated("Original status checked.", "Stato originale verificato.");
    let failed = language.translated(
        "The engine could not check this operation.",
        "Il motore non ha potuto controllare questa operazione.",
    );
    let check = language.translated("Check original status", "Controlla lo stato originale");
    let cancel = language.translated("Cancellation requested", "Annullamento richiesto");
    rsx! {
        section { class: "inbox-detail",
            div { class: "inbox-heading",
                strong { "{title}" }
                code { "{run}" }
            }
            if let Some(task) = task {
                code { "{language.inbox().task} · {task}" }
            }
            if notice.cancel_requested {
                p { "{cancel}" }
            }
            p { "{description}" }
            div { class: "inbox-footer",
                button { disabled: busy(), onclick: move |_| {
                    busy.set(true);
                    feedback.set(None);
                    spawn(async move {
                        let result = crate::lifecycle::submit(Command::Recover(target)).await;
                        feedback.set(Some(matches!(result, Ok(Reply::Recovery(Ok(()))))));
                        busy.set(false);
                    });
                }, "{check}" }
                if let Some(link) = open {
                    button { onclick: move |_| open_run.call(link.clone()), "{language.inbox().open_run}" }
                }
            }
            if busy() { p { role: "status", "{checking}" } }
            else if let Some(result) = feedback() {
                if result { p { role: "status", "{checked}" } }
                else { p { role: "alert", "{failed}" } }
            }
        }
    }
}
