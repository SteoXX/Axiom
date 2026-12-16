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
        if self.lost_ack.get() {
            return Err(Error::Timeout);
        }
        Ok((thread(), turn(1)))
    }

    async fn find(&self, run: &Run) -> Result<ThreadId, Error> {
        assert_eq!(run.phase, Phase::Launching);
        self.failure.get().map_or(Ok(thread()), Err)
    }

    async fn inspect(&self, run: &Run, id: ThreadId) -> Result<Observation, Error> {
        assert_eq!(id, thread());
        if let Some(error) = self.failure.get() {
            return Err(error);
        }
        if run.answer_key.is_some() {
            Ok(Observation {
                turn: turn(2),
                status: Status::Reply("fixture-output".into()),
            })
        } else {
            Ok(Observation {
                turn: turn(1),
                status: Status::Reply("fixture-question".into()),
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
    for failure in [Error::Missing, Error::Unavailable, Error::Uncertain] {
        fake.failure.set(Some(failure));
        assert_eq!(reopen().await.inspect().await, Err(failure));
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
