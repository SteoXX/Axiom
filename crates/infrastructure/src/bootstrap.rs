//! Local product effects. The caller must persist each intent before entry.
//! Observation functions never create, retry, repair or clean up a checkout.
use crate::git;
use axiom_engine::{ids::OperationId, implementation::CommitId, product::Error};
use std::path::Path;
use tokio::{fs, io::AsyncWriteExt};

const RECEIPT: &str = ".git/axiom-product";

async fn command(dir: &Path, args: &[&str]) -> Result<Vec<u8>, Error> {
    git::isolated_git(dir, args).await.map_err(|e| match e {
        axiom_engine::feature::Error::Uncertain => Error::Uncertain,
        _ => Error::Unavailable,
    })
}

async fn exact_dir(path: &Path) -> Result<(), Error> {
    if !path.is_absolute()
        || path.to_str().is_none()
        || git::canonical(path)
            .await
            .map_err(|_| Error::Stale)?
            .as_os_str()
            != path.as_os_str()
        || !fs::metadata(path).await.map_err(|_| Error::Stale)?.is_dir()
    {
        return Err(Error::Denied);
    }
    Ok(())
}

pub async fn verify_empty(directory: &Path, profile: &Path) -> Result<(), Error> {
    exact_dir(directory).await?;
    let profile = git::canonical(profile).await.map_err(|_| Error::Stale)?;
    if directory.starts_with(&profile)
        || profile.starts_with(directory)
        || fs::read_dir(directory)
            .await
            .map_err(|_| Error::Denied)?
            .next_entry()
            .await
            .map_err(|_| Error::Denied)?
            .is_some()
    {
        return Err(Error::Denied);
    }
    for parent in directory.ancestors().skip(1) {
        if git::exists(&parent.join(".git"))
            .await
            .map_err(|_| Error::Denied)?
            || (git::exists(&parent.join("HEAD"))
                .await
                .map_err(|_| Error::Denied)?
                && git::exists(&parent.join("objects"))
                    .await
                    .map_err(|_| Error::Denied)?
                && git::exists(&parent.join("refs"))
                    .await
                    .map_err(|_| Error::Denied)?)
        {
            return Err(Error::Denied);
        }
    }
    Ok(())
}

async fn exclusive(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    let mut options = fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(path).await.map_err(|_| Error::Denied)?;
    file.write_all(bytes).await.map_err(|_| Error::Uncertain)?;
    file.sync_all().await.map_err(|_| Error::Uncertain)
}

async fn regular(path: &Path, limit: u64) -> Result<Vec<u8>, Error> {
    let meta = fs::symlink_metadata(path).await.map_err(|_| Error::Stale)?;
    if !meta.is_file() || meta.len() > limit {
        return Err(Error::Denied);
    }
    fs::read(path).await.map_err(|_| Error::Stale)
}

fn subject(op: OperationId) -> String {
    format!("Initialize Axiom product {op}")
}

pub async fn init(
    directory: &Path,
    profile: &Path,
    operation: OperationId,
    instructions: &str,
) -> Result<CommitId, Error> {
    if instructions.trim().is_empty() || instructions.contains('\0') {
        return Err(Error::Invalid);
    }
    verify_empty(directory, profile).await?;
    // Reserve the administrative directory exclusively before Git can select
    // an existing repository, reinitialize it or follow a .git file.
    fs::create_dir(directory.join(".git"))
        .await
        .map_err(|_| Error::Denied)?;
    let receipt = serde_json::to_vec(&(operation, directory)).map_err(|_| Error::Invalid)?;
    exclusive(&directory.join(RECEIPT), &receipt).await?;
    verify_owner(directory, operation).await?;
    command(
        directory,
        &["init", "--template=", "--initial-branch=main", "."],
    )
    .await?;
    exclusive(&directory.join("AGENTS.md"), instructions.as_bytes()).await?;
    command(directory, &["add", "--", "AGENTS.md"]).await?;
    command(
        directory,
        &[
            "-c",
            "user.name=Axiom",
            "-c",
            "user.email=axiom@example.invalid",
            "commit",
            "--no-gpg-sign",
            "-m",
            &subject(operation),
            "--",
            "AGENTS.md",
        ],
    )
    .await?;
    initialized(directory, operation, instructions).await
}

async fn owner(directory: &Path) -> Result<OperationId, Error> {
    exact_dir(directory).await?;
    exact_dir(&directory.join(".git")).await?;
    let bytes = regular(&directory.join(RECEIPT), 65536).await?;
    let (operation, path): (OperationId, std::path::PathBuf) =
        serde_json::from_slice(&bytes).map_err(|_| Error::Stale)?;
    if path != directory {
        return Err(Error::Stale);
    }
    Ok(operation)
}

pub async fn verify_owner(directory: &Path, operation: OperationId) -> Result<(), Error> {
    if owner(directory).await? != operation {
        return Err(Error::Stale);
    }
    Ok(())
}

pub async fn initialized(
    directory: &Path,
    operation: OperationId,
    instructions: &str,
) -> Result<CommitId, Error> {
    verify_owner(directory, operation).await?;
    let head = CommitId::try_from(git::head(directory).await.map_err(|_| Error::Stale)?)
        .map_err(|_| Error::Stale)?;
    verify(directory, &head).await?;
    if command(directory, &["rev-list", "--parents", "-1", "HEAD"]).await?
        != format!("{head}\n").as_bytes()
        || command(directory, &["show", "-s", "--format=%B", "HEAD"]).await?
            != format!("{}\n\n", subject(operation)).as_bytes()
        || command(directory, &["ls-tree", "--name-only", "-z", "HEAD"]).await? != b"AGENTS.md\0"
        || command(directory, &["show", "HEAD:AGENTS.md"]).await? != instructions.as_bytes()
        || regular(&directory.join("AGENTS.md"), instructions.len() as u64).await?
            != instructions.as_bytes()
    {
        return Err(Error::Stale);
    }
    Ok(head)
}

pub async fn verify(directory: &Path, head: &CommitId) -> Result<(), Error> {
    owner(directory).await?;
    git::checkout(directory).await.map_err(|_| Error::Stale)?;
    for marker in [
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "rebase-apply",
        "rebase-merge",
        "sequencer",
        "index.lock",
    ] {
        if git::exists(&directory.join(".git").join(marker))
            .await
            .map_err(|_| Error::Stale)?
        {
            return Err(Error::Stale);
        }
    }
    git::visible_index(directory)
        .await
        .map_err(|_| Error::Stale)?;
    if command(directory, &["symbolic-ref", "HEAD"]).await? != b"refs/heads/main\n"
        || git::head(directory).await.map_err(|_| Error::Stale)? != head.as_str()
        || !command(
            directory,
            &[
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--ignored",
                "--ignore-submodules=none",
            ],
        )
        .await?
        .is_empty()
    {
        return Err(Error::Stale);
    }
    Ok(())
}

fn safe_path(path: &str) -> bool {
    path.split('/').all(|segment| {
        let stem = segment
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_ascii_uppercase();
        !segment.is_empty()
            && !segment.ends_with(['.', ' '])
            && !segment.eq_ignore_ascii_case(".git")
            && !segment.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
            && !segment.contains(char::is_control)
            && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            && !(stem.len() == 4
                && stem.ends_with(|c: char| c.is_ascii_digit())
                && stem.starts_with("COM"))
            && !(stem.len() == 4
                && stem.ends_with(|c: char| c.is_ascii_digit())
                && stem.starts_with("LPT"))
    })
}

// Only regular files. Reject links and submodule entries before they can
// materialize in the product checkout or escape a package extraction root.
async fn safe_tree(directory: &Path, head: &CommitId) -> Result<Vec<String>, Error> {
    let bytes = command(directory, &["ls-tree", "-r", "-t", "-z", head.as_str()]).await?;
    let tree = std::str::from_utf8(&bytes).map_err(|_| Error::Denied)?;
    let mut seen = std::collections::BTreeSet::new();
    let mut paths = Vec::new();
    for entry in tree.split_terminator('\0') {
        let (info, path) = entry.split_once('\t').ok_or(Error::Denied)?;
        if !(info.starts_with("100644 blob ")
            || info.starts_with("100755 blob ")
            || info.starts_with("040000 tree "))
            || !safe_path(path)
            || !seen.insert(path.to_lowercase())
        {
            return Err(Error::Denied);
        }
        paths.push(path.to_owned());
    }
    if seen.is_empty() {
        return Err(Error::Denied);
    }
    Ok(paths)
}

// A clean index at the reviewed commit is authoritative. Git can otherwise
// omit files (including entire directories) or rewrite them on export.
async fn check_exports(directory: &Path, paths: &[String]) -> Result<(), Error> {
    if !paths
        .iter()
        .any(|p| p.rsplit('/').next() == Some(".gitattributes"))
        && !git::exists(&directory.join(".git/info/attributes"))
            .await
            .map_err(|_| Error::Denied)?
    {
        return Ok(());
    }
    for batch in paths.chunks(32) {
        let mut args = vec![
            "check-attr",
            "--cached",
            "-z",
            "export-ignore",
            "export-subst",
            "--",
        ];
        args.extend(batch.iter().map(String::as_str));
        let attrs = command(directory, &args).await?;
        let mut values = attrs.split(|&v| v == 0).skip(2).step_by(3);
        if !values.all(|v| matches!(v, b"unspecified" | b"unset")) {
            return Err(Error::Denied);
        }
    }
    Ok(())
}

pub async fn advance(directory: &Path, base: &CommitId, head: &CommitId) -> Result<(), Error> {
    if base == head {
        return Err(Error::Invalid);
    }
    verify(directory, base).await?;
    safe_tree(directory, head).await?;
    command(
        directory,
        &["merge-base", "--is-ancestor", base.as_str(), head.as_str()],
    )
    .await
    .map_err(|_| Error::Stale)?;
    verify(directory, base).await?;
    command(
        directory,
        &[
            "merge",
            "--ff-only",
            "--no-overwrite-ignore",
            "--no-autostash",
            "--no-edit",
            head.as_str(),
        ],
    )
    .await?;
    verify(directory, head).await
}

async fn archive(directory: &Path, head: &CommitId, output: &Path) -> Result<Vec<u8>, Error> {
    let parent = output.parent().ok_or(Error::Invalid)?;
    exact_dir(parent).await?;
    if output.starts_with(directory) || output.extension().is_none_or(|e| e != "zip") {
        return Err(Error::Denied);
    }
    verify(directory, head).await?;
    let paths = safe_tree(directory, head).await?;
    check_exports(directory, &paths).await?;
    let (_, bytes) = git::run_git(
        directory,
        &["archive", "--format=zip", head.as_str()],
        git::Mode::Archive,
    )
    .await
    .map_err(|e| match e {
        axiom_engine::feature::Error::Uncertain => Error::Uncertain,
        axiom_engine::feature::Error::ArchiveTooLarge => Error::ArchiveTooLarge,
        _ => Error::Unavailable,
    })?;
    if !bytes.starts_with(b"PK\x03\x04") || !bytes.ends_with(head.as_str().as_bytes()) {
        return Err(Error::Invalid);
    }
    Ok(bytes)
}

pub async fn package(directory: &Path, head: &CommitId, output: &Path) -> Result<(), Error> {
    let bytes = archive(directory, head, output).await?;
    exclusive(output, &bytes).await?;
    inspect_package(directory, head, output).await
}

pub async fn inspect_package(
    directory: &Path,
    head: &CommitId,
    output: &Path,
) -> Result<(), Error> {
    let expected = archive(directory, head, output).await?;
    if regular(output, expected.len() as u64).await? != expected {
        return Err(Error::Stale);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs as local, path::PathBuf};
    const INSTRUCTIONS: &str = "# Test α\nRun the journey.\n";

    struct Fixture {
        _dir: tempfile::TempDir,
        repo: PathBuf,
        profile: PathBuf,
        operation: OperationId,
    }
    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let root = dunce::canonicalize(dir.path()).unwrap();
            let repo = root.join("Progetto città α");
            let profile = root.join("Profile");
            local::create_dir(&repo).unwrap();
            local::create_dir(&profile).unwrap();
            Self {
                _dir: dir,
                repo,
                profile,
                operation: OperationId::new(),
            }
        }
        async fn init(&self) -> CommitId {
            init(&self.repo, &self.profile, self.operation, INSTRUCTIONS)
                .await
                .unwrap()
        }
        async fn candidate(&self, write: impl FnOnce(&Path)) -> CommitId {
            command(&self.repo, &["checkout", "-b", "candidate"])
                .await
                .unwrap();
            write(&self.repo);
            command(&self.repo, &["add", "--all"]).await.unwrap();
            command(
                &self.repo,
                &[
                    "-c",
                    "user.name=Axiom",
                    "-c",
                    "user.email=axiom@example.invalid",
                    "commit",
                    "-m",
                    "Tested increment",
                ],
            )
            .await
            .unwrap();
            let commit = git::head(&self.repo).await.unwrap().try_into().unwrap();
            command(&self.repo, &["checkout", "main"]).await.unwrap();
            commit
        }
    }

    #[tokio::test]
    async fn bootstrap_refuses_existing_data_parent_checkouts_and_the_profile() {
        let f = Fixture::new();
        let unowned = f.repo.join("AGENTS.md");
        local::write(&unowned, "My instructions").unwrap();
        assert_eq!(
            init(&f.repo, &f.profile, f.operation, INSTRUCTIONS).await,
            Err(Error::Denied)
        );
        assert_eq!(local::read_to_string(unowned).unwrap(), "My instructions");
        assert!(!f.repo.join(".git").exists());
        assert_eq!(
            verify_empty(&f.profile, &f.profile).await,
            Err(Error::Denied)
        );
        let f = Fixture::new();
        f.init().await;
        let nested = f.repo.join("nested");
        local::create_dir(&nested).unwrap();
        assert_eq!(verify_empty(&nested, &f.profile).await, Err(Error::Denied));
    }

    #[tokio::test]
    async fn bootstrap_recovers_only_the_original_root_receipt_without_reinitialization() {
        let f = Fixture::new();
        let base = f.init().await;
        assert_eq!(
            initialized(&f.repo, f.operation, INSTRUCTIONS).await,
            Ok(base.clone())
        );
        assert_eq!(
            initialized(&f.repo, OperationId::new(), INSTRUCTIONS).await,
            Err(Error::Stale)
        );
        assert_eq!(
            initialized(&f.repo, f.operation, "different").await,
            Err(Error::Stale)
        );
        assert_eq!(
            init(&f.repo, &f.profile, f.operation, INSTRUCTIONS).await,
            Err(Error::Denied)
        );
        let moved = f.repo.with_file_name("moved");
        local::rename(&f.repo, &moved).unwrap();
        assert!(verify(&f.repo, &base).await.is_err());
        assert_eq!(verify(&moved, &base).await, Err(Error::Stale));
    }

    #[tokio::test]
    async fn bootstrap_fast_forwards_only_a_clean_checkout_and_recognizes_exact_package_bytes() {
        let f = Fixture::new();
        let base = f.init().await;
        let head = f
            .candidate(|dir| {
                local::write(dir.join("app.txt"), "Ready").unwrap();
                local::write(dir.join(".gitignore"), "scratch").unwrap();
            })
            .await;
        let path = f.repo.join("app.txt");
        local::write(&path, "Untracked").unwrap();
        assert_eq!(advance(&f.repo, &base, &head).await, Err(Error::Stale));
        assert_eq!(local::read_to_string(&path).unwrap(), "Untracked");
        local::remove_file(&path).unwrap();
        advance(&f.repo, &base, &head).await.unwrap();
        assert_eq!(local::read_to_string(&path).unwrap(), "Ready");
        assert_eq!(advance(&f.repo, &base, &head).await, Err(Error::Stale));
        assert_eq!(advance(&f.repo, &head, &base).await, Err(Error::Stale));
        verify(&f.repo, &head).await.unwrap();
        local::write(f.repo.join("scratch"), "Ignored").unwrap();
        assert_eq!(verify(&f.repo, &head).await, Err(Error::Stale));
        local::remove_file(f.repo.join("scratch")).unwrap();
        let output = f.profile.join("package.zip");
        package(&f.repo, &head, &output).await.unwrap();
        inspect_package(&f.repo, &head, &output).await.unwrap();
        let zipped = local::read(&output).unwrap();
        assert!(zipped.windows(7).any(|s| s == b"app.txt"));
        assert!(zipped.ends_with(head.as_str().as_bytes()));
        local::write(&output, "Unowned").unwrap();
        assert!(inspect_package(&f.repo, &head, &output).await.is_err());
        assert_eq!(package(&f.repo, &head, &output).await, Err(Error::Denied));
        assert_eq!(local::read_to_string(output).unwrap(), "Unowned");
        local::write(path, "My changes").unwrap();
        assert_eq!(verify(&f.repo, &head).await, Err(Error::Stale));
    }

    #[tokio::test]
    async fn multi_module_product_archive_preserves_every_tracked_component() {
        let f = Fixture::new();
        let base = f.init().await;
        let head = f.candidate(|dir| {
            for group in ["domain", "views", "checks"] {
                let folder = dir.join(group);
                local::create_dir(&folder).unwrap();
                for index in 0..24 {
                    local::write(folder.join(format!("module-{index}.js")),
                        format!("// Città {index}\nexport function run(value) {{ return value + {index} }}\n")).unwrap();
                }
            }
        }).await;
        advance(&f.repo, &base, &head).await.unwrap();
        let output = f.profile.join("Archivio città.zip");
        package(&f.repo, &head, &output).await.unwrap();
        let bytes = local::read(&output).unwrap();
        eprintln!("72-module ZIP: {} bytes", bytes.len());
        for group in ["domain", "views", "checks"] {
            for index in 0..24 {
                let name = format!("{group}/module-{index}.js");
                assert!(bytes.windows(name.len()).any(|w| w == name.as_bytes()));
            }
        }
        local::write(&output, &bytes[..bytes.len() - 1]).unwrap();
        assert_eq!(
            inspect_package(&f.repo, &head, &output).await,
            Err(Error::Stale)
        );
    }

    #[tokio::test]
    async fn archive_limit_never_writes_a_partial_zip() {
        let f = Fixture::new();
        let base = f.init().await;
        // Reproducible, poorly compressible data exercises the real Git pipe
        // independently of the per-increment patch budget.
        let mut bytes = Vec::with_capacity(17 * 1024 * 1024);
        let mut state = 17u32;
        for _ in 0..17 * 1024 * 256 {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            bytes.extend_from_slice(&state.to_le_bytes());
        }
        let head = f
            .candidate(|dir| local::write(dir.join("data"), &bytes).unwrap())
            .await;
        advance(&f.repo, &base, &head).await.unwrap();
        let output = f.profile.join("archive.zip");
        assert_eq!(
            package(&f.repo, &head, &output).await,
            Err(Error::ArchiveTooLarge)
        );
        assert!(!output.exists());
        verify(&f.repo, &head).await.unwrap();
    }

    #[tokio::test]
    async fn bootstrap_does_not_package_an_incomplete_journey() {
        let f = Fixture::new();
        let base = f.init().await;
        let head = f
            .candidate(|dir| {
                local::write(dir.join(".gitattributes"), "app export-ignore\n").unwrap();
                local::create_dir(dir.join("app")).unwrap();
                local::write(dir.join("app/main.rs"), "fn main() {}").unwrap();
            })
            .await;
        advance(&f.repo, &base, &head).await.unwrap();
        let output = f.profile.join("package.zip");
        assert_eq!(package(&f.repo, &head, &output).await, Err(Error::Denied));
        assert!(!output.exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn bootstrap_rejects_directory_aliases_and_links_in_the_tree() {
        use std::os::unix::fs::symlink;
        let f = Fixture::new();
        let alias = f.repo.with_file_name("alias");
        symlink(&f.repo, &alias).unwrap();
        assert_eq!(verify_empty(&alias, &f.profile).await, Err(Error::Denied));
        let base = f.init().await;
        let head = f
            .candidate(|dir| symlink("../outside", dir.join("unsafe")).unwrap())
            .await;
        assert_eq!(advance(&f.repo, &base, &head).await, Err(Error::Denied));
        assert!(!f.repo.join("unsafe").is_symlink());
        verify(&f.repo, &base).await.unwrap();
    }
}
