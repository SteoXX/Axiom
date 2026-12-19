use super::*;
use crate::decisions::Choice;

fn draft() -> Product {
    Product::new(ProjectId::parse(&RunId::new().to_string()).unwrap())
        .apply(Action::Save(Brief {
            fields: [
                (Field::Idea, "Find a market".to_owned()),
                (Field::Features, "Filter opening hours".to_owned()),
            ]
            .into(),
            visual: false,
        }))
        .unwrap()
}

fn plan() -> Proposal {
    let increment = |id: &str, title: &str, field, depends: Option<&str>| Increment {
        id: id.into(),
        milestone: title.into(),
        title: title.into(),
        objective: title.into(),
        fields: vec![field],
        criteria: vec![format!("{title} works offline")],
        depends: depends.into_iter().map(str::to_string).collect(),
        scope: vec![format!("src/{id}")],
        checks: vec![format!("cargo test {id}")],
    };
    Proposal {
        specification: "Search by opening hours".into(),
        architecture: "Local index".into(),
        stack: "Rust".into(),
        rationale: "Portable".into(),
        alternatives: "Server".into(),
        tradeoffs: "Updates require reindex".into(),
        assumptions: "Static data".into(),
        exclusions: "Location services".into(),
        testing: "Fixture".into(),
        completion: "A search finds a match".into(),
        risks: "Stale index".into(),
        open: String::new(),
        run: "cargo run".into(),
        increments: vec![
            increment("filter", "Filter markets", Field::Features, None),
            increment("list", "List markets", Field::Idea, None),
            increment(
                "print",
                "Print filtered results",
                Field::Acceptance,
                Some("filter"),
            ),
            increment("export", "Save output", Field::Quality, Some("print")),
        ],
    }
}

#[test]
fn product_rechecks_only_changed_branches_and_their_transitive_dependents() {
    let approved = draft()
        .apply(Action::Edit(plan()))
        .unwrap()
        .apply(Action::Approve)
        .unwrap();
    assert_eq!(approved.next().unwrap().id, "filter");
    let mut brief = approved.brief.clone();
    brief
        .fields
        .insert(Field::Features, "Filter on weekends".into());
    assert_eq!(
        approved.impact(&brief),
        ["filter".into(), "print".into(), "export".into()].into()
    );
    let saved = approved.apply(Action::Save(brief)).unwrap();
    assert_eq!(saved.approved, ["list".into()].into());
    assert!(saved.next().is_none());
    assert_eq!(saved.apply(Action::Approve), Err(Error::Denied));
    let mut edited = plan();
    edited.increments[2].criteria.push("Sorted by time".into());
    let revised = approved.apply(Action::Edit(edited)).unwrap();
    assert_eq!(revised.approved, ["filter".into(), "list".into()].into());
    let rejected = revised
        .apply(Action::Reject("Use distances".into()))
        .unwrap();
    assert_eq!(rejected.apply(Action::Approve), Err(Error::Denied));
    assert_eq!(rejected.rejection, "Use distances");
    assert_eq!(approved.approved.len(), 4);
}

#[test]
fn product_validates_ordered_dependencies_commands_and_coverage_before_execution() {
    for mutate in [
        (|p: &mut Proposal| p.increments[0].depends.push("export".into())) as fn(&mut Proposal),
        |p| p.increments[1].id = "filter".into(),
        |p| p.increments[2].depends.push("unknown".into()),
        |p| p.increments[3].checks = vec!["test 'bad".into()],
        |p| p.increments[0].scope = vec!["../other".into()],
        |p| p.increments[2].criteria.clear(),
        |p| p.tradeoffs.clear(),
    ] {
        let mut p = plan();
        mutate(&mut p);
        assert_eq!(p.validate(), Err(Error::Invalid));
    }
    let mut p = plan();
    p.open = "Public exports?".into();
    let pending = draft().apply(Action::Edit(p)).unwrap();
    assert_eq!(pending.apply(Action::Approve), Err(Error::Denied));
    let mut p = plan();
    p.increments[0].fields = vec![Field::Users];
    let partial = pending.apply(Action::Edit(p)).unwrap();
    assert_eq!(partial.uncovered(), [Field::Features].into());
    assert_eq!(partial.apply(Action::Approve), Err(Error::Denied));
}

#[test]
fn product_questions_need_a_complete_answer_and_an_explicit_new_turn() {
    let run = RunId::new();
    let pending = draft().begin(run).unwrap();
    assert_eq!(pending.begin(RunId::new()), Err(Error::Uncertain));
    assert_eq!(pending.finish(RunId::new(), None), Err(Error::Stale));
    assert_eq!(pending.apply(Action::Edit(plan())), Err(Error::Uncertain));
    let question = |text: &str| Question {
        question: text.into(),
        reason: "Changes index format".into(),
        choices: vec![
            Choice {
                label: "Yes".into(),
                consequence: "Slower reload".into(),
                preview: None,
            },
            Choice {
                label: "No".into(),
                consequence: "Limited search".into(),
                preview: None,
            },
        ],
        recommended: Some(1),
    };
    let q = question("Import weekends?");
    assert_eq!(
        Suggestion::Questions(vec![q.clone(), q.clone()]).validate(),
        Err(Error::Invalid)
    );
    let group = Suggestion::Questions(vec![q, question("Support holidays?")]);
    let asked = pending.finish(run, Some(group)).unwrap();
    assert_eq!(asked.begin(RunId::new()), Err(Error::Denied));
    assert_eq!(
        asked.apply(Action::Answer(vec!["Yes".into()])),
        Err(Error::Invalid)
    );
    let answered = asked
        .apply(Action::Answer(vec![
            "Yes".into(),
            "Only national holidays".into(),
        ]))
        .unwrap();
    assert_eq!(
        answered.answers[1],
        ("Support holidays?".into(), "Only national holidays".into())
    );
    assert_eq!(answered.planning, None);
    assert_eq!(answered.status, Status::Draft);
    assert_eq!(answered.apply(Action::Answer(vec![])), Err(Error::Denied));
    let next = RunId::new();
    let proposed = answered
        .begin(next)
        .unwrap()
        .finish(next, Some(Suggestion::Roadmap(Box::new(plan()))))
        .unwrap();
    assert_eq!(proposed.status, Status::Proposed);
    assert_eq!(proposed.answers, answered.answers);
}
