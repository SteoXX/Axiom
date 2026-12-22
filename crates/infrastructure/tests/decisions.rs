use axiom_engine::{
    clarification::{ProjectId, ThreadId, TurnId},
    decisions::{self, Answer, Choice, Error, Layout, Owner, Preview, Question},
    ids::{RequestId, RunId},
    implementation::CommitId,
    planning::{
        Binding, Check, Generation, Input, Journal, Model, PlanId, Proposal, Protocol, Revision,
        Role, Scope, State, Task,
    },
};
use axiom_infrastructure::{SqliteJournal, timeline::Disposition};
use std::num::NonZeroU64;

fn options() -> Question {
    let choice = |name: &str, layout| Choice {
        label: name.to_owned(),
        consequence: format!("Dates appear {name}"),
        preview: Some(Preview {
            layout,
            fields: vec!["Start".into(), "End".into()],
        }),
    };
    Question {
        question: "Which date controls?".into(),
        reason: "Choose before styling the filter".into(),
        choices: vec![
            choice("Side by side", Layout::Row),
            choice("Stacked", Layout::Stack),
        ],
        recommended: Some(1),
    }
}

fn generation(state: State) -> Generation {
    let mut input: Input =
        serde_json::from_str(include_str!("../examples/planning/visual.json")).unwrap();
    input.run = RunId::new();
    input.request = RequestId::new();
    Generation {
        id: PlanId::new(),
        sequence: 1,
        revision: Revision::FIRST,
        t3_project: input.project,
        input,
        model: Model::SolMedium,
        protocol: Protocol::V2,
        workspace: None,
        state,
        binding: Some(Binding {
            measurement: None,
            thread: ThreadId::try_from("mcp:82f3adb5-10a2-4aa3-88dc-cfe364151c28".to_owned())
                .unwrap(),
            turn: TurnId("turn-1".into()),
        }),
    }
}

fn reply() -> Answer {
    Answer {
        choice: Some(2),
        text: "Prefer larger controls".into(),
    }
}

#[test]
fn reject_invalid_options_and_non_structured_visual_content() {
    let g = generation(State::Running);
    let valid = |q| Proposal::Options(q).validate(&g.input).is_ok();
    assert!(valid(options()));
    let mut text_choices = options();
    for choice in &mut text_choices.choices {
        choice.preview = None;
    }
    assert!(valid(text_choices));
    for edit in [
        |q: &mut Question| q.choices[0].label = "stacked".into(),
        |q: &mut Question| q.recommended = Some(0),
        |q: &mut Question| q.recommended = Some(3),
        |q: &mut Question| q.choices[1].preview = None,
        |q: &mut Question| q.choices[1].preview.as_mut().unwrap().fields.clear(),
        |q: &mut Question| q.choices[0].consequence.clear(),
    ] {
        let mut q = options();
        edit(&mut q);
        assert!(!valid(q));
    }
    let raw = r#"{"layout":"Row","fields":["Start"],"url":"https://example.invalid"}"#;
    assert!(serde_json::from_str::<Preview>(raw).is_err());
    assert!(!Answer::default().valid(&options()));
    assert!(
        !Answer {
            choice: Some(3),
            ..reply()
        }
        .valid(&options())
    );
    assert!(
        !Answer {
            choice: None,
            text: "a".repeat(4097)
        }
        .valid(&options())
    );
}

#[tokio::test]
async fn persist_one_answer_for_the_exact_request_and_keep_unrelated_decisions() {
    let dir = tempfile::tempdir().unwrap();
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let decision = generation(State::Options(options()));
    let second = generation(State::NeedsInput {
        question: "Which order?".into(),
        reason: "Dates vary".into(),
    });
    db.append(&decision).await.unwrap();
    db.append(&second).await.unwrap();
    let ctx = decision.decision().unwrap().unwrap().context;
    let other = ProjectId::parse("01111111-2222-4333-a444-555555555555").unwrap();
    assert_eq!(db.inbox(None).await.unwrap().len(), 2);
    assert!(db.inbox(Some(other)).await.unwrap().is_empty());
    assert_eq!(
        decisions::answer(&db, &ctx, Answer::default()).await,
        Err(Error::Invalid)
    );
    for mismatch in [
        decisions::Context {
            project: other,
            ..ctx.clone()
        },
        decisions::Context {
            request: second.input.request,
            ..ctx.clone()
        },
        decisions::Context {
            run: second.input.run,
            ..ctx.clone()
        },
        decisions::Context {
            revision: Revision(NonZeroU64::new(2).unwrap()),
            ..ctx.clone()
        },
        decisions::Context {
            id: second.decision().unwrap().unwrap().context.id,
            ..ctx.clone()
        },
        decisions::Context {
            owner: Owner::Task("other".to_owned().try_into().unwrap()),
            ..ctx.clone()
        },
    ] {
        assert!(
            decisions::answer(&db, &mismatch, reply())
                .await
                .is_err_and(Error::expired)
        );
    }
    let competing = SqliteJournal::open(dir.path()).await.unwrap();
    let (a, b) = tokio::join!(
        decisions::answer(&db, &ctx, reply()),
        decisions::answer(&competing, &ctx, reply())
    );
    assert!(matches!(
        (a, b),
        (Ok(_), Err(Error::AlreadyAnswered)) | (Err(Error::AlreadyAnswered), Ok(_))
    ));
    competing.close().await;
    db.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    assert_eq!(
        decisions::answer(&db, &ctx, reply()).await,
        Err(Error::AlreadyAnswered)
    );
    let g = db.generation(ctx.run).await.unwrap().unwrap();
    let State::Clarified(saved) = g.state else {
        panic!()
    };
    assert_eq!(saved.answer, reply());
    assert_eq!(saved.decision.context, ctx);
    assert_eq!(saved.decision.question, Some(options()));
    assert_eq!(g.input, decision.input);
    assert_eq!(g.sequence, 2);
    let history = db.history(ctx.project).await.unwrap();
    let entry = history.entries.iter().find(|e| e.run == ctx.run).unwrap();
    assert_eq!(entry.status, axiom_engine::history::Status::Waiting);
    assert_eq!(entry.revision, g.sequence);
    assert_eq!(entry.settings, db.run_settings(ctx.run).await.unwrap());
    assert_eq!(db.catalog().await.unwrap().unassigned.len(), 1);
    let remaining = db.inbox(Some(ctx.project)).await.unwrap();
    assert_eq!(remaining, [second.decision().unwrap().unwrap()]);
    let answer = Answer {
        choice: None,
        text: "Year first".into(),
    };
    decisions::answer(&db, &remaining[0].context, answer)
        .await
        .unwrap();
    assert!(db.inbox(None).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_native_turn_never_accepts_a_local_answer() {
    let dir = tempfile::tempdir().unwrap();
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let mut g = generation(State::NativePending);
    db.append(&g).await.unwrap();
    let ctx = db.inbox(None).await.unwrap()[0].context.clone();
    assert!(matches!(ctx.owner, Owner::T3 { .. }));
    assert_eq!(
        decisions::answer(&db, &ctx, reply()).await,
        Err(Error::Native)
    );
    assert_eq!(db.generation(ctx.run).await.unwrap(), Some(g.clone()));
    g.sequence += 1;
    g.state = State::Running;
    db.append(&g).await.unwrap();
    assert!(db.inbox(None).await.unwrap().is_empty());
    assert_eq!(
        db.decision_archive(None).await.unwrap()[0].1,
        Disposition::Resolved
    );
    assert_eq!(
        decisions::answer(&db, &ctx, reply()).await,
        Err(Error::Replaced)
    );
}

#[tokio::test]
async fn task_question_expires_on_a_new_head_even_if_the_question_text_is_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let mut g = generation(State::Running);
    let repo = &g.input.repositories[0];
    let id: axiom_engine::planning::TaskId = "dates".to_owned().try_into().unwrap();
    let task = Task {
        id: id.clone(),
        title: "Dates".into(),
        objective: "Filter results".into(),
        dependencies: vec![],
        project: g.input.project,
        target: repo.target,
        role: Role::Developer,
        scopes: vec![Scope {
            repository: repo.id,
            read: repo.read.clone(),
            write: repo.write.clone(),
        }],
        capabilities: repo.capabilities.clone(),
        outputs: vec!["Date control".into()],
        checks: vec![Check {
            criterion: 1.try_into().unwrap(),
            repository: repo.id,
            command: repo.commands[0].clone(),
        }],
    };
    g.state = State::NonExecutable {
        rationale: "One feature".into(),
        tasks: vec![task],
    };
    db.append(&g).await.unwrap();
    let head = |c: &str| CommitId::try_from(c.repeat(40)).unwrap();
    let pending = g.ask_task(&id, Some(head("a")), options()).unwrap();
    db.append(&pending).await.unwrap();
    let detail = db.inbox(Some(g.input.project)).await.unwrap().remove(0);
    assert_eq!(detail.task.unwrap().objective, "Filter results");
    assert_eq!(detail.criteria, g.input.criteria);
    let mut original = detail.context;
    assert_eq!(original.owner, Owner::Task(id.clone()));
    let mut mismatched = original.clone();
    mismatched.candidate = Some(head("b"));
    assert_eq!(
        decisions::answer(&db, &mismatched, reply()).await,
        Err(Error::CandidateChanged)
    );
    g.sequence = 3;
    g.revision = Revision(NonZeroU64::new(2).unwrap());
    db.append(&g).await.unwrap();
    let latest = g.ask_task(&id, Some(head("b")), options()).unwrap();
    db.append(&latest).await.unwrap();
    let expired = db.decision_archive(Some(g.input.project)).await.unwrap();
    assert_eq!(expired.len(), 1);
    assert_eq!(expired[0].0.context, original);
    assert_eq!(expired[0].1, Disposition::Revised);
    assert_eq!(
        decisions::answer(&db, &original, reply()).await,
        Err(Error::PlanChanged)
    );
    let current = latest.decision().unwrap().unwrap().context;
    original.id = current.id;
    original.revision = current.revision;
    assert_eq!(
        decisions::answer(&db, &original, reply()).await,
        Err(Error::CandidateChanged)
    );
    decisions::answer(&db, &current, reply()).await.unwrap();
}

#[tokio::test]
async fn upgrade_v7_restores_original_prompt_and_existing_text_question() {
    let dir = tempfile::tempdir().unwrap();
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let g = generation(State::NeedsInput {
        question: "Which date?".into(),
        reason: "Missing input".into(),
    });
    db.append(&g).await.unwrap();
    db.close().await;
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new()
            .filename(dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    sqlx::raw_sql(
        "UPDATE planning SET state=json_remove(state,'$.protocol'); PRAGMA user_version=7",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool.close().await;
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let saved = db.generation(g.input.run).await.unwrap().unwrap();
    assert_eq!(saved.protocol, Protocol::V1);
    let entries = db.inbox(None).await.unwrap();
    assert_eq!(entries, [g.decision().unwrap().unwrap()]);
    decisions::answer(
        &db,
        &entries[0].context,
        Answer {
            choice: None,
            text: "Today".into(),
        },
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn archive_and_elapsed_time_survive_reopening_without_reoffering_an_answer() {
    let dir = tempfile::tempdir().unwrap();
    let db = SqliteJournal::open(dir.path()).await.unwrap();
    let first = generation(State::Options(options()));
    let project = first.input.project;
    db.append(&first).await.unwrap();
    let question = first.decision().unwrap().unwrap();
    assert!(db.decision_archive(None).await.unwrap().is_empty());
    decisions::answer(&db, &question.context, reply())
        .await
        .unwrap();
    db.close().await;
    let read = SqliteJournal::open_read_only(dir.path()).await.unwrap();
    assert_eq!(
        read.decision_archive(Some(project)).await.unwrap(),
        vec![(question, Disposition::Answered(reply()))]
    );
    assert!(read.inbox(None).await.unwrap().is_empty());
    assert!(
        read.durations(project)
            .await
            .unwrap()
            .contains_key(&first.input.run)
    );
    assert!(
        read.decision_archive(Some(
            ProjectId::parse("01111111-2222-4333-a444-555555555555").unwrap()
        ))
        .await
        .unwrap()
        .is_empty()
    );
}
