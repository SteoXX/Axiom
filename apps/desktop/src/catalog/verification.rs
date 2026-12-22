use super::State;
use crate::messages::Language;
use axiom_engine::{
    catalog::Error,
    checks::{Availability, CheckId, Definition, Kind, Profile},
};
use dioxus::prelude::*;
use std::{
    collections::BTreeSet,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

const OPERATOR: &str = "operator";

#[derive(Default)]
enum Scan {
    #[default]
    Idle,
    Running {
        _ticket: ScanTicket,
    },
    Finished,
    Failed,
}

struct ScanTicket(Arc<AtomicBool>);

impl Drop for ScanTicket {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[derive(Default, Eq, PartialEq)]
enum Consent {
    #[default]
    Retained,
    Needed,
    Granted,
}

#[derive(Default)]
pub(super) struct Editor {
    profile: Option<Profile>,
    source: String,
    consent: Consent,
    scan: Scan,
    scan_revision: u64,
    review_revision: u64,
    undiscovered: BTreeSet<CheckId>,
}

impl Editor {
    pub(super) fn restore(profile: Option<Profile>, path: &str) -> Self {
        Self {
            profile,
            source: path.into(),
            ..Self::default()
        }
    }

    pub(super) fn has_profile(&self) -> bool {
        self.profile.is_some()
    }

    pub(super) fn invalidate_scan(&mut self) {
        self.review_revision += 1;
        self.scan = Scan::Idle;
    }

    pub(super) fn scanning(&self) -> bool {
        matches!(self.scan, Scan::Running { .. })
    }

    fn wrong_source(&self, path: &str) -> bool {
        self.profile.is_some() && self.source != path
    }

    fn needs_consent(&self) -> bool {
        self.consent == Consent::Needed
    }

    pub(super) fn can_save(&self, path: &str) -> bool {
        !self.scanning()
            && !self.wrong_source(path)
            && !self.needs_consent()
            && self.profile.as_ref().is_none_or(Profile::valid)
    }

    pub(super) fn save(&self, path: &str) -> Result<Option<Profile>, Error> {
        if !self.can_save(path) {
            return Err(Error::Checks);
        }
        Ok(self.profile.clone())
    }

    fn replace(&mut self, path: String, mut profile: Profile, legacy: &str) {
        // Preserve choices for unchanged proposals. Custom definitions remain
        // editable, and every rescan requires review of the complete profile.
        let mut undiscovered = BTreeSet::new();
        if let Some(previous) = &self.profile {
            for old in &previous.checks {
                if let Some(current) = profile.checks.iter_mut().find(|c| c.id == old.id) {
                    if old.origin == OPERATOR {
                        current.clone_from(old);
                    } else if current.command == old.command && current.cwd == old.cwd {
                        current.approved = old.approved;
                        current.required = old.required;
                        current.name.clone_from(&old.name);
                        current.timeout_secs = old.timeout_secs;
                        current.paths.clone_from(&old.paths);
                        current.kind = old.kind;
                    }
                } else if old.origin == OPERATOR {
                    profile.checks.push(old.clone());
                } else if old.approved || self.undiscovered.contains(&old.id) {
                    undiscovered.insert(old.id.clone());
                    profile.checks.push(Definition {
                        approved: false,
                        required: false,
                        availability: Availability::Suggested,
                        ..old.clone()
                    });
                }
            }
        } else {
            // Moving from the earlier command editor must carry existing
            // checks forward for review. They keep their relative order.
            for command in legacy.lines().rev().filter(|line| !line.trim().is_empty()) {
                let mut check = custom(&profile);
                check.name = command.into();
                check.command = command.into();
                check.approved = true;
                check.required = true;
                profile.checks.insert(0, check);
            }
            if legacy.trim().is_empty() {
                recommend(&mut profile);
            }
        }
        profile.distinguish_directories();
        self.undiscovered = undiscovered;
        self.scan_revision += 1;
        self.review_revision += 1;
        self.profile = Some(profile);
        self.source = path;
        self.consent = Consent::Needed;
        self.scan = Scan::Finished;
    }

    fn edit(&mut self, change: impl FnOnce(&mut Profile)) {
        if let Some(profile) = &mut self.profile {
            change(profile);
            profile.distinguish_directories();
            self.review_revision += 1;
            self.consent = Consent::Needed;
        }
    }

    fn consent(&mut self, expected: u64, path: &str, checked: bool) {
        if self.review_revision == expected
            && !self.wrong_source(path)
            && !self.scanning()
            && self.consent != Consent::Retained
            && self.profile.as_ref().is_some_and(Profile::valid)
        {
            self.consent = if checked {
                Consent::Granted
            } else {
                Consent::Needed
            };
        }
    }
}

fn custom(profile: &Profile) -> Definition {
    let next = (1..)
        .find(|n| {
            let id = CheckId(format!("custom-{n}"));
            !profile.checks.iter().any(|c| c.id == id)
        })
        .unwrap();
    Definition {
        id: CheckId(format!("custom-{next}")),
        name: String::new(),
        origin: OPERATOR.into(),
        command: String::new(),
        cwd: ".".into(),
        paths: Vec::new(),
        prerequisites: Vec::new(),
        platforms: Vec::new(),
        kind: Kind::Custom,
        dependencies: Vec::new(),
        timeout_secs: 300,
        approved: false,
        required: false,
        availability: Availability::Suggested,
    }
}

fn recommend(profile: &mut Profile) {
    use axiom_engine::implementation::TestCommand;

    let invocation = |check: &Definition| {
        let parsed = TestCommand::parse(&check.command).ok()?;
        Some((check.cwd.clone(), parsed.program, parsed.args))
    };
    let mut invocations: BTreeSet<_> = profile
        .checks
        .iter()
        .filter(|check| check.approved)
        .filter_map(invocation)
        .collect();
    let mut commands: BTreeSet<_> = profile.commands().into_iter().collect();
    let mut preceding = BTreeSet::new();
    for check in &mut profile.checks {
        if commands.len() < 32
            && matches!(check.availability, Availability::Available)
            && check.compatible()
            && check.dependencies.iter().all(|id| preceding.contains(id))
            && !commands.contains(&check.command)
            && invocation(check).is_some_and(|command| invocations.insert(command))
        {
            commands.insert(check.command.clone());
            check.required = true;
            check.approved = true;
        }
        if check.approved {
            preceding.insert(check.id.clone());
        }
    }
}

fn scan(mut state: Signal<State>) {
    let (generation, path, ticket) = {
        let mut view = state.write();
        if view.draft.linked
            || view.draft.verification.scanning()
            || !Path::new(&view.draft.location).is_absolute()
        {
            return;
        }
        let ticket = Arc::new(AtomicBool::new(false));
        view.draft.verification.scan = Scan::Running {
            _ticket: ScanTicket(ticket.clone()),
        };
        (view.generation, view.draft.location.clone(), ticket)
    };
    spawn(async move {
        let location = path.clone();
        let cancel = ticket.clone();
        let proposal = tokio::task::spawn_blocking(move || {
            let root = Path::new(&location);
            // Require a top-level checkout marker without running Git or
            // reading metadata through a Git directory supplied by the repo.
            let marker = root.join(".git").symlink_metadata().ok()?;
            if !marker.is_dir() && !marker.is_file() {
                return None;
            }
            axiom_infrastructure::discovery::scan(root, &cancel).ok()
        })
        .await
        .ok()
        .flatten();
        if ticket.load(Ordering::Relaxed) {
            return;
        }
        let mut view = state.write();
        if view.generation != generation || view.draft.linked || view.draft.location != path {
            return;
        }
        let draft = &mut view.draft;
        if let Some(proposal) = proposal {
            draft.verification.replace(path, proposal, &draft.checks);
        } else {
            draft.verification.scan = Scan::Failed;
        }
    });
}

pub(super) fn discover_on_blur(state: Signal<State>) {
    let view = state.peek();
    let draft = &view.draft;
    let should_scan = draft.repository.is_none()
        && !draft.linked
        && matches!(draft.verification.scan, Scan::Idle)
        && draft.verification.profile.is_none();
    drop(view);
    if should_scan {
        scan(state);
    }
}

#[component]
pub(super) fn VerificationEditor(
    language: Language,
    mut state: Signal<State>,
    disabled: bool,
) -> Element {
    let view = state.read();
    let generation = view.generation;
    use_drop(move || {
        if let Ok(mut view) = state.try_write()
            && view.generation == generation
            && view.draft.verification.scanning()
        {
            view.draft.verification.invalidate_scan();
        }
    });
    let draft = &view.draft;
    let editor = &draft.verification;
    let messages = language.verification_profile();
    let review_revision = editor.review_revision;
    let wrong_source = editor.wrong_source(&draft.location);
    let editing_disabled = disabled || wrong_source || editor.scanning();
    let can_scan = !disabled && !editor.scanning() && Path::new(&draft.location).is_absolute();
    rsx! {
        style {{include_str!("verification.css")}}
        section { class: "verification-profile", aria_label: messages.title,
            h3 { {messages.title} }
            p { {messages.hint} }
            div { class: "verification-actions",
                button { id: "verification-discover", disabled: !can_scan, onclick: move |_| scan(state),
                    if editor.profile.is_some() { {messages.rescan} } else { {messages.discover} }
                }
                if editor.scanning() {
                    button { onclick: move |_| state.write().draft.verification.invalidate_scan(), {language.catalog().cancel} }
                }
            }
            if editor.scanning() {
                p { role: "status", {messages.scanning} }
            }
            if matches!(editor.scan, Scan::Failed) {
                p { role: "alert", class: "notice", {messages.scan_failed} }
            }
            if wrong_source {
                p { role: "status", class: "notice", {messages.wrong_source} }
            }
            if let Some(profile) = &editor.profile {
                {inventory(language, profile)}
                if !editor.undiscovered.is_empty() { p { class: "notice", {messages.undiscovered} } }
                p { role: "status", "data-selected-checks": profile.commands().len(),
                    {messages.selected} " · {profile.commands().len()} / {profile.checks.len()}"
                }
                button { id: "verification-recommend", disabled: editing_disabled || profile.checks.is_empty(),
                    onclick: move |_| state.write().draft.verification.edit(recommend),
                    {messages.recommend}
                }
                if profile.checks.is_empty() {
                    p { class: "notice", {messages.no_checks} }
                }
                div { class: "verification-checks",
                    for check in &profile.checks {
                        CheckRow { key: "{editor.scan_revision}-{check.id.0}", language, state, check: check.clone(), disabled: editing_disabled,
                            dependencies: check.dependencies.iter().map(|id| {
                                profile.checks.iter().find(|c| c.id == *id)
                                    .map_or(id.0.as_str(), |c| language.profile_check_name(c))
                            }).collect::<Vec<_>>().join(", ")
                        }
                    }
                }
                details { class: "verification-custom",
                    summary { {messages.custom} }
                    button { disabled: editing_disabled,
                        onclick: move |_| state.write().draft.verification.edit(|profile| profile.checks.push(custom(profile))),
                        {messages.add}
                    }
                }
                if profile.incomplete {
                    p { class: "notice", role: "alert", {language.translated(
                        "Some files could not be inspected safely. Resolve the listed limits or unavailable inputs and scan again.",
                        "Non è stato possibile esaminare tutti i file in sicurezza. Risolvi i limiti o gli input mancanti indicati e ripeti l’analisi."
                    )} }
                } else if !profile.commands().is_empty() && !profile.valid() {
                    p { class: "notice", role: "status", {messages.invalid} }
                }
                if editor.consent != Consent::Retained {
                    label { class: "catalog-option verification-approve",
                        input { id: "verification-consent", r#type: "checkbox",
                            disabled: editing_disabled || !profile.valid(),
                            checked: editor.consent == Consent::Granted,
                            onchange: move |event| {
                                let mut view = state.write();
                                if !view.busy && !view.needs_refresh() && view.generation == generation {
                                    let draft = &mut view.draft;
                                    draft.verification.consent(review_revision, &draft.location, event.checked());
                                }
                            }
                        }
                        {messages.approve}
                    }
                } else {
                    p { {messages.saved} }
                }
            }
        }
    }
}

fn inventory(language: Language, profile: &Profile) -> Element {
    let messages = language.verification_profile();
    let technologies = profile
        .technologies
        .iter()
        .map(|name| match name.as_str() {
            "Cargo workspace" => language.translated("Cargo workspace", "Area di lavoro Cargo"),
            "Rust desktop" => language.translated("Rust desktop", "App desktop Rust"),
            ".NET desktop" => language.translated(".NET desktop", "App desktop .NET"),
            other => other,
        })
        .collect::<Vec<_>>()
        .join(" · ");
    rsx! {
        div { class: "verification-inventory",
            strong {
                if technologies.is_empty() { {messages.unknown} } else { "{technologies}" }
            }
            if !profile.components.is_empty() || !profile.signals.is_empty() {
                details {
                    summary { {messages.components} " · {profile.components.len()}" }
                    ul {
                        for (root, dependencies) in &profile.components {
                            li { code { "{root}" }
                                if !dependencies.is_empty() { small { " → " {dependencies.join(", ")} } }
                            }
                        }
                        for signal in &profile.signals { li { {language.discovery_detail(signal).into_owned()} } }
                    }
                }
            }
            if !profile.partial.is_empty() {
                details { class: "notice",
                    summary { {messages.partial} " · {profile.partial.len()}" }
                    ul { for reason in &profile.partial { li { {language.discovery_detail(reason).into_owned()} } } }
                }
            }
        }
    }
}

fn update_check(mut state: Signal<State>, id: &CheckId, change: impl FnOnce(&mut Definition)) {
    state.write().draft.verification.edit(|profile| {
        if let Some(check) = profile.checks.iter_mut().find(|c| c.id == *id) {
            change(check);
        }
    });
}

#[component]
fn CheckRow(
    language: Language,
    state: Signal<State>,
    check: Definition,
    disabled: bool,
    dependencies: String,
) -> Element {
    let messages = language.verification_profile();
    let title = language.profile_check_name(&check);
    let title = if title.is_empty() {
        messages.unnamed
    } else {
        title
    };
    let origin = if check.origin == OPERATOR {
        messages.custom
    } else {
        &check.origin
    };
    let summary = match &check.availability {
        Availability::Available => messages.available,
        Availability::Suggested => messages.suggested,
        Availability::Missing(_) => messages.missing,
    };
    let id = check.id.clone();
    let open = use_hook(|| check.command.is_empty());
    let remove = id.clone();
    let required = if check.required {
        messages.required
    } else {
        messages.optional
    };
    rsx! {
        article { class: "verification-check",
            label { class: "catalog-option",
                input { r#type: "checkbox", checked: check.approved, disabled,
                    onchange: move |event| update_check(state, &id, |c| {
                        c.approved = event.checked();
                        c.required = c.approved;
                    })
                }
                strong { "{title}" }
            }
            if !check.command.is_empty() { code { class: "verification-command", "{check.command}" } }
            small { {language.check_kind(check.kind)} " · {summary} · {required}" }
            small { {messages.cwd} " " code { "{check.cwd}" } " · {check.timeout_secs} s" }
            if !check.prerequisites.is_empty() {
                small { {messages.prerequisites} " " {check.prerequisites.iter().map(|value| language.profile_prerequisite(value)).collect::<Vec<_>>().join(", ")} }
            }
            if let Availability::Missing(tools) = &check.availability {
                small { class: "notice", {messages.missing} " " {tools.iter().map(|value| language.profile_prerequisite(value)).collect::<Vec<_>>().join(", ")} }
            }
            if !check.platforms.is_empty() {
                small { {messages.platforms} " " {check.platforms.join(", ")} }
            }
            details { open,
                summary { {messages.advanced} }
                small { {messages.origin} " " code { "{origin}" } }
                if !check.paths.is_empty() {
                    small { {messages.scope} " " {check.paths.join(", ")} }
                }
                if !check.dependencies.is_empty() {
                    small { {messages.dependencies} " "
                        "{dependencies}"
                    }
                }
                CheckFields { language, state, check: check.clone(), disabled }
                if check.origin == OPERATOR {
                    button { disabled,
                        onclick: move |_| {
                            let mut state = state;
                            state.write().draft.verification.edit(|profile| profile.checks.retain(|c| c.id != remove));
                        },
                        {messages.remove}
                    }
                }
            }
        }
    }
}

#[component]
fn CheckFields(
    language: Language,
    state: Signal<State>,
    check: Definition,
    disabled: bool,
) -> Element {
    let messages = language.verification_profile();
    let name = check.id.clone();
    let command = name.clone();
    let cwd = name.clone();
    let timeout = name.clone();
    let required = name.clone();
    let paths = name.clone();
    let kind = name.clone();
    const KINDS: [Kind; 11] = [
        Kind::Formatting,
        Kind::Lint,
        Kind::StaticAnalysis,
        Kind::Compilation,
        Kind::Unit,
        Kind::Integration,
        Kind::Functional,
        Kind::Ui,
        Kind::NativeSmoke,
        Kind::Documentation,
        Kind::Custom,
    ];
    let paths_value = check.paths.join("\n");
    rsx! {
        div { class: "verification-fields",
            label { {messages.name}
                input { disabled, initial_value: "{check.name}",
                    oninput: move |event| update_check(state, &name, |c| c.name = event.value())
                }
            }
            label { {messages.command}
                input { disabled, initial_value: "{check.command}", spellcheck: false,
                    oninput: move |event| update_check(state, &command, |c| {
                        c.command = event.value();
                        c.availability = Availability::Suggested;
                        c.origin = OPERATOR.into();
                    })
                }
            }
            label { {messages.cwd}
                input { disabled, initial_value: "{check.cwd}", spellcheck: false,
                    oninput: move |event| update_check(state, &cwd, |c| {
                        c.cwd = event.value();
                        c.availability = Availability::Suggested;
                        c.origin = OPERATOR.into();
                    })
                }
            }
            label { {messages.kind}
                select { disabled,
                    onchange: move |event| {
                        if let Some(selected) = event.value().parse::<usize>().ok().and_then(|i| KINDS.get(i)) {
                            update_check(state, &kind, |c| c.kind = *selected);
                        }
                    },
                    for (index, kind) in KINDS.into_iter().enumerate() {
                        option { value: "{index}", selected: check.kind == kind, {language.check_kind(kind)} }
                    }
                }
            }
            label { {messages.path_list}
                textarea { disabled, rows: 2, initial_value: "{paths_value}", spellcheck: false,
                    oninput: move |event| update_check(state, &paths, |c| {
                        c.paths = event.value().lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_owned).collect();
                    })
                }
            }
            label { {messages.timeout}
                input { r#type: "number", min: "1", max: "300", disabled, initial_value: "{check.timeout_secs}",
                    oninput: move |event| update_check(state, &timeout, |c| c.timeout_secs = event.value().parse().unwrap_or(0))
                }
            }
            label { class: "catalog-option",
                input { r#type: "checkbox", checked: check.required, disabled: disabled || !check.approved,
                    onchange: move |event| update_check(state, &required, |c| c.required = event.checked())
                }
                {messages.required}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_engine::{catalog::Change, clarification::ProjectId};

    const ROOT: &str = "/fixture";

    fn proposed() -> Profile {
        let mut profile = Profile::default();
        for (name, command, availability) in [
            ("Build", "cargo build", Availability::Available),
            ("Tests", "cargo test", Availability::Available),
            (
                "Node",
                "node --check ui.mjs",
                Availability::Missing(vec!["node".into()]),
            ),
        ] {
            let check = Definition {
                name: name.into(),
                command: command.into(),
                origin: "Cargo.toml".into(),
                availability,
                ..custom(&profile)
            };
            profile.checks.push(check);
        }
        profile
    }

    #[test]
    fn proposals_and_edits_require_consent_for_the_displayed_path() {
        let mut editor = Editor::default();
        editor.replace(ROOT.into(), proposed(), "");
        assert_eq!(editor.save(ROOT), Err(Error::Checks));
        let displayed = editor.review_revision;
        editor.consent(displayed, ROOT, true);
        assert_eq!(
            editor.save(ROOT).unwrap().unwrap().commands(),
            ["cargo build", "cargo test"]
        );
        assert_eq!(editor.save("/different"), Err(Error::Checks));

        editor.edit(|profile| profile.checks[0].command = "cargo build --locked".into());
        assert_eq!(editor.save(ROOT), Err(Error::Checks));
        editor.consent(displayed, ROOT, true);
        assert_eq!(editor.save(ROOT), Err(Error::Checks));
        editor.consent(editor.review_revision, ROOT, true);
        assert!(editor.save(ROOT).is_ok());
        editor.replace(ROOT.into(), proposed(), "");
        assert_eq!(editor.save(ROOT), Err(Error::Checks));
    }

    #[test]
    fn identical_custom_commands_in_different_directories_keep_distinct_receipts() {
        let mut editor = Editor::default();
        editor.replace(ROOT.into(), proposed(), "");
        editor.edit(|p| {
            for c in p.checks.iter_mut().take(2) {
                c.command = "pytest".into();
                c.cwd = c.name.clone();
            }
        });
        editor.consent(editor.review_revision, ROOT, true);
        let saved = editor.save(ROOT).unwrap().unwrap();
        assert_ne!(saved.commands()[0], saved.commands()[1]);
        for key in saved.commands() {
            assert_eq!(
                axiom_engine::implementation::TestCommand::parse(&key)
                    .unwrap()
                    .program,
                "pytest"
            );
        }
    }

    #[test]
    fn saves_legacy_commands_before_explicit_profile_adoption() {
        let mut draft = super::super::Draft::repository(
            ProjectId::parse("41000000-0000-4000-8000-000000000001").unwrap(),
            None,
        );
        draft.location = ROOT.into();
        draft.checks = "python3 -B tests/smoke.py\ncargo test".into();
        let Change::Attach(_, legacy) = draft.save().unwrap() else {
            panic!("expected attach");
        };
        assert_eq!(legacy.checks, ["python3 -B tests/smoke.py", "cargo test"]);
        assert!(legacy.profile.is_none());
        draft
            .verification
            .replace(ROOT.into(), proposed(), &draft.checks);
        assert!(matches!(draft.save(), Err(Error::Checks)));
        draft.verification.consent = Consent::Granted;
        let Change::Attach(_, registration) = draft.save().unwrap() else {
            panic!("expected attach");
        };
        assert_eq!(registration.checks, legacy.checks);
        assert!(registration.profile.is_some());
    }

    #[test]
    fn stale_scan_cancellation_and_unrecognized_previous_checks_remain_visible() {
        let mut editor = Editor::default();
        editor.replace(ROOT.into(), proposed(), "");
        editor.consent = Consent::Granted;
        let alive = Arc::new(AtomicBool::new(false));
        editor.scan = Scan::Running {
            _ticket: ScanTicket(alive.clone()),
        };
        editor.invalidate_scan();
        assert!(alive.load(Ordering::Relaxed));

        editor.replace(ROOT.into(), Profile::default(), "");
        editor.replace(ROOT.into(), Profile::default(), "");
        assert_eq!(editor.undiscovered.len(), 2);
        let profile = editor.profile.unwrap();
        assert_eq!(profile.checks.len(), 2);
        assert!(profile.commands().is_empty());
    }
}
