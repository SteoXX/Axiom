use crate::{inbox::RunTarget, messages::Language, profile_path};
use axiom_background::workflows::{Command, Reply};
use axiom_engine::{clarification::ProjectId, decisions::Error};
use axiom_infrastructure::recovery::{Notice, Target};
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
    let disabled = busy()
        || crate::lifecycle::status()
            .read()
            .as_ref()
            .is_none_or(|s| s.reconciling);
    let terminal = notice.terminal;
    let title = language.recovery_title(target);
    let description = language.recovery_guidance(notice.cause);
    let copy = language.recovery();
    let action = if terminal { copy.dismiss } else { copy.check };
    rsx! {
        section { class: "inbox-detail", "data-recovery-run": "{run}",
            div { class: "inbox-heading",
                strong { "{title}" }
                code { "{run}" }
            }
            if let Target::Publication(_, repository, operation) = target {
                code { "{language.implementation_messages().repository} · {repository}" }
                code { "{copy.operation} · {operation}" }
            }
            if let Some(task) = task {
                code { "{language.inbox().task} · {task}" }
            }
            if notice.cancel_requested {
                p { "{copy.cancel}" }
            }
            p { "{description}" }
            if terminal { p { "{copy.terminal}" } }
            div { class: "inbox-footer",
                button { disabled, onclick: move |_| {
                    busy.set(true);
                    feedback.set(None);
                    spawn(async move {
                        let command = if terminal {
                            Command::DismissRecovery(target)
                        } else {
                            Command::Recover(target)
                        };
                        let result = crate::lifecycle::submit(command).await;
                        feedback.set(Some(matches!(result, Ok(Reply::Recovery(Ok(()))))));
                        busy.set(false);
                    });
                }, "{action}" }
                if let Some(link) = open {
                    button { onclick: move |_| open_run.call(link.clone()), "{language.inbox().open_run}" }
                }
            }
            if busy() && !terminal { p { role: "status", aria_label: copy.checking, "{copy.checking}" } }
            else if let Some(result) = feedback() {
                if result && !terminal { p { role: "status", aria_label: copy.checked, "{copy.checked}" } }
                else if !result { p { role: "alert", aria_label: copy.failed, "{copy.failed}" } }
            }
        }
    }
}
