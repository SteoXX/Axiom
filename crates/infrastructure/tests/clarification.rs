use axiom_engine::clarification::*;
use axiom_infrastructure::SqliteJournal;
use std::cell::Cell;

fn project() -> ProjectId {
    ProjectId::parse("01111111-2222-4333-a444-555555555555").unwrap()
}

fn thread() -> ThreadId {
    ThreadId::try_from("52222222-2222-4333-a444-555555555555".to_owned()).unwrap()
}

fn turn(n: u8) -> TurnId {
    TurnId(format!("turn-{n}"))
}

#[derive(Default)]
struct Fixture {
    launches: Cell<u8>,
    sends: Cell<u8>,
    lost_ack: Cell<bool>,
    reject: Cell<bool>,
    invalid_reply: Cell<bool>,
    absent: Cell<bool>,
    failure: Cell<Option<Error>>,
}

impl LocalThreads for &Fixture {
    async fn check_project(&self, id: ProjectId) -> Result<(), Error> {
        assert_eq!(id, project());
        self.failure.get().map_or(Ok(()), Err)
    }

    async fn launch(&self, run: &Run, _: &str) -> Result<(ThreadId, TurnId), Error> {
        assert_eq!(run.phase, Phase::Launching);
        self.launches.set(self.launches.get() + 1);
        if self.reject.get() {
            return Err(Error::ModelUnavailable);
        }
        if self.lost_ack.get() {
            return Err(Error::Timeout);
        }
        Ok((thread(), turn(1)))
    }

    async fn find(&self, run: &Run) -> Result<Option<ThreadId>, Error> {
        assert_eq!(run.phase, Phase::Launching);
        self.failure
            .get()
            .map_or(Ok((!self.absent.get()).then(thread)), Err)
    }

    async fn inspect(&self, run: &Run, id: ThreadId) -> Result<Observation, Error> {
        assert_eq!(id, thread());
        if let Some(error) = self.failure.get() {
            return Err(error);
        }
        if run.answer_key.is_some() {
            Ok(Observation {
                measurement: None,
                turn: turn(2),
                status: Status::Reply("fixture-output".into()),
            })
        } else {
            Ok(Observation {
                measurement: None,
                turn: turn(1),
                status: if self.invalid_reply.get() {
                    Status::InvalidReply
                } else {
                    Status::Reply("fixture-question".into())
                },
            })
        }
    }

    async fn send(&self, run: &Run, id: ThreadId, _: &str) -> Result<TurnId, Error> {
        assert_eq!(id, thread());
        assert_eq!(run.phase, Phase::Sending);
        assert!(run.answer_key.is_some());
        self.sends.set(self.sends.get() + 1);
        if self.lost_ack.get() {
            return Err(Error::Timeout);
        }
        Ok(turn(2))
    }
}

#[tokio::test]
async fn repeated_submit_and_stale_question_cannot_consume_a_second_answer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Città di prova");
    let fake = Fixture::default();
    let engine = Clarification {
        journal: SqliteJournal::open(&path).await.unwrap(),
        threads: &fake,
    };
    fake.failure.set(Some(Error::Unavailable));
    assert_eq!(
        engine.start(0, project(), "fixture-brief").await,
        Err(Error::Unavailable)
    );
    assert!(engine.journal.current().await.unwrap().is_none());
    fake.failure.set(None);
    let run = engine.start(0, project(), "fixture-brief").await.unwrap();
    assert_eq!(run.phase, Phase::Asking);
    let other = Clarification {
        journal: SqliteJournal::open(&path).await.unwrap(),
        threads: &fake,
    };
    let (waiting, question) = other.inspect().await.unwrap().unwrap();
    let rev = waiting.revision;
    assert_eq!(waiting.phase, Phase::Waiting);
    assert_eq!(waiting.thread, Some(thread()));
    let question = question.unwrap();
    assert_eq!(
        engine.answer(rev, &question, " ").await,
        Err(Error::InvalidInput)
    );
    assert_eq!(
        engine.answer(rev, "different", "fixture-answer").await,
        Err(Error::Stale)
    );
    assert_eq!(
        engine
            .answer(run.revision, &question, "fixture-answer")
            .await,
        Err(Error::Stale)
    );
    fake.failure.set(Some(Error::NativeRequest));
    assert_eq!(
        engine.answer(rev, &question, "fixture-answer").await,
        Err(Error::NativeRequest)
    );
    assert_eq!(fake.sends.get(), 0);
    fake.failure.set(None);
    let (one, two) = tokio::join!(
        engine.answer(rev, &question, "fixture-answer"),
        other.answer(rev, &question, "fixture-answer")
    );
    assert!(matches!(
        (one, two),
        (Ok(_), Err(Error::Stale)) | (Err(Error::Stale), Ok(_))
    ));
    assert_eq!(
        engine.inspect().await.unwrap().unwrap().0.phase,
        Phase::Completed
    );
    assert_eq!((fake.launches.get(), fake.sends.get()), (1, 1));
    let bytes = std::fs::read(path.join("clarifications.sqlite3")).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("fixture-"));
}

#[tokio::test]
async fn lost_launch_and_answer_acks_survive_restart_without_replay() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fixture::default();
    fake.lost_ack.set(true);
    let reopen = || async {
        Clarification {
            journal: SqliteJournal::open(dir.path()).await.unwrap(),
            threads: &fake,
        }
    };
    assert_eq!(
        reopen().await.start(0, project(), "draft").await,
        Err(Error::Timeout)
    );
    let launched = reopen().await.journal.current().await.unwrap().unwrap();
    assert_eq!(launched.phase, Phase::Launching);
    for failure in [
        Error::Missing,
        Error::Unavailable,
        Error::Timeout,
        Error::Uncertain,
    ] {
        fake.failure.set(Some(failure));
        assert_eq!(reopen().await.inspect().await, Err(failure));
        assert_eq!(
            reopen().await.journal.current().await.unwrap(),
            Some(launched.clone())
        );
        assert_eq!(
            reopen()
                .await
                .start(launched.revision, project(), "draft")
                .await,
            Err(Error::Stale)
        );
    }
    fake.failure.set(None);
    let (run, text) = reopen().await.inspect().await.unwrap().unwrap();
    assert_eq!(run.id, launched.id);
    assert_eq!(run.thread, Some(thread()));
    let question = text.unwrap();
    assert_eq!(
        reopen()
            .await
            .answer(run.revision, &question, "choice")
            .await,
        Err(Error::Timeout)
    );
    let sending = reopen().await.journal.current().await.unwrap().unwrap();
    assert_eq!(sending.phase, Phase::Sending);
    assert!(sending.answer_key.is_some());
    fake.failure.set(Some(Error::Unavailable));
    assert_eq!(reopen().await.inspect().await, Err(Error::Unavailable));
    assert_eq!(
        reopen().await.journal.current().await.unwrap(),
        Some(sending.clone())
    );
    fake.failure.set(None);
    assert_eq!(
        reopen()
            .await
            .answer(run.revision, &question, "choice")
            .await,
        Err(Error::Stale)
    );
    assert_eq!(
        reopen()
            .await
            .start(sending.revision, project(), "draft")
            .await,
        Err(Error::Stale)
    );
    let (done, result) = reopen().await.inspect().await.unwrap().unwrap();
    assert_eq!(result.as_deref(), Some("fixture-output"));
    assert_eq!(done.phase, Phase::Completed);
    assert_eq!(done.thread, run.thread);
    assert_eq!(done.second, Some(turn(2)));
    assert_eq!(reopen().await.inspect().await.unwrap().unwrap().0, done);
    assert_eq!((fake.launches.get(), fake.sends.get()), (1, 1));
}

#[tokio::test]
async fn model_rejection_needs_proof_of_absence_before_a_new_request() {
    for absent in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fixture::default();
        fake.reject.set(true);
        fake.absent.set(absent);
        let reopen = || async {
            Clarification {
                journal: SqliteJournal::open(dir.path()).await.unwrap(),
                threads: &fake,
            }
        };
        let outcome = reopen().await.start(0, project(), "draft").await;
        let engine = reopen().await;
        let run = engine.journal.current().await.unwrap().unwrap();
        fake.reject.set(false);
        assert_eq!(fake.launches.get(), 1);
        if absent {
            assert_eq!(outcome, Err(Error::ModelUnavailable));
            assert_eq!(run.phase, Phase::Rejected);
            assert_eq!(engine.inspect().await.unwrap().unwrap().0, run);
            assert_eq!(fake.launches.get(), 1);
            let next = engine
                .start(run.revision, project(), "fresh")
                .await
                .unwrap();
            assert_ne!(run.id, next.id);
            assert_eq!(fake.launches.get(), 2);
        } else {
            assert_eq!(outcome, Err(Error::Uncertain));
            assert_eq!(run.phase, Phase::Launching);
            assert_eq!(
                engine.start(run.revision, project(), "fresh").await,
                Err(Error::Stale)
            );
            assert_eq!(fake.launches.get(), 1);
        }
    }
}

#[tokio::test]
async fn restored_profile_keeps_an_unresolved_answer_blocked_and_never_replays_it() {
    let original = tempfile::tempdir().unwrap();
    let restored = tempfile::tempdir().unwrap();
    let fake = Fixture::default();
    let engine = Clarification {
        journal: SqliteJournal::open(original.path()).await.unwrap(),
        threads: &fake,
    };
    engine.start(0, project(), "draft").await.unwrap();
    let (waiting, question) = engine.inspect().await.unwrap().unwrap();
    fake.lost_ack.set(true);
    assert_eq!(
        engine
            .answer(waiting.revision, &question.unwrap(), "choice")
            .await,
        Err(Error::Timeout)
    );
    let sending = engine.journal.current().await.unwrap().unwrap();
    engine.journal.close().await;
    for entry in std::fs::read_dir(original.path()).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), restored.path().join(entry.file_name())).unwrap();
    }
    let engine = Clarification {
        journal: SqliteJournal::open(restored.path()).await.unwrap(),
        threads: &fake,
    };
    for error in [
        Error::Uncertain,
        Error::Unexpected,
        Error::Denied,
        Error::Missing,
    ] {
        fake.failure.set(Some(error));
        assert_eq!(engine.inspect().await, Err(error));
        assert_eq!(engine.journal.current().await.unwrap().unwrap(), sending);
        assert_eq!(
            engine.start(sending.revision, project(), "new").await,
            Err(Error::Stale)
        );
        assert_eq!(
            engine
                .answer(sending.revision, "fixture-question", "choice")
                .await,
            Err(Error::Stale)
        );
    }
    fake.failure.set(None);
    let (done, _) = engine.inspect().await.unwrap().unwrap();
    assert_eq!(done.phase, Phase::Completed);
    assert_eq!(done.thread, waiting.thread);
    assert_eq!((fake.launches.get(), fake.sends.get()), (1, 1));
}

#[tokio::test]
async fn verified_invalid_output_ends_the_turn_without_resending() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fixture::default();
    let engine = Clarification {
        journal: SqliteJournal::open(dir.path()).await.unwrap(),
        threads: &fake,
    };
    engine.start(0, project(), "first").await.unwrap();
    fake.invalid_reply.set(true);
    let (run, text) = engine.inspect().await.unwrap().unwrap();
    assert_eq!(run.phase, Phase::InvalidReply);
    assert!(text.is_none());
    assert_eq!(engine.inspect().await.unwrap().unwrap().0, run);
    assert_eq!((fake.launches.get(), fake.sends.get()), (1, 0));
    let next = engine
        .start(run.revision, project(), "another")
        .await
        .unwrap();
    assert_ne!(next.id, run.id);
}

#[tokio::test]
async fn an_unresolved_clarification_read_does_not_change_the_turn_or_hide_an_answer_timeout() {
    use sqlx::Connection;
    let dir = tempfile::tempdir().unwrap();
    let fake = Fixture::default();
    let engine = Clarification {
        journal: SqliteJournal::open(dir.path()).await.unwrap(),
        threads: &fake,
    };
    let asking = engine.start(0, project(), "draft").await.unwrap();
    for failure in [Error::Timeout, Error::Missing] {
        fake.failure.set(Some(failure));
        assert_eq!(engine.inspect().await, Err(failure));
        assert_eq!(engine.journal.current().await.unwrap().unwrap(), asking);
    }
    fake.failure.set(None);
    let (waiting, question) = engine.inspect().await.unwrap().unwrap();
    let finishing = engine
        .answer(waiting.revision, &question.unwrap(), "answer")
        .await
        .unwrap();
    fake.failure.set(Some(Error::Timeout));
    assert_eq!(engine.inspect().await, Err(Error::Timeout));
    let mut db = sqlx::SqliteConnection::connect_with(
        &sqlx::sqlite::SqliteConnectOptions::new()
            .filename(dir.path().join("clarifications.sqlite3")),
    )
    .await
    .unwrap();
    let events: Vec<(i64, bool)> =
        sqlx::query_as("SELECT revision,confirmed FROM turn_observations ORDER BY id")
            .fetch_all(&mut db)
            .await
            .unwrap();
    assert_eq!(
        events,
        [(asking.revision, false), (finishing.revision, false)]
    );
    assert_eq!((fake.launches.get(), fake.sends.get()), (1, 1));
}
