//! GitHub.com delivery for standalone drafts and reviewed graph publication.
mod publication;

use crate::git::{OwnedChild, executable, git, head, line, local_command};
use axiom_engine::{
    delivery::{Delivery, Forge, Remote, State},
    feature::{Error, Run},
};
use serde_json::{Value, json};
use std::{
    num::NonZeroU64,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::timeout,
};

pub struct Github;

async fn tool(dir: &Path, name: &str) -> Result<PathBuf, Error> {
    executable(dir, name).await.ok_or(Error::Forge)
}

// Check raw URLs as well as Git's effective values. An insteadOf rule can
// redirect an apparently correct URL, and pushurl may list several destinations.
async fn origin(dir: &Path, slug: &str) -> Result<String, Error> {
    let raw = git(
        dir,
        &[
            "config",
            "--null",
            "--get-regexp",
            r"^(remote\.origin\.(url|pushurl|vcs|uploadpack|receivepack|mirror)|url\..*\.(insteadof|pushinsteadof))$",
        ],
    )
    .await
    .map_err(|_| Error::Destination)?;
    let canonical = format!("https://github.com/{slug}");
    let (mut fetch, mut push) = (None, None);
    let mut rewrites = Vec::new();
    for row in std::str::from_utf8(&raw)
        .map_err(|_| Error::Destination)?
        .split_terminator('\0')
    {
        let (key, url) = row.split_once('\n').ok_or(Error::Destination)?;
        if key.starts_with("url.") {
            rewrites.push(url);
            continue;
        }
        if !url
            .strip_suffix(".git")
            .unwrap_or(url)
            .eq_ignore_ascii_case(&canonical)
        {
            return Err(Error::Destination);
        }
        match key {
            "remote.origin.url" if fetch.is_none() => fetch = Some(url),
            "remote.origin.pushurl" if push.is_none() => push = Some(url),
            _ => return Err(Error::Destination),
        }
    }
    let fetch = fetch.ok_or(Error::Destination)?;
    let push = push.unwrap_or(fetch);
    // An explicit origin.pushurl masks pushInsteadOf for the alias but not for
    // a literal URL. Refuse matching rules for either form before returning it.
    if rewrites
        .iter()
        .any(|prefix| fetch.starts_with(prefix) || push.starts_with(prefix))
        || line(dir, &["remote", "get-url", "--all", "origin"])
            .await
            .map_err(|_| Error::Forge)?
            != fetch
        || line(dir, &["remote", "get-url", "--push", "--all", "origin"])
            .await
            .map_err(|_| Error::Forge)?
            != push
    {
        return Err(Error::Destination);
    }
    Ok(push.to_owned())
}

fn refs(bytes: &[u8], run: &Run, delivery: &Delivery) -> Result<Remote, Error> {
    let mut base = false;
    let mut head = false;
    for row in std::str::from_utf8(bytes)
        .map_err(|_| Error::Forge)?
        .lines()
    {
        let (sha, name) = row.split_once('\t').ok_or(Error::Forge)?;
        let branch = name.strip_prefix("refs/heads/").ok_or(Error::Destination)?;
        if !base && branch == delivery.target.base() && sha == run.base {
            base = true;
        } else if !head && branch == run.branch && sha == delivery.head.as_str() {
            head = true;
        } else {
            return Err(Error::Destination);
        }
    }
    if !base {
        return Err(Error::Destination);
    }
    Ok(if head {
        Remote::Pushed
    } else {
        Remote::Missing
    })
}

fn pull(data: &Value, run: &Run, delivery: &Delivery) -> Result<Remote, Error> {
    let number = data["number"]
        .as_u64()
        .and_then(NonZeroU64::new)
        .ok_or(Error::Forge)?;
    let slug = delivery.target.repository();
    let matches_repo = |side: &str| {
        data[side]["repo"]["full_name"]
            .as_str()
            .is_some_and(|repo| repo.eq_ignore_ascii_case(slug))
    };
    let body = data["body"].as_str().ok_or(Error::Forge)?;
    if !matches_repo("head")
        || !matches_repo("base")
        || data["head"]["ref"] != run.branch
        || data["head"]["sha"] != delivery.head.as_str()
        || data["base"]["ref"] != delivery.target.base()
        || data["base"]["sha"] != run.base
        || data["state"] != "open"
        || data["draft"] != true
        || data["title"] != delivery.target.title()
        || body.replace("\r\n", "\n") != delivery.body(run)?.replace("\r\n", "\n")
        || !data["html_url"].as_str().is_some_and(|url| {
            url.eq_ignore_ascii_case(&format!("https://github.com/{slug}/pull/{number}"))
        })
        || matches!(delivery.state, State::Open(saved) if saved != number)
    {
        return Err(Error::Destination);
    }
    Ok(Remote::Open(number))
}

fn reconcile(
    remote: Remote,
    response: &Value,
    run: &Run,
    delivery: &Delivery,
) -> Result<Remote, Error> {
    match response.as_array().ok_or(Error::Forge)?.as_slice() {
        [] if !matches!(delivery.state, State::Open(_)) => Ok(remote),
        [pr] if remote == Remote::Pushed => pull(pr, run, delivery),
        _ => Err(Error::Destination),
    }
}

async fn api(run: &Run, delivery: &Delivery, input: Option<Vec<u8>>) -> Result<Value, Error> {
    let slug = delivery.target.repository();
    let (owner, _) = slug.split_once('/').ok_or(Error::Destination)?;
    // Two results already establish ambiguity. Include closed PRs so a
    // closed operation can never authorize a replacement.
    let head = format!("head={owner}:{}", run.branch);
    let list = ["-f", "state=all", "-f", &head, "-f", "per_page=2"];
    let (method, args) = if input.is_some() {
        ("POST", &[][..])
    } else {
        ("GET", &list[..])
    };
    request(
        &run.path,
        method,
        &format!("repos/{slug}/pulls"),
        args,
        input,
    )
    .await
}

async fn request(
    dir: &Path,
    method: &str,
    endpoint: &str,
    args: &[&str],
    input: Option<Vec<u8>>,
) -> Result<Value, Error> {
    let gh = tool(dir, "gh").await?;
    let mut command = local_command(dir, &gh);
    command
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env_remove("GH_DEBUG")
        .env_remove("GH_FORCE_TTY")
        .env_remove("GH_PAGER")
        .stderr(Stdio::null())
        .args([
            "api",
            "--hostname",
            "github.com",
            "--method",
            method,
            endpoint,
        ])
        .args(args);
    if input.is_some() {
        command.args(["--input", "-"]).stdin(Stdio::piped());
    }
    let mut child = OwnedChild::spawn(command).map_err(|_| Error::Forge)?;
    let stdout = child.0.stdout().take().ok_or(Error::Forge)?;
    let stdin = child.0.stdin().take();
    let result = timeout(Duration::from_secs(60), async {
        const LIMIT: u64 = 1024 * 1024;
        let mut bytes = Vec::new();
        let write = async move {
            if let Some(data) = input {
                stdin
                    .ok_or(Error::Forge)?
                    .write_all(&data)
                    .await
                    .map_err(|_| Error::Forge)?;
            }
            Ok(())
        };
        let read = async {
            stdout
                .take(LIMIT + 1)
                .read_to_end(&mut bytes)
                .await
                .map_err(|_| Error::Forge)?;
            if bytes.len() as u64 > LIMIT {
                return Err(Error::Forge);
            }
            Ok(())
        };
        tokio::try_join!(write, read)?;
        if !child.0.wait().await.map_err(|_| Error::Forge)?.success() {
            return Err(Error::Forge);
        }
        serde_json::from_slice(&bytes).map_err(|_| Error::Forge)
    })
    .await
    .unwrap_or(Err(Error::Forge));
    if result.is_err() {
        child.stop().await;
    }
    result
}

const NETWORK: &[&str] = &[
    "-c",
    "protocol.allow=never",
    "-c",
    "protocol.https.allow=always",
    "-c",
    "http.followRedirects=false",
    "-c",
    "credential.interactive=false",
];

fn authorize(run: &Run, delivery: &Delivery, state: State) -> Result<(), Error> {
    if run.delivery.as_ref() != Some(delivery)
        || delivery.state != state
        || run.verified_head() != Some(&delivery.head)
    {
        return Err(Error::InvalidCandidate);
    }
    Ok(())
}

async fn recheck(run: &Run, delivery: &Delivery) -> Result<String, Error> {
    if head(&run.path).await? != delivery.head.as_str()
        || line(&run.path, &["symbolic-ref", "HEAD"]).await? != format!("refs/heads/{}", run.branch)
    {
        return Err(Error::InvalidCandidate);
    }
    origin(&run.path, delivery.target.repository()).await
}

fn push_args<'a>(url: &'a str, lease: &'a str, refspec: &'a str) -> Vec<&'a str> {
    let mut args = NETWORK.to_vec();
    args.extend([
        "-c",
        "push.pushOption=",
        "push",
        "--no-verify",
        "--no-signed",
        "--no-follow-tags",
        "--recurse-submodules=no",
        lease,
        url,
        refspec,
    ]);
    args
}

impl Forge for Github {
    async fn inspect(&self, run: &Run, delivery: &Delivery) -> Result<Remote, Error> {
        if run.branch != format!("axiom/{}", run.id) || run.branch == delivery.target.base() {
            return Err(Error::Destination);
        }
        tool(&run.path, "git").await?;
        let url = origin(&run.path, delivery.target.repository()).await?;
        let base = format!("refs/heads/{}", delivery.target.base());
        let head = format!("refs/heads/{}", run.branch);
        let mut args = NETWORK.to_vec();
        args.extend(["ls-remote", "--refs", &url, &base, &head]);
        let remote = refs(
            &git(&run.path, &args).await.map_err(|_| Error::Forge)?,
            run,
            delivery,
        )?;
        reconcile(remote, &api(run, delivery, None).await?, run, delivery)
    }

    async fn push(&self, run: &Run, delivery: &Delivery) -> Result<(), Error> {
        authorize(run, delivery, State::Pushing)?;
        if self.inspect(run, delivery).await? != Remote::Missing {
            return Err(Error::Destination);
        }
        let url = recheck(run, delivery).await?;
        let branch = format!("refs/heads/{}", run.branch);
        // An explicitly empty expected value admits creation only, even when
        // another writer races the preceding inspection.
        let lease = format!("--force-with-lease={branch}:");
        let refspec = format!("{}:{branch}", delivery.head);
        let args = push_args(&url, &lease, &refspec);
        git(&run.path, &args)
            .await
            .map(|_| ())
            .map_err(|_| Error::Uncertain)
    }

    async fn create(&self, run: &Run, delivery: &Delivery) -> Result<(), Error> {
        authorize(run, delivery, State::Creating)?;
        if self.inspect(run, delivery).await? != Remote::Pushed {
            return Err(Error::Destination);
        }
        recheck(run, delivery).await?;
        let data = json!({
            "title": delivery.target.title(),
            "base": delivery.target.base(),
            "head": run.branch,
            "body": delivery.body(run)?,
            "draft": true
        });
        let response = api(run, delivery, Some(data.to_string().into_bytes()))
            .await
            .map_err(|_| Error::Uncertain)?;
        pull(&response, run, delivery)
            .map(|_| ())
            .map_err(|_| Error::Uncertain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axiom_engine::{
        clarification::Profile,
        delivery::Target,
        feature::Phase,
        implementation::{Candidate, Evidence, Implementation, Request, Stage},
    };

    const SLUG: &str = "Owner/repo";
    const URL: &str = "https://github.com/Owner/repo.git";

    fn fixture() -> (Run, Delivery) {
        let delivery = Delivery {
            target: Target::parse(SLUG, "release/test", "Include both dates").unwrap(),
            head: "b".repeat(40).try_into().unwrap(),
            state: State::Creating,
        };
        let mut run = Run {
            id: "c42b1859-0440-4b13-bfed-91103e9c47d3".parse().unwrap(),
            profile: Profile::LocalCodex,
            revision: 1,
            repository: "repo".into(),
            base: "a".repeat(40),
            branch: "axiom/test".into(),
            path: "worker".into(),
            phase: Phase::Bound,
            cancelled: false,
            project: None,
            binding: None,
            prompt_bytes: None,
            implementation: None,
            delivery: Some(delivery.clone()),
        };
        run.implementation = Some(Implementation {
            request: Request {
                brief: "private".into(),
                criteria: "Both dates".into(),
                command: "private".into(),
                repair_defects: vec![],
            },
            candidate: Some(Candidate {
                sha: delivery.head.clone(),
                files: vec![],
                diff: String::new(),
            }),
            evidence: Some(Evidence {
                directory: run.check_path(),
                checkout_changed: false,
                exit: Some(0),
                duration_ms: 10,
                output: "private".into(),
            }),
            stage: Stage::Passed,
        });
        (run, delivery)
    }

    #[tokio::test]
    async fn absent_launchers_and_unapproved_effects_fail_before_network() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["git", "gh"] {
            let path = dir.path().join(name);
            assert_eq!(
                tool(dir.path(), path.to_str().unwrap()).await,
                Err(Error::Forge)
            );
        }
        let (run, delivery) = fixture();
        assert_eq!(
            Github.push(&run, &delivery).await,
            Err(Error::InvalidCandidate)
        );
        assert_eq!(
            Github.create(&run, &delivery).await,
            Err(Error::InvalidCandidate)
        );
    }

    #[tokio::test]
    async fn match_single_raw_and_effective_urls_for_both_directions() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        git(dir, &["init", "--quiet"]).await.unwrap();
        git(dir, &["config", "remote.origin.url", URL])
            .await
            .unwrap();
        origin(dir, SLUG).await.unwrap();
        assert_eq!(origin(dir, "Other/repo").await, Err(Error::Destination));
        git(
            dir,
            &[
                "config",
                "url.https://else.invalid/.pushInsteadOf",
                "https://github.com/",
            ],
        )
        .await
        .unwrap();
        assert_eq!(origin(dir, SLUG).await, Err(Error::Destination));
        git(dir, &["config", "remote.origin.pushurl", URL])
            .await
            .unwrap();
        assert_eq!(origin(dir, SLUG).await, Err(Error::Destination));
        git(
            dir,
            &[
                "config",
                "--unset-all",
                "url.https://else.invalid/.pushInsteadOf",
            ],
        )
        .await
        .unwrap();
        assert_eq!(origin(dir, SLUG).await.unwrap(), URL);
        git(dir, &["config", "--add", "remote.origin.pushurl", URL])
            .await
            .unwrap();
        assert_eq!(origin(dir, SLUG).await, Err(Error::Destination));
        git(dir, &["config", "--unset-all", "remote.origin.pushurl"])
            .await
            .unwrap();
        git(
            dir,
            &[
                "config",
                "url.https://else.invalid/.insteadOf",
                "https://github.com/",
            ],
        )
        .await
        .unwrap();
        assert_eq!(origin(dir, SLUG).await, Err(Error::Destination));
    }

    #[tokio::test]
    async fn changing_origin_cannot_retarget_a_prepared_push() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        git(dir, &["init", "--quiet"]).await.unwrap();
        git(dir, &["config", "remote.origin.url", URL])
            .await
            .unwrap();
        let approved = origin(dir, SLUG).await.unwrap();
        git(
            dir,
            &[
                "config",
                "remote.origin.url",
                "https://github.com/Other/repo.git",
            ],
        )
        .await
        .unwrap();
        let args = push_args(
            &approved,
            "--force-with-lease=refs/heads/axiom/test:",
            "sha:refs/heads/axiom/test",
        );
        assert!(!args.contains(&"origin"));
        let target = args[args.len() - 2];
        assert_eq!(
            line(dir, &["ls-remote", "--get-url", target])
                .await
                .unwrap(),
            URL
        );
        assert_eq!(origin(dir, SLUG).await, Err(Error::Destination));
    }

    #[test]
    fn pending_v4_delivery_without_notes_preserves_its_original_identity() {
        let (run, delivery) = fixture();
        let mut saved = serde_json::to_value(&run).unwrap();
        saved["delivery"]["target"]
            .as_object_mut()
            .unwrap()
            .remove("note");
        let recovered: Run = serde_json::from_value(saved).unwrap();
        assert_eq!(recovered.delivery.as_ref(), Some(&delivery));
        assert_eq!(
            delivery.body(&recovered).unwrap(),
            delivery.body(&run).unwrap()
        );
        assert!(!recovered.permits_replacement());
    }

    #[test]
    fn require_exact_remote_base_and_optional_matching_head() {
        let (run, delivery) = fixture();
        let base = format!("{}\trefs/heads/release/test\n", run.base);
        let head = format!("{}\trefs/heads/{}\n", delivery.head, run.branch);
        let inspect = |data: &str| refs(data.as_bytes(), &run, &delivery);
        assert_eq!(inspect(&base), Ok(Remote::Missing));
        assert_eq!(inspect(&format!("{head}{base}")), Ok(Remote::Pushed));
        for data in [
            head.clone(),
            format!("{base}{base}"),
            base.replace('a', "c"),
            format!("{base}{}", head.replace('b', "c")),
        ] {
            assert_eq!(inspect(&data), Err(Error::Destination));
        }
        assert_eq!(inspect("truncated"), Err(Error::Forge));
    }

    #[test]
    fn require_one_matching_open_draft_including_the_public_evidence() {
        let (run, delivery) = fixture();
        let pr = json!({
            "number": 17, "draft": true, "state": "open",
            "html_url": "https://github.com/Owner/repo/pull/17",
            "title": delivery.target.title(),
            "body": delivery.body(&run).unwrap().replace('\n', "\r\n"),
            "head": {"repo":{"full_name":SLUG},"sha":delivery.head.as_str(),"ref":run.branch},
            "base": {"repo":{"full_name":SLUG},"sha":run.base,"ref":delivery.target.base()}
        });
        let inspect = |response: Value| reconcile(Remote::Pushed, &response, &run, &delivery);
        assert_eq!(inspect(json!([])), Ok(Remote::Pushed));
        assert_eq!(
            inspect(json!([pr])),
            Ok(Remote::Open(NonZeroU64::new(17).unwrap()))
        );
        let mut zero = pr.clone();
        zero["number"] = json!(0);
        assert_eq!(inspect(json!([zero])), Err(Error::Forge));
        // A successful POST receipt is insufficient when the subsequent Git
        // readback finds a different commit on the same head ref.
        let moved = format!(
            "{}\trefs/heads/release/test\n{}\trefs/heads/{}\n",
            run.base,
            "c".repeat(40),
            run.branch
        );
        let readback = refs(moved.as_bytes(), &run, &delivery)
            .and_then(|remote| reconcile(remote, &json!([pr]), &run, &delivery));
        assert_eq!(readback, Err(Error::Destination));
        assert_eq!(inspect(json!([pr, pr])), Err(Error::Destination));
        assert_eq!(inspect(json!({})), Err(Error::Forge));
        assert_eq!(
            reconcile(Remote::Missing, &json!([pr]), &run, &delivery),
            Err(Error::Destination)
        );
        for field in [
            "/base/ref",
            "/base/sha",
            "/base/repo/full_name",
            "/head/ref",
            "/head/sha",
            "/head/repo/full_name",
            "/title",
            "/body",
            "/state",
            "/draft",
            "/html_url",
        ] {
            let mut other = pr.clone();
            *other.pointer_mut(field).unwrap() = json!("closed");
            assert_eq!(inspect(json!([other])), Err(Error::Destination), "{field}");
        }
    }
}
