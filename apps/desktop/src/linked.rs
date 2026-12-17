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
    generation: u64,
}

impl Targets {
    pub fn show_linked(&mut self, linked: bool) {
        self.target = if linked {
            Target::Linked(None)
        } else {
            Target::Local
        };
        self.check = Check::Idle;
    }

    fn select(&mut self, generation: u64, id: EnvironmentId) {
        if self.generation == generation
            && let Check::Listed(links) = &self.check
            && links.contains_key(&id)
        {
            self.target = Target::Linked(Some(id));
        }
    }

    fn refresh(&mut self) -> Option<u64> {
        if self.target == Target::Local || matches!(self.check, Check::Checking) {
            return None;
        }
        // Invalidate all old status and permission data, keeping only the ID.
        self.generation += 1;
        self.check = Check::Checking;
        Some(self.generation)
    }

    fn finish(&mut self, generation: u64, result: Result<Inventory, LinkError>) {
        if self.generation == generation && matches!(self.check, Check::Checking) {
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
    let generation = state.generation;
    let labels = language.messages();
    rsx! {
        div { class: "links",
            section {
                h1 { "{labels.linked}" }
                p { "{labels.links_help}" }
                button { class: "primary", id: "check-links", disabled: pending,
                    onclick: move |_| {
                        let generation = targets.write().refresh();
                        if let Some(generation) = generation {
                            spawn(async move {
                                let result = T3.links().await;
                                targets.write().finish(generation, result);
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
                                    onclick: move |_| targets.write().select(generation, id),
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
                p { id: "linked-dispatch", "{labels.linked_dispatch}" }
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
        let mut state = Targets::default();
        state.show_linked(true);
        let initial = state.refresh().unwrap();
        state.finish(
            initial,
            Ok(Inventory::from([(first, available), (other, available)])),
        );
        assert!(state.target == Target::Linked(None));
        state.select(initial, first);
        for result in [
            Err(LinkError::Discovery(
                axiom_engine::provider::DiscoveryError::Missing,
            )),
            Err(LinkError::Unsupported),
            Err(LinkError::ServerOffline),
            Err(LinkError::Discovery(
                axiom_engine::provider::DiscoveryError::Denied,
            )),
            Ok(Inventory::from([(
                first,
                Link {
                    status: Status::Unreachable,
                    ..available
                },
            )])),
            Ok(Inventory::from([(other, available)])),
            Ok(Inventory::from([(other, available), (first, denied)])),
        ] {
            let generation = state.refresh().unwrap();
            assert!(state.refresh().is_none());
            state.select(initial, other);
            assert!(matches!(state.check, Check::Checking));
            state.finish(generation, result);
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
        let generation = state.refresh().unwrap();
        state.finish(generation, Ok(Inventory::from([(first, available)])));
        state.select(generation, other); // Absent ID cannot replace the original.
        assert!(state.target == Target::Linked(Some(first)));
        assert!(
            matches!(&state.check, Check::Listed(links) if links[&first].can_suggest_handoff())
        );
    }

    #[test]
    fn late_inventory_cannot_replace_the_new_visit() {
        let mut state = Targets::default();
        state.show_linked(true);
        let old = state.refresh().unwrap();
        state.show_linked(false);
        state.finish(old, Err(LinkError::ServerOffline));
        assert!(state.target == Target::Local);
        assert!(matches!(state.check, Check::Idle));

        state.show_linked(true);
        let current = state.refresh().unwrap();
        state.finish(old, Err(LinkError::ServerOffline));
        assert!(state.target == Target::Linked(None));
        assert!(matches!(state.check, Check::Checking));
        state.finish(current, Ok(Inventory::new()));
        assert!(matches!(state.check, Check::Listed(_)));
    }
}
