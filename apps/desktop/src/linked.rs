use crate::messages::Language;
use axiom_engine::linked::{Inventory, LinkError, LinkedEnvironments, Target};
use axiom_providers::T3;
use dioxus::prelude::*;

#[derive(Default)]
enum Check {
    #[default]
    Idle,
    Checking,
    Failed(LinkError),
    Listed(Inventory),
}

#[component]
pub fn LinkedPanel(language: Language, mut target: Signal<Target>) -> Element {
    let mut check = use_signal(Check::default);
    let Target::Linked(selected) = target() else {
        return rsx! {};
    };
    let state = check.read();
    let pending = matches!(*state, Check::Checking);
    let labels = language.messages();
    rsx! {
        div { class: "links",
            section {
                h1 { "{labels.linked}" }
                p { "{labels.links_help}" }
                button { class: "primary", id: "check-links", disabled: pending,
                    onclick: move |_| {
                        if matches!(*check.peek(), Check::Checking) {
                            return;
                        }
                        check.set(Check::Checking);
                        spawn(async move {
                            check.set(match T3.links().await {
                                Ok(links) => Check::Listed(links),
                                Err(error) => Check::Failed(error),
                            });
                        });
                    },
                    "{labels.check_links}"
                }
                div { role: "status",
                    match &*state {
                        Check::Idle => rsx! {},
                        Check::Checking => rsx! { p { "{labels.contacting}" } },
                        Check::Failed(error) => rsx! { p { class: "notice", "{language.link_error(*error)}" } },
                        Check::Listed(links) if links.is_empty() => rsx! {
                            p { "{labels.no_links}" }
                        },
                        Check::Listed(links) => rsx! {
                            p { "{labels.select_link}" }
                            for (&id, &link) in links {
                                button { key: "{id}", class: "link", aria_pressed: selected == Some(id),
                                    onclick: move |_| {
                                        if matches!(*target.peek(), Target::Linked(_))
                                            && matches!(&*check.peek(), Check::Listed(current) if current.contains_key(&id)) {
                                            target.set(Target::Linked(Some(id)));
                                        }
                                    },
                                    code { "{id}" }
                                    span { "{language.link_summary(link)}" }
                                }
                            }
                        },
                    }
                }
            }
            section { class: "inspector", aria_live: "polite",
                strong { "{labels.selected_link}" }
                if let Some(id) = selected {
                    code { "{id}" }
                    if let Check::Listed(links) = &*state {
                        if let Some(link) = links.get(&id) {
                            span { "{language.link_summary(*link)}" }
                            if link.can_suggest_handoff() {
                                p { "{labels.handoff}" }
                            } else {
                                p { class: "notice", "{labels.link_denied}" }
                            }
                        } else {
                            p { class: "notice", "{labels.link_missing}" }
                        }
                    } else {
                        p { "{labels.link_unverified}" }
                    }
                } else {
                    span { "{labels.none}" }
                }
                small { "{labels.link_settings}" }
            }
        }
    }
}
