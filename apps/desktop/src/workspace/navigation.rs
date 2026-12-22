use super::*;
use WorkspaceView::*;

fn item(view: WorkspaceView) -> (&'static str, &'static str) {
    match view {
        Agents => (
            "agents",
            "M3 19v-2a5 5 0 0 1 5-5h3a5 5 0 0 1 5 5v2 M13 6.5a3.5 3.5 0 1 1-7 0 3.5 3.5 0 0 1 7 0 M16 4a3 3 0 0 1 0 6 M18 13a4 4 0 0 1 3 4v2",
        ),
        Overview => (
            "overview",
            "M3 3h7v7H3z M14 3h7v7h-7z M3 14h7v7H3z M14 14h7v7h-7z",
        ),
        Projects => (
            "projects",
            "M2 7V5a1 1 0 0 1 1-1h6l3 3h9a1 1 0 0 1 1 1v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2z M2 10h20",
        ),
        Product => (
            "product",
            "M3 7l9-5 9 5v10l-9 5-9-5z M3 7l9 5 9-5 M12 12v10 M7.5 4.5l9 5",
        ),
        Request => ("new-request", "M12 3v18 M3 12h18"),
        Review => ("review", "M4 13l5 5L20 6"),
        Pipeline => (
            "pipeline",
            "M3 3h6v6H3z M15 15h6v6h-6z M15 3h6v6h-6z M9 6h6 M12 6v12h3",
        ),
        Changes => (
            "changes",
            "M6 3v12 M18 9a9 9 0 0 1-9 9 M6 21a3 3 0 1 1 0-6 3 3 0 0 1 0 6 M18 9a3 3 0 1 1 0-6 3 3 0 0 1 0 6",
        ),
        Runs => ("runs", "M3 12h4l3-7 4 14 3-7h4"),
        Defects => (
            "defects",
            "M6 9h12v6a6 6 0 0 1-12 0z M9 9V7a3 3 0 0 1 6 0v2 M12 14v7 M3 6l3 3 M18 9l3-3 M2 13h4 M18 13h4 M3 20l3-3 M18 17l3 3",
        ),
        Analytics => ("analytics", "M3 3v18h18 M7 16v-5 M12 16V5 M17 16V8"),
        History => ("history", "M3 5v5h5 M3 10a9 9 0 1 1 1 7 M12 7v5l4 2"),
        Inbox => ("inbox", "M3 14l3-10h12l3 10v5H3z M3 14h5l2 3h4l2-3h5"),
        Clarification => ("local", "M4 4h16v13H9l-5 4z M8 9h8 M8 13h5"),
        Implementation => ("implementation", "M8 6l-6 6 6 6 M16 6l6 6-6 6 M14 4l-4 16"),
        Linked => ("linked", "M3 4h18v13H3z M12 17v4 M7 21h10"),
        Settings => (
            "settings",
            "M3 7h3m6 0h9 M3 17h9m6 0h3 M6 7a3 3 0 1 0 6 0a3 3 0 1 0-6 0 M12 17a3 3 0 1 0 6 0a3 3 0 1 0-6 0",
        ),
    }
}

#[component]
pub(super) fn Icon(view: WorkspaceView) -> Element {
    rsx! {
        svg { view_box: "0 0 24 24", width: "18", height: "18", fill: "none", stroke: "currentColor",
            stroke_width: "1.6", stroke_linecap: "round", stroke_linejoin: "round", "aria-hidden": "true",
            path { d: item(view).1 }
        }
    }
}

#[component]
fn Pending(project: Option<ProjectId>) -> Element {
    let products = crate::product::use_pending(project);
    let recoveries = crate::recovery::use_items(project);
    let coverage = crate::pipeline::coverage::use_inbox(project);
    let count = use_resource(move || {
        crate::lifecycle::epoch();
        async move {
            let db = journal().await.ok()?;
            Some(
                db.inbox(project).await.ok()?.len()
                    + db.budget_inbox(project).await.ok()?.len()
                    + crate::pipeline::verification::pending_count(
                        &db.verification_inbox(project).await.ok()?,
                        project,
                    )
                    + db.disputed_reviews(project)
                        .await
                        .ok()?
                        .iter()
                        .map(|r| r.dispute_count())
                        .sum::<usize>(),
            )
        }
    });
    let n = crate::product::pending_count(products)
        + count
            .read()
            .as_ref()
            .and_then(|count| *count)
            .unwrap_or_default()
        + coverage
            .read()
            .as_ref()
            .and_then(|rows| rows.as_ref().ok())
            .map_or(0, Vec::len)
        + recoveries
            .read()
            .as_ref()
            .and_then(|rows| rows.as_ref().ok())
            .map_or(0, Vec::len);
    rsx! {
        if n > 0 {
            span { class: "badge", "{n}" }
        }
    }
}

#[component]
pub(crate) fn Frame(
    language: Language,
    switch_language: EventHandler<()>,
    current: WorkspaceView,
    navigate: EventHandler<WorkspaceView>,
    mut catalog: Signal<catalog::State>,
    locked: bool,
    planning: bool,
    discovery: Report,
    children: Element,
) -> Element {
    let copy = language.workspace();
    let messages = language.messages();
    let other = language.other().messages();
    let data = catalog.read();
    let active = data.current();
    let scoped = !matches!(current, Implementation | Clarification | Linked);
    let id = active.map(|p| p.id);
    let groups: [(&str, &[WorkspaceView]); 4] = [
        (copy.workspace, &[Overview, Projects, Request, Product]),
        (
            copy.delivery,
            &[Inbox, Runs, Pipeline, Changes, Defects, History, Analytics],
        ),
        (copy.tools, &[Clarification, Implementation, Linked]),
        ("", &[Agents, Settings]),
    ];
    let disabled = |view| {
        let needs_project = matches!(
            view,
            Agents | Request | Product | Runs | Pipeline | Changes | Defects | History | Analytics
        );
        locked
            || (needs_project && active.is_none())
            || (matches!(view, Request | Agents) && active.is_some_and(|p| p.archived))
            || (view == Linked && discovery.read().is_none())
    };
    let actions = language.live().actions;
    let mut close_on_release = use_signal(|| false);
    rsx! {
        style { {include_str!("workspace.css")} }
        nav { class: "workspace-nav", aria_label: "{copy.workspace}",
            div { class: "wordmark",
                svg { view_box: "0 0 32 26", width: "30", height: "25", fill: "currentColor", "aria-hidden": "true",
                    path { d: "M0 25L14 0h5L5 25z M9 25l5-9h5l-5 9z M17 10l3-5 12 20h-6z" }
                }
                "Axiom"
            }
            for (heading, views) in groups {
                div { class: "nav-cluster",
                    if !heading.is_empty() { small { "{heading}" } }
                    for view in views.iter().copied() {
                        {{
                            rsx! {
                                button { id: item(view).0, aria_pressed: current == view || (current == Review && view == Runs),
                                    disabled: disabled(view),
                                    onclick: move |_| navigate.call(view),
                                    Icon { view }
                                    "{language.view(view)}"
                                    if view == Inbox && current != Inbox {
                                        for key in [(id, current, planning)] {
                                            Pending { key: "{key:?}", project: id }
                                        }
                                    }
                                }
                            }
                        }}
                    }
                }
            }
        }
        header { class: "workspace-bar",
            div { class: "crumbs",
                if scoped && !data.data.projects.is_empty() {
                    span { class: "monogram", "aria-hidden": "true",
                        {active.and_then(|p| p.name.chars().next()).map(|c| c.to_uppercase().to_string()).unwrap_or_default()}
                    }
                    select { id: "project-switch", aria_label: "{copy.active_project}", disabled: locked || data.needs_refresh(),
                        onchange: move |event| {
                            if !locked && let Ok(id) = ProjectId::parse(&event.value()) {
                                catalog.write().choose(id);
                            }
                        },
                        if active.is_none() {
                            option { disabled: true, selected: true, value: "", "{copy.active_project}" }
                        }
                        for project in &data.data.projects {
                            option { value: "{project.id}", selected: id == Some(project.id),
                                "{project.name}"
                                if project.archived { " · {language.catalog().archived}" }
                            }
                        }
                    }
                } else if scoped {
                    span { "{copy.workspace}" }
                } else {
                    span { "{copy.tools}" }
                }
                span { "aria-hidden": "true", "›" }
                strong { "{language.view(current)}" }
            }
            if scoped && let Some(id) = id && data.data.busy(id) {
                span { class: "work-indicator", "{language.catalog().active}" }
            }
            crate::lifecycle::Indicator {language}
            button { id: "language", lang: other.code, onclick: move |_| switch_language.call(()), "{other.name}" }
            button {id:"open-menu", aria_haspopup:"dialog",aria_controls:"command-menu",
                onmounted:move |_|{dioxus_document::eval(include_str!("shortcuts.js"));},
                onclick:move |_|{dioxus_document::eval("document.getElementById('command-menu').showModal()");},
                "{actions}" kbd {"⌘ / Ctrl K"}
            }
            button {
                id: "close",
                // On X11, exiting on Enter down can race the native input thread
                // handling Enter up. Keep pointer and accessibility clicks intact.
                onkeydown: move |event| {
                    if cfg!(target_os = "linux") && event.key() == Key::Enter {
                        event.prevent_default();
                        if !event.is_auto_repeating() && !event.is_composing() {
                            close_on_release.set(true);
                        }
                    }
                },
                onblur: move |_| close_on_release.set(false),
                onkeyup: move |event| {
                    if event.key() == Key::Enter && *close_on_release.peek() {
                        close_on_release.set(false);
                        dioxus_desktop::window().close();
                    }
                },
                onclick: |_| dioxus_desktop::window().close(),
                "{messages.close}"
            }
        }
        dialog {id:"command-menu",aria_label:actions,
            div {
                strong {"{actions}"}
                button {onclick:move |_|{dioxus_document::eval("document.getElementById('command-menu').close()");},"{language.catalog().cancel}"}
            }
            for view in groups.iter().flat_map(|(_,group)|group.iter().copied()) {
                button {"data-menu":item(view).0,disabled:disabled(view),onclick:move |_|{
                    dioxus_document::eval("document.getElementById('command-menu').close()");
                    navigate.call(view);
                },Icon{view} "{language.view(view)}"}
            }
        }
        div { class: "workspace-surface", {children} }
    }
}
