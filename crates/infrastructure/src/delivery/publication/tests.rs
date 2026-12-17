use super::*;
use axiom_engine::{
    delivery::Target,
    ids::{RepositoryId, RunId},
};

fn destination() -> Destination {
    Destination {
        run: RunId::new(),
        repository: RepositoryId::new(),
        target: Target::parse("Org/Project", "release/main", "Reviewed update")
            .unwrap()
            .with_note("private notes")
            .unwrap(),
        base: "a".repeat(40).try_into().unwrap(),
        head: "b".repeat(40).try_into().unwrap(),
    }
}

fn connection(nodes: Vec<Value>) -> Value {
    json!({"nodes":nodes, "totalCount":nodes.len(), "pageInfo":{"hasNextPage":false}})
}

fn fixture(dest: &Destination) -> Value {
    let identity = json!({"nameWithOwner": "org/project"});
    let pr = json!({
        "number": 43, "state":"OPEN", "isDraft": false,
        "headRefName":dest.branch(), "headRefOid":dest.head,
        "baseRefName":dest.target.base(), "baseRefOid":dest.base,
        "headRepository":identity, "baseRepository":identity,
        "viewerCanMergeAsAdmin":false, "mergeQueue":null, "mergeable":"MERGEABLE",
        "mergeStateStatus":"CLEAN", "reviewDecision": "APPROVED"
    });
    let contexts = connection(vec![
        json!({"__typename":"CheckRun", "id":"a", "status":"COMPLETED","conclusion":"SUCCESS"}),
        json!({"__typename":"StatusContext", "id":"b", "state":"SUCCESS"}),
    ]);
    json!({"data":{"repository":{
        "nameWithOwner":"org/project", "isArchived":false, "viewerPermission":"WRITE",
        "mergeCommitAllowed":true,
        "base":{"target":{"oid":dest.base},"refUpdateRule":null},
        "branch":{"refUpdateRule":null, "target":{
            "oid":dest.head, "statusCheckRollup":{"state":"SUCCESS","contexts":contexts}
        }},
        "pullRequests":connection(vec![pr])
    }}})
}

#[test]
fn current_commit_requires_a_complete_set_of_successful_checks() {
    let dest = destination();
    let data = fixture(&dest);
    let rollup = &data["data"]["repository"]["branch"]["target"]["statusCheckRollup"];
    assert_eq!(ci(rollup), Ci::Passed);
    assert_eq!(ci(&json!({"state":"PENDING"})), Ci::Pending);
    assert_eq!(ci(&json!({"state":"FAILURE"})), Ci::Failed);
    assert_eq!(ci(&Value::Null), Ci::Unavailable);
    for (field, value) in [
        ("/contexts", connection(vec![])),
        ("/contexts/totalCount", json!(101)),
        ("/contexts/pageInfo/hasNextPage", json!(true)),
        ("/contexts/nodes/0/conclusion", json!("SKIPPED")),
        ("/contexts/nodes/0/status", json!("QUEUED")),
        ("/contexts/nodes/1/id", json!("a")),
        ("/contexts/nodes/1/state", json!("ERROR")),
        ("/contexts/nodes/1/__typename", json!("NewKind")),
        ("/contexts/nodes/1", Value::Null),
    ] {
        let mut bad = rollup.clone();
        *bad.pointer_mut(field).unwrap() = value;
        assert_eq!(ci(&bad), Ci::Unavailable, "{field}");
    }
}

#[test]
fn no_fork_retargeting_ambiguous_or_partial_results() {
    let dest = destination();
    let data = fixture(&dest);
    let node = &data["data"]["repository"]["pullRequests"]["nodes"][0];
    for field in [
        "/baseRepository/nameWithOwner",
        "/headRepository/nameWithOwner",
        "/baseRefName",
        "/headRefName",
        "/baseRefOid",
        "/number",
    ] {
        let mut bad = data.clone();
        *bad["data"]["repository"]["pullRequests"]["nodes"][0]
            .pointer_mut(field)
            .unwrap() = json!("other/name");
        assert!(inspect(&bad, &dest).is_err(), "{field}");
    }
    let mut bad = data.clone();
    bad["data"]["repository"]["pullRequests"] = connection(vec![node.clone(), node.clone()]);
    assert_eq!(inspect(&bad, &dest), Err(Error::Destination));
    bad["data"]["repository"]["pullRequests"] = connection(vec![]);
    bad["data"]["repository"]["pullRequests"]["totalCount"] = json!(1);
    assert_eq!(inspect(&bad, &dest), Err(Error::Forge));
    let mut partial = data;
    partial["errors"] = json!([{"message":"no access"}]);
    assert_eq!(inspect(&partial, &dest), Err(Error::Forge));
}

#[test]
fn merge_binds_the_original_number_and_head_without_overrides() {
    let dest = destination();
    let data = fixture(&dest);
    let before = inspect(&data, &dest).unwrap();
    assert_eq!(
        prepare(&dest, &before, Effect::Merge),
        Ok(Action::Api {
            method: "PUT",
            endpoint: "repos/Org/Project/pulls/43/merge".into(),
            body: json!({"sha":dest.head,"merge_method":"merge"}),
        })
    );
    assert!(prepare(&dest, &before, Effect::Create).is_err());
    for (field, value) in [
        ("/viewerPermission", json!("READ")),
        ("/isArchived", json!(true)),
        ("/branch/refUpdateRule", json!({"viewerCanPush":false})),
        (
            "/base/refUpdateRule",
            json!({"viewerCanPush":true,"requiresLinearHistory":true}),
        ),
        ("/mergeCommitAllowed", json!(false)),
        ("/pullRequests/nodes/0/mergeStateStatus", json!("UNSTABLE")),
        ("/pullRequests/nodes/0/mergeable", json!("UNKNOWN")),
        ("/pullRequests/nodes/0/viewerCanMergeAsAdmin", json!(true)),
        (
            "/pullRequests/nodes/0/reviewDecision",
            json!("CHANGES_REQUESTED"),
        ),
        ("/pullRequests/nodes/0/mergeQueue", json!({"id":"queue"})),
        ("/pullRequests/nodes/0/isDraft", json!(true)),
        ("/pullRequests/nodes/0/state", json!("CLOSED")),
        ("/pullRequests/nodes/0/headRefOid", json!("d".repeat(40))),
        ("/branch/target/oid", json!("d".repeat(40))),
    ] {
        let mut bad = data.clone();
        *bad["data"]["repository"].pointer_mut(field).unwrap() = value;
        let observed = inspect(&bad, &dest).unwrap();
        assert!(prepare(&dest, &observed, Effect::Merge).is_err(), "{field}");
        assert!(
            prepare(&dest, &observed, Effect::Create).is_err(),
            "{field}"
        );
    }
}

#[test]
fn publication_sends_only_approved_information_and_leases_one_branch() {
    let dest = destination();
    let mut data = fixture(&dest);
    data["data"]["repository"]["pullRequests"] = connection(vec![]);
    let before = inspect(&data, &dest).unwrap();
    let Action::Api {
        method,
        endpoint,
        body,
    } = prepare(&dest, &before, Effect::Create).unwrap()
    else {
        panic!()
    };
    assert_eq!(method, "POST");
    assert_eq!(endpoint, "repos/Org/Project/pulls");
    assert_eq!(body["draft"], false);
    assert_eq!(body["title"], dest.target.title());
    assert_eq!(body["head"], dest.branch());
    assert!(!body.to_string().contains("private"));
    for branch in [None, Some("c".repeat(40).try_into().unwrap())] {
        let remote = Remote {
            branch: branch.clone(),
            ci: Ci::Unavailable,
            ..before.clone()
        };
        let name = format!("refs/heads/{}", dest.branch());
        let old = branch.as_ref().map_or("", CommitId::as_str);
        assert_eq!(
            prepare(&dest, &remote, Effect::Push),
            Ok(Action::Push {
                lease: format!("--force-with-lease={name}:{old}"),
                refspec: format!("{}:{name}", dest.head)
            })
        );
        assert!(prepare(&dest, &remote, Effect::Create).is_err());
    }
}

#[test]
fn require_consistent_git_and_api_refs_including_after_branch_deletion() {
    let dest = destination();
    let mut data = fixture(&dest);
    let before = inspect(&data, &dest).unwrap();
    let refs = format!(
        "{}\trefs/heads/{}\n{}\trefs/heads/{}\n",
        dest.base,
        dest.target.base(),
        dest.head,
        dest.branch()
    );
    verify_refs(refs.as_bytes(), &dest, &before).unwrap();
    let mut stale = data.clone();
    stale["data"]["repository"]["branch"]["target"]["oid"] = json!("d".repeat(40));
    let observed = inspect(&stale, &dest).unwrap();
    assert_eq!(observed.ci, Ci::Unavailable);
    assert!(!observed.rules_pass);
    let moved = refs.replace(dest.head.as_str(), &"d".repeat(40));
    assert_eq!(
        verify_refs(moved.as_bytes(), &dest, &before),
        Err(Error::Destination)
    );
    data["data"]["repository"]["branch"] = Value::Null;
    data["data"]["repository"]["base"]["target"]["oid"] = json!("c".repeat(40));
    data["data"]["repository"]["pullRequests"]["nodes"][0]["state"] = json!("MERGED");
    let after = inspect(&data, &dest).unwrap();
    assert_eq!(after.ci, Ci::Unavailable);
    assert_eq!(after.pull.as_ref().unwrap().state, PullState::Merged);
    let base = format!("{}\trefs/heads/{}\n", after.base, dest.target.base());
    verify_refs(base.as_bytes(), &dest, &after).unwrap();
    assert!(verify_refs(refs.as_bytes(), &dest, &after).is_err());
}

#[tokio::test]
async fn pin_uses_original_branch_and_objects_without_touching_a_dirty_checkout() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("repo è");
    std::fs::create_dir(&root).unwrap();
    let mut dest = destination();
    git(&root, &["init", "-b", dest.target.base()])
        .await
        .unwrap();
    let commit = [
        "-c",
        "user.name=Axiom",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "--allow-empty",
        "--no-gpg-sign",
        "-m",
        "fixture",
    ];
    git(&root, &commit).await.unwrap();
    dest.base = super::super::head(&root).await.unwrap().try_into().unwrap();
    git(&root, &["checkout", "-b", "other"]).await.unwrap();
    git(&root, &commit).await.unwrap();
    dest.head = super::super::head(&root).await.unwrap().try_into().unwrap();
    std::fs::write(root.join("dirty"), b"mine").unwrap();
    local(&root, &dest).await.unwrap();
    git(&root, &["branch", "-f", dest.target.base(), "HEAD"])
        .await
        .unwrap();
    assert_eq!(local(&root, &dest).await, Err(Error::Stale));
    assert_eq!(std::fs::read(root.join("dirty")).unwrap(), b"mine");
}

#[tokio::test]
async fn head_moving_during_local_reconstruction_prevents_the_create_post() {
    use std::cell::Cell;
    let dest = destination();
    let mut before = inspect(&fixture(&dest), &dest).unwrap();
    before.pull = None;
    let Action::Api { method: "POST", .. } = prepare(&dest, &before, Effect::Create).unwrap()
    else {
        panic!("expected PR creation");
    };
    for moved in [true, false] {
        let rebuilt = Cell::new(false);
        let posts = Cell::new(0);
        let result = crate::publication::dispatch_current(
            &before,
            async {
                tokio::task::yield_now().await;
                rebuilt.set(true);
                Ok(())
            },
            async {
                assert!(rebuilt.get());
                let mut current = before.clone();
                if moved {
                    current.branch = Some("c".repeat(40).try_into().unwrap());
                }
                Ok(current)
            },
            async { Ok(()) },
            async {
                posts.set(posts.get() + 1);
                Ok(())
            },
        )
        .await;
        assert_eq!(result, if moved { Err(Error::Stale) } else { Ok(()) });
        assert_eq!(posts.get(), usize::from(!moved));
    }
}
