use super::*;
use crate::catalog::{Status, location};
use axiom_engine::{catalog::Target, ids::RepositoryId};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RequestDraft {
    pub brief: String,
    pub criteria: String,
    pub conventions: String,
    pub repositories: Vec<RepositoryId>,
    pub planning: crate::planning::Options,
}

impl RequestDraft {
    pub(super) fn retain_unchanged(&mut self, previous: &[Repository], current: &[Repository]) {
        self.planning.retain_unchanged(current);
        self.repositories.retain(|id| {
            previous
                .iter()
                .any(|repo| repo.id == *id && current.contains(repo))
        });
    }

    fn include(&mut self, id: RepositoryId, included: bool) {
        self.repositories.retain(|entry| *entry != id);
        if included {
            self.repositories.push(id);
        }
    }
}

fn repository_label(target: &Target, repositories: &[Repository]) -> String {
    if let Target::Local(path) = target
        && let Some(name) = path.file_name()
        && !repositories.iter().any(|other| {
            matches!(&other.registration.target, Target::Local(p) if p != path && p.file_name() == Some(name))
        })
    {
        return name.to_string_lossy().into_owned();
    }
    location(target)
}

#[component]
pub(super) fn NewRequest(
    project: Project,
    mut draft: Signal<RequestDraft>,
    language: Language,
    discovery: Report,
    navigate: EventHandler<WorkspaceView>,
    review: EventHandler<RunId>,
) -> Element {
    let copy = language.workspace();
    let id = project.id;
    let settings = use_resource(move || async move {
        journal()
            .await?
            .settings(id)
            .await?
            .effective()
            .map_err(Error::Invalid)
    });
    let text = draft.read();
    let locked = use_context::<crate::planning::Busy>().0();
    let archived = project.archived || locked;
    rsx! {
        section { class: "workspace", "data-draft": "{id}",
            div { class: "workspace-title",
                div { h1 { "{language.view(WorkspaceView::Request)}" } p { "{project.name}" } }
                small { "{copy.draft}" }
            }
            div { class: "request-grid",
                div { class: "request-editor",
                    label { r#for: "request-brief", "{copy.brief}" }
                    textarea { rows: 7, id: "request-brief", disabled: archived, initial_value: "{text.brief}",
                        oninput: move |e| draft.write().brief = e.value()
                    }
                    label { r#for: "request-criteria", "{copy.criteria}" }
                    textarea { rows: 4, id: "request-criteria", disabled: archived, placeholder: "{copy.criteria_hint}",
                        initial_value: "{text.criteria}", oninput: move |e| draft.write().criteria = e.value()
                    }
                    label { r#for: "request-conventions", "{copy.conventions}" }
                    textarea { rows: 3, id: "request-conventions", disabled: archived, initial_value: "{text.conventions}",
                        oninput: move |e| draft.write().conventions = e.value()
                    }
                }
                div {
                    h2 { "{copy.settings}" }
                    div { class: "workspace-block request-scope",
                        match settings.read().as_ref() {
                            Some(Ok(settings)) => rsx! {
                                dl {
                                    dt { "{language.history().autonomy}" }
                                    dd {button { class:"text-link", onclick:move |_|navigate.call(WorkspaceView::Settings),
                                        "{language.autonomy(settings.autonomy.value)} →"
                                    }}
                                    dt { "{language.history().policy}" }
                                    dd { "{settings.revision}" }
                                }
                            },
                            Some(Err(error)) => rsx! { p { class: "notice", "{language.history_error(*error)}" } },
                            None => rsx! { small { "{language.catalog().loading}" } },
                        }
                        if let Some(Ok(settings)) = settings.read().as_ref() && settings.profiles.is_some() {
                            if let Some(policy)=settings.routing.as_deref() {
                                style {{crate::routing::STYLES}}
                                details {class:"route-history",id:"request-routing",
                                    summary {{language.translated("Model routing","Instradamento dei modelli")}" · {language.routing_mode(policy.mode)}"}
                                    for slot in axiom_engine::profiles::Slot::ALL {
                                        if let Some(decision)=settings.routing_preview(slot,(slot==axiom_engine::profiles::Slot::Planner).then_some(text.planning.model),false){
                                            details {class:"route-log",key:"{slot:?}",
                                                summary {strong {"{language.slot(slot)}"} if let Some(m)=decision.chosen {small {"{language.model(m)}"}}else{small {class:"notice",{language.translated("Blocked","Bloccato")}}}}
                                                crate::routing::Explanation { language, decision:decision.dated(&settings.routing_history,std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().map(|time|time.as_secs())) }
                                            }
                                        }
                                    }
                                }
                            }
                            crate::agents::Restrictions { language, settings:settings.clone(), planning:Some(text.planning.model) }
                            button {class:"text-link", onclick:move |_|navigate.call(WorkspaceView::Agents), "{language.view(WorkspaceView::Agents)} →"}
                        }
                        strong { "{copy.destinations} · {text.repositories.len()}" }
                        if project.repositories.is_empty() { p { "{copy.no_repos}" } }
                        for repo in &project.repositories {
                            {{
                                let id = repo.id;
                                let reg = &repo.registration;
                                rsx! {
                                    label { key: "{id}", class: "request-repo",
                                        input { r#type: "checkbox", checked: text.repositories.contains(&id), disabled: archived,
                                            onchange: move |e| draft.write().include(id, e.checked()) }
                                        span {
                                            strong { title: "{location(&reg.target)}", "{repository_label(&reg.target, &project.repositories)}" }
                                            if matches!(reg.target, Target::T3(_)) {
                                                small { "{copy.linked} · {language.catalog().reference_only}" }
                                            } else {
                                                Status { language, target: reg.target.clone() }
                                            }
                                            small { "{language.catalog().base} · {reg.base}" }
                                        }
                                    }
                                }
                            }}
                        }
                        if project.archived { p { class: "notice", "{language.catalog().archived}" } }
                        if !ready(discovery) { p { class: "notice", "{copy.offline}" } }
                        if let Some(Ok(settings))=settings.read().as_ref() {
                            crate::planning::Generate {project:project.clone(),draft,language,discovery,settings:settings.clone(),review}
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_engine::catalog::Registration;

    #[test]
    fn short_local_labels_keep_duplicate_names_and_linked_references_unambiguous() {
        let local = |path: &str| Repository {
            id: RepositoryId::new(),
            registration: Registration {
                target: Target::Local(path.into()),
                base: "main".into(),
                checks: vec!["cargo test".into()],
            },
        };
        let repos = [local("a/api"), local("b/api"), local("c/web")];
        for repo in &repos[..2] {
            assert_eq!(
                repository_label(&repo.registration.target, &repos),
                location(&repo.registration.target)
            );
        }
        assert_eq!(
            repository_label(&repos[2].registration.target, &repos),
            "web"
        );
        assert_eq!(
            repository_label(&Target::T3("link/web".into()), &repos),
            "link/web"
        );
    }

    #[test]
    fn changed_and_detached_registrations_need_fresh_selection() {
        let repo = |name: &str| Repository {
            id: RepositoryId::new(),
            registration: Registration {
                target: Target::T3(name.into()),
                base: "main".into(),
                checks: vec!["cargo test".into()],
            },
        };
        let previous = [repo("Docs"), repo("Web"), repo("API"), repo("Mobile")];
        let mut current = previous[..3].to_vec();
        current[1].registration.target = Target::T3("Replacement".into());
        current[2].registration.base = "release".into();
        current.push(repo("Mobile"));
        let mut draft = RequestDraft {
            brief: "Review".into(),
            repositories: previous.iter().map(|repo| repo.id).collect(),
            ..Default::default()
        };
        draft.retain_unchanged(&previous, &current);
        assert_eq!(draft.brief, "Review");
        assert_eq!(draft.repositories, [previous[0].id]);
    }
}
