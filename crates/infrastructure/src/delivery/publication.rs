//! Recheck a journaled action against Git and GitHub. Receipts never advance
//! the journal here. The caller observes the original destination again.
use super::{Github, NETWORK, git, line, origin, push_args, request};
use crate::publication::Publisher;
use axiom_engine::{
    delivery::publication::{Ci, Destination, Effect, Pull, PullState, Remote},
    feature::Error,
    implementation::CommitId,
};
use serde_json::{Value, json};
use std::{collections::HashSet, num::NonZeroU64, path::Path};

#[cfg(test)]
mod tests;

// Filter by head alone, so retargeting a PR or closing it cannot silently
// authorize creation of a replacement. CI is nested under the actual head
// commit, never the default branch or GitHub's provisional merge commit.
const QUERY: &str = r#"
query($owner:String!, $name:String!, $base:String!, $head:String!, $branch:String!) {
  repository(owner:$owner, name:$name) {
    nameWithOwner viewerPermission isArchived mergeCommitAllowed
    base:ref(qualifiedName:$base) {
      target { oid }
      refUpdateRule { viewerCanPush requiresLinearHistory }
    }
    branch:ref(qualifiedName:$head) {
      refUpdateRule { viewerCanPush }
      target {
        oid
        ... on Commit {
          statusCheckRollup {
            state
            contexts(first:100) {
              totalCount pageInfo { hasNextPage }
              nodes {
                __typename
                ... on CheckRun { id status conclusion }
                ... on StatusContext { id state }
              }
            }
          }
        }
      }
    }
    pullRequests(first:2, headRefName:$branch, states:[OPEN,CLOSED,MERGED]) {
      totalCount pageInfo { hasNextPage }
      nodes {
        number state isDraft headRefName headRefOid baseRefName baseRefOid
        headRepository { nameWithOwner }
        baseRepository { nameWithOwner }
        mergeable mergeStateStatus reviewDecision viewerCanMergeAsAdmin
        mergeQueue { id }
      }
    }
  }
}"#;

fn complete(connection: &Value) -> Result<&[Value], Error> {
    let nodes = connection["nodes"].as_array().ok_or(Error::Forge)?;
    if connection["pageInfo"]["hasNextPage"] != false
        || connection["totalCount"].as_u64() != Some(nodes.len() as u64)
    {
        return Err(Error::Forge);
    }
    Ok(nodes)
}

fn ci(rollup: &Value) -> Ci {
    match rollup["state"].as_str() {
        Some("ERROR" | "FAILURE") => return Ci::Failed,
        Some("PENDING" | "EXPECTED") => return Ci::Pending,
        Some("SUCCESS") => {}
        _ => return Ci::Unavailable,
    }
    // GitHub can roll skipped or neutral checks into SUCCESS. Require
    // positive evidence from every context before unattended publication.
    let Ok(nodes) = complete(&rollup["contexts"]) else {
        return Ci::Unavailable;
    };
    let mut ids = HashSet::new();
    if !nodes.is_empty()
        && nodes.iter().all(|node| {
            node["id"]
                .as_str()
                .is_some_and(|id| !id.is_empty() && ids.insert(id))
                && match node["__typename"].as_str() {
                    Some("CheckRun") => {
                        node["status"] == "COMPLETED" && node["conclusion"] == "SUCCESS"
                    }
                    Some("StatusContext") => node["state"] == "SUCCESS",
                    _ => false,
                }
        })
    {
        Ci::Passed
    } else {
        Ci::Unavailable
    }
}

fn oid(value: &Value) -> Result<CommitId, Error> {
    value
        .as_str()
        .ok_or(Error::Forge)?
        .to_owned()
        .try_into()
        .map_err(|_| Error::Forge)
}

fn repository(value: &Value, dest: &Destination) -> bool {
    value["nameWithOwner"]
        .as_str()
        .is_some_and(|s| s.eq_ignore_ascii_case(dest.target.repository()))
}

fn pull(node: &Value, dest: &Destination, base: &CommitId) -> Result<Pull, Error> {
    let state = match (node["state"].as_str(), node["isDraft"].as_bool()) {
        (Some("OPEN"), Some(false)) => PullState::Open,
        (Some("OPEN"), Some(true)) => PullState::Draft,
        (Some("CLOSED"), _) => PullState::Closed,
        (Some("MERGED"), Some(false)) => PullState::Merged,
        _ => return Err(Error::Forge),
    };
    if !repository(&node["headRepository"], dest)
        || !repository(&node["baseRepository"], dest)
        || node["headRefName"] != dest.branch()
        || node["baseRefName"] != dest.target.base()
        || (matches!(state, PullState::Open | PullState::Draft)
            && node["baseRefOid"] != base.as_str())
    {
        return Err(Error::Destination);
    }
    Ok(Pull {
        number: node["number"]
            .as_u64()
            .and_then(NonZeroU64::new)
            .ok_or(Error::Forge)?,
        head: oid(&node["headRefOid"])?,
        state,
    })
}

fn rules(repo: &Value, node: &Value) -> bool {
    let rule = &repo["base"]["refUpdateRule"];
    repo["mergeCommitAllowed"] == true
        && repo["base"].get("refUpdateRule").is_some()
        && (rule.is_null()
            || (rule["viewerCanPush"] == true && rule["requiresLinearHistory"] == false))
        && node["mergeable"] == "MERGEABLE"
        && node["mergeStateStatus"] == "CLEAN"
        && node["viewerCanMergeAsAdmin"] == false
        && node.get("mergeQueue") == Some(&Value::Null)
        && node
            .get("reviewDecision")
            .is_some_and(|v| v.is_null() || v == "APPROVED")
}

fn inspect(data: &Value, dest: &Destination) -> Result<Remote, Error> {
    let repo = &data["data"]["repository"];
    if data.get("errors").is_some() || !repository(repo, dest) {
        return Err(Error::Forge);
    }
    let base = oid(&repo["base"]["target"]["oid"])?;
    let source = repo.get("branch").ok_or(Error::Forge)?;
    let branch = (!source.is_null())
        .then(|| oid(&source["target"]["oid"]))
        .transpose()?;
    let permitted = matches!(
        repo["viewerPermission"].as_str(),
        Some("WRITE" | "MAINTAIN" | "ADMIN")
    ) && repo["isArchived"] == false
        && (source.is_null()
            || source
                .get("refUpdateRule")
                .is_some_and(|rule| rule.is_null() || rule["viewerCanPush"] == true));
    // A previous lease may legitimately point to an older commit. Its CI
    // and rule state provide no evidence for the new candidate.
    let current = branch.as_ref() == Some(&dest.head);
    let status = if current {
        ci(&source["target"]["statusCheckRollup"])
    } else {
        Ci::Unavailable
    };
    let (pull, rules_pass) = match complete(&repo["pullRequests"])? {
        [] => (None, false),
        [node] => {
            let pull = pull(node, dest, &base)?;
            let ready = current
                && base == dest.base
                && pull.state == PullState::Open
                && pull.head == dest.head
                && rules(repo, node);
            (Some(pull), ready)
        }
        _ => return Err(Error::Destination),
    };
    Ok(Remote {
        base,
        branch,
        pull,
        ci: status,
        permitted,
        rules_pass,
    })
}

fn verify_refs(bytes: &[u8], dest: &Destination, remote: &Remote) -> Result<(), Error> {
    let mut refs = vec![format!(
        "{}\trefs/heads/{}",
        remote.base,
        dest.target.base()
    )];
    if let Some(head) = &remote.branch {
        refs.push(format!("{head}\trefs/heads/{}", dest.branch()));
    }
    refs.sort();
    let mut rows: Vec<_> = std::str::from_utf8(bytes)
        .map_err(|_| Error::Forge)?
        .lines()
        .collect();
    rows.sort_unstable();
    if rows != refs {
        return Err(Error::Destination);
    }
    Ok(())
}

async fn local(root: &Path, dest: &Destination) -> Result<(), Error> {
    let base = format!("refs/heads/{}", dest.target.base());
    if line(root, &["show-ref", "--verify", "--hash", &base]).await? != dest.base.as_str() {
        return Err(Error::Stale);
    }
    git(
        root,
        &[
            "merge-base",
            "--is-ancestor",
            dest.base.as_str(),
            dest.head.as_str(),
        ],
    )
    .await
    .map_err(|_| Error::InvalidCandidate)?;
    Ok(())
}

#[derive(Debug, PartialEq)]
enum Action {
    Push {
        lease: String,
        refspec: String,
    },
    Api {
        method: &'static str,
        endpoint: String,
        body: Value,
    },
}

fn prepare(dest: &Destination, before: &Remote, effect: Effect) -> Result<Action, Error> {
    if !before.permitted || before.base != dest.base {
        return Err(Error::Stale);
    }
    let slug = dest.target.repository();
    let pushed = before.branch.as_ref() == Some(&dest.head);
    let ready = pushed && before.ci == Ci::Passed;
    let open = before
        .pull
        .as_ref()
        .filter(|p| p.state == PullState::Open && Some(&p.head) == before.branch.as_ref());
    match effect {
        Effect::Push if !pushed && (before.pull.is_none() || open.is_some()) => {
            let branch = format!("refs/heads/{}", dest.branch());
            let expected = before.branch.as_ref().map_or("", CommitId::as_str);
            Ok(Action::Push {
                lease: format!("--force-with-lease={branch}:{expected}"),
                refspec: format!("{}:{branch}", dest.head),
            })
        }
        Effect::Create if ready && before.pull.is_none() => Ok(Action::Api {
            method: "POST",
            endpoint: format!("repos/{slug}/pulls"),
            body: json!({
                "title": dest.target.title(),
                "head": dest.branch(),
                "base": dest.target.base(),
                "body": format!("Axiom candidate `{}` on base `{}`.", dest.head, dest.base),
                "draft": false
            }),
        }),
        Effect::Merge if ready && before.rules_pass => {
            let number = open.ok_or(Error::Destination)?.number;
            Ok(Action::Api {
                method: "PUT",
                endpoint: format!("repos/{slug}/pulls/{number}/merge"),
                body: json!({"sha": dest.head, "merge_method":"merge"}),
            })
        }
        _ => Err(Error::Destination),
    }
}

impl<'a> Publisher<crate::publication::Grant<'a>> for Github {
    async fn observe(&self, root: &Path, dest: &Destination) -> Result<Remote, Error> {
        if dest.target.base() == dest.branch() || dest.base == dest.head {
            return Err(Error::Destination);
        }
        let slug = dest.target.repository();
        let url = origin(root, slug).await?;
        let (owner, name) = slug.split_once('/').ok_or(Error::Destination)?;
        let base = format!("refs/heads/{}", dest.target.base());
        let head = format!("refs/heads/{}", dest.branch());
        let query = json!({"query": QUERY, "variables": {
            "owner":owner, "name":name, "base":base, "head":head, "branch":dest.branch()
        }});
        let mut args = NETWORK.to_vec();
        args.extend(["ls-remote", "--refs", &url, &base, &head]);
        let (refs, data) = tokio::try_join!(
            git(root, &args),
            request(
                root,
                "POST",
                "graphql",
                &[],
                Some(query.to_string().into_bytes())
            )
        )?;
        let remote = inspect(&data, dest)?;
        verify_refs(&refs, dest, &remote)?;
        Ok(remote)
    }

    async fn apply(&self, grant: crate::publication::Grant<'_>) -> Result<(), Error> {
        let root = grant.root();
        let dest = grant.destination();
        let before = grant.before();
        let effect = grant.effect();
        let action = prepare(dest, before, effect)?;
        let url = origin(root, dest.target.repository()).await?;
        dispatch_current(
            before,
            async {
                local(root, dest).await?;
                grant.recheck().await
            },
            self.observe(root, dest),
            async {
                match action {
                    Action::Push { lease, refspec } => {
                        git(root, &push_args(&url, &lease, &refspec))
                            .await
                            .map(|_| ())
                    }
                    Action::Api {
                        method,
                        endpoint,
                        body,
                    } => request(
                        root,
                        method,
                        &endpoint,
                        &[],
                        Some(body.to_string().into_bytes()),
                    )
                    .await
                    .map(|_| ()),
                }
            },
        )
        .await
    }
}

// Poll the final read only after the potentially expensive local rebuild.
// Creation accepts a branch name, so recheck its exact head immediately
// before polling the write. Only a dispatched write can be uncertain.
async fn dispatch_current(
    before: &Remote,
    rebuild: impl Future<Output = Result<(), Error>>,
    read: impl Future<Output = Result<Remote, Error>>,
    write: impl Future<Output = Result<(), Error>>,
) -> Result<(), Error> {
    rebuild.await?;
    if read.await? != *before {
        return Err(Error::Stale);
    }
    write.await.map_err(|_| Error::Uncertain)
}
