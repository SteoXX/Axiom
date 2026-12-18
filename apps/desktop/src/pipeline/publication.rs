//! Saved receipts are local. Only a scoped user action can contact GitHub.
use super::open;
use crate::{canvas::spawn_for_tool, messages::Language};
use axiom_background::workflows::{Command, Reply};
use axiom_engine::{
    catalog::{self, Repository},
    delivery::{
        Target,
        publication::{Block, Effect, PullState, branch},
    },
    feature::Error,
    ids::{RepositoryId, RunId},
};
use axiom_infrastructure::publication::{Publication, Release, State};
use dioxus::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

type Key = (RunId, RepositoryId);

#[derive(Default)]
struct Activity {
    busy: BTreeSet<Key>,
    errors: BTreeMap<Key, Error>,
    versions: BTreeMap<RunId, usize>,
}

pub(super) fn provide() {
    // Own pending publication in Canvas, independent of the displayed task.
    let activity = use_signal(Activity::default);
    use_context_provider(|| activity);
}

#[derive(Clone, PartialEq, Eq)]
struct Approval {
    release: Release,
    target: Target,
    revision: Option<i64>,
}

#[derive(Default)]
struct Draft {
    slug: String,
    title: String,
    consent: Option<Approval>,
}

impl Draft {
    fn proposal(&self, release: &Release, revision: Option<i64>) -> Option<Approval> {
        if release.block.is_some() {
            return None;
        }
        let target = Target::parse(&self.slug, &release.base_branch, &self.title).ok()?;
        Some(Approval {
            release: release.clone(),
            target,
            revision,
        })
    }

    fn take(&mut self, release: &Release, revision: Option<i64>) -> Option<Approval> {
        let grant = self.consent.take()?;
        (self.proposal(release, revision).as_ref() == Some(&grant)).then_some(grant)
    }
}

enum Action {
    Publish(Box<Approval>),
    Refresh(Key, i64),
}

fn dispatch(mut activity: Signal<Activity>, action: Action) {
    let (key, expected) = match &action {
        Action::Publish(grant) => (
            (grant.release.run, grant.release.repository),
            grant.revision,
        ),
        Action::Refresh(key, revision) => (*key, Some(*revision)),
    };
    if !activity.write().busy.insert(key) {
        return;
    }
    activity.write().errors.remove(&key);
    spawn_for_tool(activity, async move {
        let run = key.0;
        let command = match action {
            Action::Publish(grant) => {
                Command::Publish(Box::new(grant.release), grant.target, expected)
            }
            Action::Refresh((run, repo), revision) => Command::Refresh(run, repo, revision),
        };
        let result = crate::lifecycle::effect(command).await;
        let mut state = activity.write();
        state.busy.remove(&key);
        if let Err(e) = result {
            state.errors.insert(key, e);
        }
        // Re-read even on failure. A lost response can leave a pending intent.
        *state.versions.entry(run).or_default() += 1;
    });
}

#[derive(Default)]
struct Row {
    saved: Option<Publication>,
    release: Option<Release>,
}

struct Snapshot {
    rows: BTreeMap<RepositoryId, Row>,
    preview_error: Option<Error>,
    stamp: (usize, usize),
}

async fn load(run: RunId, sequence: i64, stamp: (usize, usize)) -> Result<Snapshot, Error> {
    let db = open().await.map_err(|_| Error::Storage)?;
    let mut rows = BTreeMap::<RepositoryId, Row>::new();
    for publication in db.publications(run).await? {
        let repo = publication.destination.repository;
        rows.entry(repo).or_default().saved = Some(publication);
    }
    let mut preview_error = None;
    if stamp.0 != 0 {
        let Ok(Reply::Preview(result)) = crate::lifecycle::submit(Command::Preview(run)).await
        else {
            return Err(Error::Uncertain);
        };
        match result {
            Err(e) => preview_error = Some(e),
            Ok(releases)
                if releases
                    .iter()
                    .any(|r| r.run != run || r.sequence != sequence) =>
            {
                preview_error = Some(Error::Stale)
            }
            Ok(releases) => {
                for release in releases {
                    let repo = release.repository;
                    rows.entry(repo).or_default().release = Some(release);
                }
            }
        }
    }
    Ok(Snapshot {
        rows,
        preview_error,
        stamp,
    })
}

fn name(repositories: &[Repository], id: RepositoryId) -> Option<String> {
    let registration = &repositories.iter().find(|r| r.id == id)?.registration;
    let catalog::Target::Local(path) = &registration.target else {
        return None;
    };
    Some(path.file_name()?.to_string_lossy().into_owned())
}

#[component]
pub(super) fn Panel(
    run: RunId,
    sequence: i64,
    finished: bool,
    language: Language,
    registrations: Vec<Repository>,
    disabled: bool,
) -> Element {
    let l = language.publication();
    let activity = use_context::<Signal<Activity>>();
    let version = use_memo(move || {
        activity
            .read()
            .versions
            .get(&run)
            .copied()
            .unwrap_or_default()
    });
    let mut preview = use_signal(|| 0usize);
    // Only invalidate a preview when the publication journal actually
    // changes. The engine's own Preview command also advances its cursor.
    let rows = use_resource(move || async move {
        crate::lifecycle::epoch();
        open().await.ok()?.publications(run).await.ok()
    });
    let recorded = use_memo(move || rows.read().clone());
    let snapshot = use_resource(move || {
        let _ = recorded.read();
        load(run, sequence, (preview(), version()))
    });
    let data = snapshot.read();
    let busy = activity.read().busy.iter().any(|(id, _)| *id == run);
    let loading = data.as_ref().is_some_and(|result| {
        result
            .as_ref()
            .is_ok_and(|s| s.stamp != (preview(), version()))
    });
    let disabled = disabled || loading;
    if !finished && !matches!(data.as_ref(),Some(Ok(s)) if !s.rows.is_empty()) {
        return rsx! {};
    }
    rsx! {
        section { id:"github-delivery", class:"review-panel publication", aria_label:l.title,
            div {class:"review-heading",
                strong {"{l.title}"}
                span {"{l.sequence} · {sequence}"}
                if finished {
                    button {id:"preview-delivery",disabled:disabled||busy,onclick:move |_|preview+=1,"{l.preview}"}
                }
            }
            small {"{l.help}"}
            match data.as_ref(){
                Some(Err(e))=>rsx!{p{role:"alert",class:"notice","{language.publication_error(*e)}"}},
                Some(Ok(s))=>rsx!{
                    if loading {span {role:"status","{language.catalog().loading}"}}
                    if let Some(e)=s.preview_error {p{role:"alert",class:"notice","{language.publication_error(e)}"}}
                    for (&repo,row) in &s.rows {
                        {{
                            let key=(run,repo);
                            let error=activity.read().errors.get(&key).copied();
                            let working=activity.read().busy.contains(&key);
                            let revision=row.saved.as_ref().map(|p|p.revision);
                            let stale=row.saved.as_ref().is_some_and(|p|p.sequence!=sequence || row.release.as_ref().is_some_and(|r|r.head!=p.destination.head || r.base!=p.destination.base));
                            rsx!{
                                article {class:"review-row publication-repo",key:"{repo}", "data-repository":"{repo}",
                                    div {class:"review-heading",
                                        if let Some(name)=name(&registrations,repo) {strong {"{name}"}}
                                        code {"{repo}"}
                                        if working {span {role:"status","{l.working}"}}
                                    }
                                    if let Some(error)=error {p{role:"alert",class:"notice","{language.publication_error(error)}"}}
                                    if let Some(saved)=&row.saved {
                                        Receipt {language, saved:saved.clone(),stale,disabled:disabled||working}
                                    }
                                    if let Some(release)=&row.release {
                                        for form in [(repo,revision,s.stamp.0)]{
                                            Candidate {key:"{form:?}",language,release:release.clone(),saved:row.saved.clone(),disabled:disabled||working}
                                        }
                                    }
                                }
                            }
                        }}
                    }
                },
                None=>rsx!{span{role:"status","{language.catalog().loading}"}},
            }
        }
    }
}

#[component]
fn Receipt(language: Language, saved: Publication, stale: bool, disabled: bool) -> Element {
    let l = language.publication();
    let activity = use_context::<Signal<Activity>>();
    let d = &saved.destination;
    let key = (d.run, d.repository);
    let revision = saved.revision;
    let slug = d.target.repository();
    let pr = saved
        .pr
        .or_else(|| saved.remote.as_ref()?.pull.as_ref().map(|p| p.number));
    rsx! {
        div {class:"publication-receipt",
            div {class:"review-heading",
                strong { "{l.recorded} · {saved.sequence}" }
                if stale {span {class:"notice","{language.inspection().previous}"}}
                span {role:"status","{language.publication_state(saved.state)}"}
            }
            p { if saved.authorized {"{l.authorized}"} else {"{l.denied}"} " · {slug} · {d.target.title()}" }
            code { "{d.branch()} → {d.target.base()} · {d.base}" }
            code { "SHA · {d.head}" }
            if let Some(remote)=&saved.remote {
                if let Some(branch)=&remote.branch {code {"{l.remote} · {branch}"}}
                if let Some(pull)=&remote.pull {code {"PR #{pull.number} · {language.pull_state(pull.state)} · {pull.head}"}}
            }
            div {class:"plan-actions",
                if let Some(remote)=&saved.remote {strong {"{language.ci(remote.ci)}"}}
                if let Some(number)=pr {
                    a {href:"https://github.com/{slug}/pull/{number}",target:"_blank",rel:"noreferrer noopener","{slug} · PR #{number} ↗"}
                }
                button {class:"publication-refresh",disabled,onclick:move |_|dispatch(activity,Action::Refresh(key,revision)),"{l.refresh}"}
            }
            if saved.pending(){p {class:"notice","{l.pending}"}}
        }
    }
}

#[component]
fn Candidate(
    language: Language,
    release: Release,
    saved: Option<Publication>,
    disabled: bool,
) -> Element {
    let activity = use_context::<Signal<Activity>>();
    let l = language.publication();
    let fields = language.delivery_messages();
    let previous = saved.as_ref().filter(|p| p.authorized);
    let locked = previous.is_some();
    let revision = saved.as_ref().map(|p| p.revision);
    let mut draft = use_signal(|| match previous {
        Some(p) => Draft {
            slug: p.destination.target.repository().into(),
            title: p.destination.target.title().into(),
            consent: None,
        },
        None => Draft::default(),
    });
    let terminal = saved.as_ref().is_some_and(|p| {
        p.pending()
            || matches!(
                p.state,
                State::Merged | State::Observed(Effect::Merge) | State::Blocked(Block::Closed)
            )
            || p.remote
                .as_ref()
                .and_then(|r| r.pull.as_ref())
                .is_some_and(|pr| matches!(pr.state, PullState::Closed | PullState::Merged))
    });
    let proposal = draft.read().proposal(&release, revision);
    let ready = proposal.is_some() && draft.read().consent == proposal;
    let branch_name = branch(release.run, release.repository);
    let show_error =
        proposal.is_none() && !draft.read().slug.is_empty() && !draft.read().title.is_empty();
    rsx! {
        div{class:"publication-candidate",
            div {class:"review-heading",
                strong {"{l.candidate} · {release.sequence}"}
                span {if release.review_required {"{l.required}"} else {"{l.optional}"}}
            }
            code {"{fields.base} · {release.base_branch} · {release.base}"}
            code {"{fields.head_branch} · {branch_name}"}
            code {"{fields.head_commit} · {release.head}"}
            if let Some(reason)=release.block {
                p {role:"status",class:"notice","{language.delivery_block(reason)}"}
            } else if !terminal {
                if !locked {
                    div {class:"publication-fields",
                        label { "{fields.repository}"
                            input {class:"publication-slug",r#type:"text",disabled,value:draft.read().slug.clone(),oninput:move |e|{
                                let mut form=draft.write(); form.consent=None; form.slug=e.value();
                            }}
                        }
                        label { "{fields.title}"
                            input {class:"publication-title",r#type:"text",disabled,value:draft.read().title.clone(),oninput:move |e|{
                                let mut form=draft.write(); form.consent=None; form.title=e.value();
                            }}
                        }
                    }
                }
                if show_error {small {role:"alert",class:"notice","{l.invalid}"}}
                label {class:"plan-check",
                    input {class:"publication-approval",r#type:"checkbox",disabled:disabled||proposal.is_none(),checked:ready,
                        onchange:move|e|draft.write().consent=if e.checked(){proposal.clone()}else{None}}
                    span {"{l.authorization} " if release.auto_merge {b {"{l.automatic}"}} else {b {"{l.manual}"}}}
                }
                div {class:"plan-actions",
                    button {class:"primary publication-publish",disabled:disabled||!ready,onclick:move |_|{
                        if let Some(grant)=draft.write().take(&release,revision){
                            dispatch(activity,Action::Publish(Box::new(grant)));
                        }
                    },"{l.publish}"}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release() -> Release {
        Release {
            run: RunId::new(),
            repository: RepositoryId::new(),
            sequence: 8,
            base: "a".repeat(40).try_into().unwrap(),
            head: "b".repeat(40).try_into().unwrap(),
            base_branch: "main".into(),
            review_required: true,
            auto_merge: false,
            block: None,
        }
    }

    fn authorized(r: &Release) -> Draft {
        let mut d = Draft {
            slug: "org/project".into(),
            title: "Local feature".into(),
            consent: None,
        };
        d.consent = d.proposal(r, Some(3));
        d
    }

    #[test]
    fn exact_consent_is_single_use_and_never_extends_to_a_different_destination_or_merge() {
        let r = release();
        let mut d = authorized(&r);
        assert!(d.take(&r, Some(3)).is_some());
        assert!(d.take(&r, Some(3)).is_none());
        for changed in [
            Release {
                run: RunId::new(),
                ..r.clone()
            },
            Release {
                repository: RepositoryId::new(),
                ..r.clone()
            },
            Release {
                sequence: r.sequence + 1,
                ..r.clone()
            },
            Release {
                head: "c".repeat(40).try_into().unwrap(),
                ..r.clone()
            },
            Release {
                base_branch: "other".into(),
                ..r.clone()
            },
            Release {
                auto_merge: true,
                ..r.clone()
            },
            Release {
                block: Some(Block::Checks),
                ..r.clone()
            },
        ] {
            assert!(authorized(&r).take(&changed, Some(3)).is_none());
        }
        let mut d = authorized(&r);
        d.slug = "org/other".into();
        assert!(d.take(&r, Some(3)).is_none());
        assert!(authorized(&r).take(&r, Some(4)).is_none());
    }

    #[test]
    fn a_blocker_or_invalid_github_name_does_not_offer_consent() {
        let mut r = release();
        let mut d = authorized(&r);
        r.block = Some(Block::Review);
        assert!(d.proposal(&r, None).is_none());
        r.block = None;
        d.slug = "not a slug".into();
        assert!(d.proposal(&r, None).is_none());
    }
}
