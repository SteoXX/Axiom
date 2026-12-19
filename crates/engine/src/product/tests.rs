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
        depends: depends.into_iter().map(Into::into).collect(),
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

fn visual() -> Product {
    let mut p = draft();
    p.brief.visual = true;
    let mut proposal = plan();
    proposal.increments[2].fields.push(Field::Style);
    p.apply(Action::Edit(proposal)).unwrap()
}

#[test]
fn product_local_concepts_preserve_decisions_and_bind_visual_approval_to_inputs() {
    let explore = Action::Explore {
        style: "Large type".into(),
        image: None,
    };
    assert_eq!(
        draft()
            .apply(Action::Edit(plan()))
            .unwrap()
            .apply(explore.clone()),
        Err(Error::Denied)
    );
    let proposed = visual();
    assert_eq!(proposed.apply(Action::Approve), Err(Error::Denied));
    let concepts = proposed.apply(explore).unwrap();
    let options = &concepts.design.as_ref().unwrap().concepts;
    assert_eq!(options.len(), 3);
    assert_eq!(options[0].sections[0], "Filter opening hours");
    assert_ne!(options[0].layout, options[1].layout);
    let rejected = concepts
        .apply(Action::Annotate(0, "Move hours first".into()))
        .unwrap()
        .apply(Action::RejectConcept(0, "Too dense".into()))
        .unwrap();
    assert_eq!(rejected.apply(Action::Choose(0)), Err(Error::Denied));
    assert_eq!(rejected.apply(Action::Choose(3)), Err(Error::Stale));
    let selected = rejected
        .apply(Action::Vary(0))
        .unwrap()
        .apply(Action::Choose(3))
        .unwrap();
    let reference = selected.reference().unwrap();
    assert!(
        reference.contains("Focus")
            && reference.contains("Move hours first")
            && reference.contains("Large type")
            && reference.contains(&format!("r{}", selected.sequence))
    );
    let approved = selected.apply(Action::Approve).unwrap();
    let restored: Product =
        serde_json::from_slice(&serde_json::to_vec(&approved).unwrap()).unwrap();
    assert_eq!(restored.reference(), Some(reference));
    let exploring = restored
        .apply(Action::Annotate(1, "Use a wider grid".into()))
        .unwrap()
        .apply(Action::Vary(1))
        .unwrap()
        .apply(Action::RejectConcept(1, "Too much space".into()))
        .unwrap();
    assert_eq!(exploring.reference(), restored.reference());
    assert_eq!(exploring.status, Status::Approved);
    assert_eq!(exploring.approved, restored.approved);
    let revised = restored.apply(Action::Choose(1)).unwrap();
    assert_eq!(revised.approved, ["filter".into(), "list".into()].into());
    assert_eq!(revised.status, Status::Proposed);
    let mut changed = restored.brief.clone();
    changed.fields.insert(Field::Style, "High contrast".into());
    let saved = restored.apply(Action::Save(changed)).unwrap();
    assert!(saved.reference().is_none());
    assert_eq!(saved.approved, revised.approved);
}

#[test]
fn product_reencodes_only_bounded_png_and_jpeg_as_private_previews() {
    use image::{ImageFormat, RgbImage};
    let encode = |width, format| {
        let mut bytes = std::io::Cursor::new(Vec::new());
        RgbImage::new(width, 1)
            .write_to(&mut bytes, format)
            .unwrap();
        bytes.into_inner()
    };
    let explore = |image| {
        visual().apply(Action::Explore {
            style: String::new(),
            image: Some(image),
        })
    };
    for bytes in [
        vec![0; 1024 * 1024 + 1],
        b"<svg/>".to_vec(),
        b"\x89PNG\r\n\x1a\n".to_vec(),
        encode(4097, ImageFormat::Png),
    ] {
        assert_eq!(explore(bytes), Err(Error::Invalid));
    }
    for format in [ImageFormat::Png, ImageFormat::Jpeg] {
        let p = explore(encode(500, format))
            .unwrap()
            .apply(Action::Choose(1))
            .unwrap();
        let uri = p.design.as_ref().unwrap().image.as_ref().unwrap();
        assert!(uri.starts_with("data:image/png;base64,"));
        assert!(!p.reference().unwrap().contains("base64"));
    }
}

#[test]
fn product_reference_preserves_complete_visual_instructions_and_rejects_oversize_approval() {
    let style = "Accessible typography and strong contrast. ".repeat(5);
    let annotation = "Keep all controls reachable from the keyboard. ".repeat(5);
    let selected = visual()
        .apply(Action::Explore {
            style: style.clone(),
            image: None,
        })
        .unwrap()
        .apply(Action::Annotate(0, annotation.clone()))
        .unwrap()
        .apply(Action::Choose(0))
        .unwrap();
    let approved = selected.apply(Action::Approve).unwrap();
    let reference = approved.reference().unwrap();
    assert!(reference.contains(&style) && reference.contains(&annotation));
    let oversized = selected
        .apply(Action::Annotate(0, "a".repeat(4096)))
        .unwrap()
        .apply(Action::Choose(0))
        .unwrap();
    assert_eq!(oversized.apply(Action::Approve), Err(Error::Invalid));
}

#[test]
fn product_release_preserves_approval_but_cannot_drop_a_registered_checkout() {
    let approved = draft()
        .apply(Action::Edit(plan()))
        .unwrap()
        .apply(Action::Approve)
        .unwrap();
    let settings = crate::settings::Settings::default().effective().unwrap();
    let pending = approved
        .start_build(build::Build::new("workspace".into(), false, settings))
        .unwrap();
    assert!(!pending.execution().unwrap().can_pause());
    let released = pending.release_initialization().unwrap();
    assert!(released.build.is_none());
    assert_eq!(released.sequence, pending.sequence + 1);
    assert_eq!(released.approved, approved.approved);
    assert_eq!(released.proposal, approved.proposal);
    let registered = pending
        .transition(|b| b.repository = Some(crate::ids::RepositoryId::new()))
        .unwrap();
    assert_eq!(registered.release_initialization(), Err(Error::Denied));
}
