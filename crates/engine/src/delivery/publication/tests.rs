use super::*;
use crate::{
    decisions::Autonomy,
    ids::{OperationId, RequestId},
    settings::Settings,
};
use Decision::{Apply, Blocked, Merged};
use Effect::{Create, Merge, Push};
use serde_json::json;

const PR: NonZeroU64 = NonZeroU64::MIN;

fn sha(c: &str) -> CommitId {
    c.repeat(40).try_into().unwrap()
}

fn fixture() -> (Candidate, Destination, Remote) {
    let run = RunId::new();
    let repo = RepositoryId::new();
    let project = "01234567-89ab-4cde-8333-123456789abc";
    let check = json!({"criterion":1, "repository":repo, "command":"cargo test"});
    let vector = json!({(repo.to_string()):sha("b")});
    let capabilities = ["Read", "Write", "Check"];
    let candidate = serde_json::from_value(json!({
        "run":run,"sequence":5,"operations":{"writer": OperationId::new()},
        "input":{"run":run,"request":RequestId::new(),"project":project,"brief":"Sort",
            "criteria":["Stable order"],"single_task":true,"repositories":[
                {"id":repo,"project":project,"target":"Local","read":["src"],"write":["src"],
                 "capabilities":capabilities,"commands":["cargo test"],"conventions":"Rust"}]},
        "plan":{"disposition":"Approved","impacts":[],"rationale":"One writer",
            "endorsements":{"writer":{"revision":1,"verified_head":null}},
            "tasks":[{"id":"writer","title":"Sort","objective":"Stable sort","role":"Developer",
                "dependencies":[],"project":project,"target":"Local","capabilities":capabilities,
                "scopes":[{"repository":repo,"read":["src"],"write":["src"]}],
                "outputs":["Sorted items"],"checks":[check]}]},
        "vector":vector,
        "changes":{(repo.to_string()):{"base":sha("a"),"commits":[sha("b")],
            "diff":"diff --git a/src/lib.rs b/src/lib.rs\n@@ -1 +1 @@\n-a\n+b",
            "owners":{"src/lib.rs":"writer"}}},
        "checks":[{"owner":"writer","check":check,"vector":vector,"exit":0,"duration_ms":2}]
    }))
    .unwrap();
    let dest = Destination {
        run,
        repository: repo,
        target: Target::parse("org/repo", "main", "Sort items").unwrap(),
        base: sha("a"),
        head: sha("b"),
    };
    let remote = Remote {
        base: dest.base.clone(),
        branch: Some(dest.head.clone()),
        pull: Some(Pull {
            number: PR,
            head: dest.head.clone(),
            state: PullState::Open,
        }),
        permitted: true,
        ci: Ci::Passed,
        rules_pass: true,
    };
    (candidate, dest, remote)
}

fn evidence<'a>(candidate: &'a Candidate, settings: &'a EffectiveSettings) -> Evidence<'a> {
    Evidence {
        candidate,
        frozen: settings,
        current: settings,
        project_opt_in: false,
        reviewed: Some(candidate),
        clear: true,
        unresolved: false,
        authorized: true,
    }
}

fn automatic() -> EffectiveSettings {
    let mut settings = Settings::default();
    settings.project.autonomy = Some(Autonomy::FullAutonomous);
    settings.project.flags.insert(Flag::AutomaticMerge, true);
    settings.effective().unwrap()
}

#[test]
fn defaults_push_wait_for_ci_create_once_and_leave_merge_to_a_person() {
    let (candidate, dest, mut remote) = fixture();
    let settings = Settings::default().effective().unwrap();
    let e = evidence(&candidate, &settings);
    let next = |r: &Remote| decide(&e, &dest, r, None, None);
    let pull = remote.pull.take();
    remote.branch = None;
    remote.rules_pass = false;
    remote.ci = Ci::Unavailable;
    assert_eq!(next(&remote), Apply(Push));
    assert!(!observed(Push, &dest, &remote, None));
    remote.branch = Some(dest.head.clone());
    assert!(observed(Push, &dest, &remote, None));
    for ci in [Ci::Unavailable, Ci::Pending, Ci::Failed] {
        remote.ci = ci;
        assert_eq!(next(&remote), Blocked(Block::Ci));
    }
    remote.ci = Ci::Passed;
    assert_eq!(next(&remote), Apply(Create));
    assert!(!observed(Create, &dest, &remote, None));
    remote.pull = pull;
    remote.rules_pass = true;
    assert!(observed(Create, &dest, &remote, None));
    assert_eq!(next(&remote), Blocked(Block::Policy));
    assert_eq!(
        decide(&e, &dest, &remote, Some(&dest.head), Some(PR)),
        Blocked(Block::Policy)
    );
}

#[test]
fn stale_consent_changed_refs_and_replaced_or_missing_pr_never_authorize_an_update() {
    let (candidate, dest, mut remote) = fixture();
    let settings = automatic();
    let mut e = evidence(&candidate, &settings);
    e.project_opt_in = true;
    let stale = Blocked(Block::Stale);
    for change in [
        |d: &mut Destination| d.run = RunId::new(),
        |d: &mut Destination| d.repository = RepositoryId::new(),
        |d: &mut Destination| d.head = sha("c"),
        |d: &mut Destination| d.base = sha("d"),
        |d: &mut Destination| d.target = Target::parse("org/repo", &d.branch(), "Sort").unwrap(),
    ] {
        let mut bad = dest.clone();
        change(&mut bad);
        assert_eq!(decide(&e, &bad, &remote, None, None), stale);
    }
    let old = sha("c");
    let next = |r: &Remote| decide(&e, &dest, r, Some(&old), Some(PR));
    remote.base = sha("d");
    assert_eq!(next(&remote), stale);
    remote.base = dest.base.clone();
    remote.branch = Some(sha("d"));
    assert_eq!(next(&remote), stale);
    remote.pull.as_mut().unwrap().head = sha("d");
    assert_eq!(next(&remote), stale);
    remote.branch = Some(old.clone());
    remote.pull.as_mut().unwrap().head = old.clone();
    assert_eq!(decide(&e, &dest, &remote, None, None), stale);
    assert_eq!(next(&remote), Apply(Push));
    remote.pull.as_mut().unwrap().number = 2.try_into().unwrap();
    assert_eq!(next(&remote), stale);
    remote.pull = None;
    assert_eq!(next(&remote), stale);
    remote.branch = None;
    assert_eq!(decide(&e, &dest, &remote, Some(&old), None), stale);
}

#[test]
fn review_opt_out_never_waives_missing_checks_stale_evidence_or_findings() {
    let (candidate, dest, mut remote) = fixture();
    remote.pull = None;
    let default = Settings::default().effective().unwrap();
    let mut prefs = Settings::default();
    prefs.project.flags.insert(Flag::IndependentReview, false);
    let off = prefs.effective().unwrap();
    let mut e = evidence(&candidate, &off);
    let next = |e: &Evidence<'_>| decide(e, &dest, &remote, None, None);
    e.reviewed = None;
    assert_eq!(next(&e), Apply(Create));
    assert_eq!(
        next(&Evidence {
            frozen: &default,
            ..e
        }),
        Blocked(Block::Review)
    );
    assert_eq!(
        next(&Evidence {
            current: &default,
            ..e
        }),
        Blocked(Block::Review)
    );
    assert_eq!(
        next(&Evidence {
            unresolved: true,
            ..e
        }),
        Blocked(Block::Unknown)
    );
    assert_eq!(
        next(&Evidence { clear: false, ..e }),
        Blocked(Block::Findings)
    );
    let mut older = candidate.clone();
    older.sequence -= 1;
    assert_eq!(
        next(&Evidence {
            reviewed: Some(&older),
            ..e
        }),
        Blocked(Block::Stale)
    );
    for change in [
        |c: &mut Candidate| c.checks.clear(),
        |c: &mut Candidate| c.checks[0].exit = 1,
        |c: &mut Candidate| c.checks[0].vector.clear(),
        |c: &mut Candidate| c.input.criteria.push("Also sort ties".into()),
    ] {
        let mut bad = candidate.clone();
        change(&mut bad);
        assert_eq!(
            next(&Evidence {
                candidate: &bad,
                ..e
            }),
            Blocked(Block::Checks)
        );
    }
}

#[test]
fn merge_requires_both_policies_explicit_consent_and_current_github_authority() {
    let (candidate, dest, mut remote) = fixture();
    let settings = automatic();
    let mut e = evidence(&candidate, &settings);
    let next = |e: &Evidence<'_>, r: &Remote| decide(e, &dest, r, Some(&dest.head), Some(PR));
    assert_eq!(next(&e, &remote), Blocked(Block::Policy));
    e.project_opt_in = true;
    assert_eq!(next(&e, &remote), Apply(Merge));
    for mode in [
        Autonomy::Assisted,
        Autonomy::Supervised,
        Autonomy::Autonomous,
        Autonomy::FullAutonomous,
    ] {
        let mut restricted = settings.clone();
        restricted.autonomy.value = mode;
        if mode == Autonomy::FullAutonomous {
            restricted
                .flags
                .get_mut(&Flag::AutomaticMerge)
                .unwrap()
                .value = false;
        }
        assert_eq!(
            next(
                &Evidence {
                    frozen: &restricted,
                    ..e
                },
                &remote
            ),
            Blocked(Block::Policy)
        );
        assert_eq!(
            next(
                &Evidence {
                    current: &restricted,
                    ..e
                },
                &remote
            ),
            Blocked(Block::Policy)
        );
    }
    assert_eq!(
        next(
            &Evidence {
                authorized: false,
                ..e
            },
            &remote
        ),
        Blocked(Block::Permission)
    );
    remote.permitted = false;
    assert_eq!(next(&e, &remote), Blocked(Block::Permission));
    remote.permitted = true;
    remote.ci = Ci::Unavailable;
    assert_eq!(next(&e, &remote), Blocked(Block::Ci));
    remote.ci = Ci::Passed;
    remote.rules_pass = false;
    assert_eq!(next(&e, &remote), Blocked(Block::Rules));
    remote.rules_pass = true;
    remote.pull.as_mut().unwrap().state = PullState::Draft;
    assert_eq!(next(&e, &remote), Blocked(Block::Draft));
    remote.pull.as_mut().unwrap().state = PullState::Closed;
    assert_eq!(next(&e, &remote), Blocked(Block::Closed));
}

#[test]
fn merge_readback_requires_the_pinned_number_and_exact_head_even_after_branch_deletion() {
    let (candidate, dest, mut remote) = fixture();
    let settings = automatic();
    let e = evidence(&candidate, &settings);
    assert!(!observed(Merge, &dest, &remote, Some(PR)));
    remote.pull.as_mut().unwrap().state = PullState::Merged;
    remote.base = sha("c");
    remote.branch = None;
    remote.permitted = false;
    assert!(observed(Merge, &dest, &remote, Some(PR)));
    assert!(observed(Create, &dest, &remote, None));
    assert_eq!(decide(&e, &dest, &remote, None, Some(PR)), Merged);
    assert!(!observed(Merge, &dest, &remote, None));
    assert!(!observed(
        Merge,
        &dest,
        &remote,
        Some(2.try_into().unwrap())
    ));
    remote.pull.as_mut().unwrap().head = sha("d");
    assert!(!observed(Merge, &dest, &remote, Some(PR)));
    assert!(!observed(Create, &dest, &remote, None));
    assert_eq!(
        decide(&e, &dest, &remote, None, Some(PR)),
        Blocked(Block::Stale)
    );
}

#[test]
fn explicit_consent_and_current_review_apply_before_every_effect() {
    let (candidate, dest, mut remote) = fixture();
    let settings = automatic();
    let mut e = evidence(&candidate, &settings);
    e.project_opt_in = true;
    let mut previous = candidate.clone();
    previous.vector.insert(dest.repository, sha("c"));
    for effect in [Merge, Create, Push] {
        let next = |e: &Evidence<'_>| decide(e, &dest, &remote, None, None);
        assert_eq!(next(&e), Apply(effect));
        let mut changed = e;
        changed.reviewed = Some(&previous);
        assert_eq!(next(&changed), Blocked(Block::Stale));
        changed.reviewed = Some(&candidate);
        changed.authorized = false;
        assert_eq!(next(&changed), Blocked(Block::Permission));
        remote.permitted = false;
        assert_eq!(
            decide(&e, &dest, &remote, None, None),
            Blocked(Block::Permission)
        );
        remote.permitted = true;
        if remote.pull.take().is_none() {
            remote.branch = None;
        }
    }
}
