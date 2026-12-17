use crate::messages::Language;
use axiom_engine::linked::{EnvironmentId, Inventory, LinkError, LinkedEnvironments, Target};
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

#[derive(Default)]
pub struct Targets {
    pub target: Target,
    check: Check,
}

impl Targets {
    pub fn linked() -> Self {
        Self {
            target: Target::Linked(None),
            check: Check::Idle,
        }
    }

    pub fn is_checking(&self) -> bool {
        matches!(self.check, Check::Checking)
    }

    fn select(&mut self, id: EnvironmentId) {
        if let Check::Listed(links) = &self.check
            && links.contains_key(&id)
        {
            self.target = Target::Linked(Some(id));
        }
    }

    fn refresh(&mut self) -> bool {
        if self.target == Target::Local || matches!(self.check, Check::Checking) {
            return false;
        }
        // Invalidate all old status and permission data, keeping only the ID.
        self.check = Check::Checking;
        true
    }

    fn finish(&mut self, result: Result<Inventory, LinkError>) {
        if matches!(self.check, Check::Checking) {
            self.check = match result {
                Ok(links) => Check::Listed(links),
                Err(error) => Check::Failed(error),
            };
        }
    }
}

#[component]
pub fn LinkedPanel(language: Language, mut targets: Signal<Targets>) -> Element {
    let state = targets.read();
    let Target::Linked(selected) = state.target else {
        return rsx! {};
    };
    let pending = matches!(state.check, Check::Checking);
    let labels = language.messages();
    rsx! {
        div { class: "links",
            section {
                h1 { "{labels.linked}" }
                p { "{labels.links_help}" }
                button { class: "primary", id: "check-links", disabled: pending,
                    onclick: move |_| {
                        if targets.write().refresh() {
                            spawn(async move {
                                let result = T3.links().await;
                                targets.write().finish(result);
                            });
                        }
                    },
                    "{labels.check_links}"
                }
                div { role: "status",
                    match &state.check {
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
                                    onclick: move |_| targets.write().select(id),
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
                    if let Check::Listed(links) = &state.check {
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

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_engine::linked::{Access, Link, Status};

    #[test]
    fn refresh_discards_old_permissions_without_switching_targets() {
        let first =
            EnvironmentId::try_from("11111111-1111-4111-8111-111111111111".to_owned()).unwrap();
        let other =
            EnvironmentId::try_from("22222222-2222-4222-8222-222222222222".to_owned()).unwrap();
        let available = Link {
            status: Status::Reachable,
            access: Access::ApprovalRequired,
        };
        let denied = Link {
            access: Access::ReadOnly,
            ..available
        };
        let mut state = Targets::linked();
        assert!(state.refresh());
        state.finish(Ok(Inventory::from([
            (first, available),
            (other, available),
        ])));
        assert!(state.target == Target::Linked(None));
        state.select(first);
        for result in [
            Err(LinkError::ServerOffline),
            Ok(Inventory::from([(other, available)])),
            Ok(Inventory::from([(other, available), (first, denied)])),
        ] {
            assert!(state.refresh());
            assert!(!state.refresh());
            state.select(other); // Late event from the previous list.
            assert!(matches!(state.check, Check::Checking));
            state.finish(result);
            assert!(state.target == Target::Linked(Some(first)));
            assert!(
                state
                    .target
                    .local_adapter(|| panic!("local fallback"))
                    .is_none()
            );
        }
        let Check::Listed(ref links) = state.check else {
            panic!("missing refreshed list")
        };
        assert!(!links[&first].can_suggest_handoff());
        assert!(state.refresh());
        state.finish(Ok(Inventory::from([(first, available)])));
        state.select(other); // Absent ID cannot replace the original.
        assert!(state.target == Target::Linked(Some(first)));
        assert!(
            matches!(&state.check, Check::Listed(links) if links[&first].can_suggest_handoff())
        );
    }
}
