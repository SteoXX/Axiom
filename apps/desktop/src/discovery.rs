use crate::messages::Language;
use axiom_engine::provider::{Discover, DiscoveryError, Operation, Readiness};
use axiom_providers::T3;
use dioxus::prelude::*;

#[component]
pub fn DiscoveryPanel(language: Language) -> Element {
    let messages = language.messages();
    let mut discovery = use_resource(|| async { T3.discover().await });
    let report = discovery.read();
    let pending = report.is_none();
    rsx! {
        aside {
            div { role: "status",
                strong { "T3 Code" }
                match report.as_ref() {
                    Some(Ok(found)) => rsx! {
                        span { " {found.version} · {language.server(found.server)}" }
                        p { "{messages.provider} · {language.readiness(found.provider)}" }
                        if found.server == Readiness::NotReady {
                            p { "{messages.start_server}" }
                        }
                        details {
                            summary { "{messages.controls}" }
                            dl {
                                for (operation, name) in CONTROLS {
                                    dt { "{name}" }
                                    dd { "{language.support(found.support(*operation))}" }
                                }
                            }
                            p { "{messages.unavailable}" }
                        }
                    },
                    Some(Err(error)) => rsx! {
                        span { " · {language.error(*error)}" }
                        p { id: "t3-setup",
                            if *error == DiscoveryError::InvalidPath {
                                "{messages.fix_path}"
                            } else {
                                "{messages.setup}"
                            }
                        }
                    },
                    None => rsx! { span { " · {messages.checking}" } },
                }
            }
            button {
                disabled: pending,
                onclick: move |_| { discovery.clear(); discovery.restart(); },
                "{messages.retry}"
            }
        }
    }
}

// CLI syntax is identical in both languages.
const CONTROLS: &[(Operation, &str)] = &[
    (Operation::Status, "status"),
    (Operation::Start, "thread start"),
    (Operation::StartAndWait, "thread start --wait"),
    (Operation::Send, "thread send"),
    (Operation::SendAndWait, "thread send --wait"),
    (Operation::Show, "thread show"),
    (Operation::List, "thread list"),
    (Operation::Configure, "thread configure"),
];
