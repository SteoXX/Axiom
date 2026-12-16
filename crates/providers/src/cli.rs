use super::{Probe, Reply};
use axiom_engine::provider::DiscoveryError;
use std::{
    env,
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
    time::timeout,
};

const MAX_BYTES: u64 = 64 * 1024;
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// Discover the local launcher only. No shell command strings or project paths.
pub struct T3;

pub(super) async fn locate() -> Result<PathBuf, DiscoveryError> {
    tokio::task::spawn_blocking(|| {
        resolve(
            env::var_os("AXIOM_T3_PATH").as_deref(),
            env::var_os("PATH").as_deref(),
            env::home_dir(),
        )
    })
    .await
    .map_err(|_| DiscoveryError::Launch)?
}

fn resolve(
    explicit: Option<&OsStr>,
    path: Option<&OsStr>,
    home: Option<PathBuf>,
) -> Result<PathBuf, DiscoveryError> {
    if let Some(value) = explicit {
        let path = Path::new(value);
        return if !path.is_absolute() {
            Err(DiscoveryError::InvalidPath)
        } else if path.is_file() {
            Ok(path.to_owned())
        } else {
            Err(DiscoveryError::Missing)
        };
    }

    // The official Windows installer writes t3.cmd. Prefer a native executable
    // in the same directory. Skip relative and empty PATH entries.
    let names: &[&str] = if cfg!(windows) {
        &["t3.exe", "t3.cmd"]
    } else {
        &["t3"]
    };
    path.into_iter()
        .flat_map(env::split_paths)
        .chain(home.map(|home| home.join(".local").join("bin")))
        .filter(|dir| dir.is_absolute())
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|candidate| candidate.is_file())
        .ok_or(DiscoveryError::Missing)
}

async fn read_pipe(pipe: impl AsyncRead + Unpin) -> Result<Vec<u8>, DiscoveryError> {
    let mut bytes = Vec::new();
    pipe.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| DiscoveryError::Failed)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(DiscoveryError::InvalidOutput);
    }
    Ok(bytes)
}

impl Probe for PathBuf {
    async fn run(&self, args: &[&str]) -> Result<Reply, DiscoveryError> {
        let path = self;

        let mut command = Command::new(path);
        command
            .args(args)
            .current_dir(path.parent().ok_or(DiscoveryError::InvalidPath)?)
            .stdin(Stdio::null())
            .stderr(Stdio::piped())
            .stdout(Stdio::piped())
            .env("NO_COLOR", "1")
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW

        let mut child = command.spawn().map_err(|_| DiscoveryError::Launch)?;
        let stdout = child.stdout.take().ok_or(DiscoveryError::Launch)?;
        let stderr = child.stderr.take().ok_or(DiscoveryError::Launch)?;
        let result = timeout(PROBE_TIMEOUT, async {
            let (output, error) = tokio::try_join!(read_pipe(stdout), read_pipe(stderr))?;
            let status = child.wait().await.map_err(|_| DiscoveryError::Failed)?;
            if status.success() {
                Ok(Reply::Success(
                    String::from_utf8(output).map_err(|_| DiscoveryError::InvalidOutput)?,
                ))
            } else if status.code() == Some(1) {
                Ok(Reply::Failure(String::from_utf8_lossy(&error).into_owned()))
            } else {
                Err(DiscoveryError::Failed)
            }
        })
        .await
        .unwrap_or(Err(DiscoveryError::Timeout));
        if result.is_err() {
            let _ = child.kill().await;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[tokio::test]
    async fn native_launcher_in_a_path_with_spaces_and_unicode() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("Città di prova");
        let bin = home.join(".local").join("bin");
        fs::create_dir_all(&bin).unwrap();
        let script = if cfg!(windows) { "t3.cmd" } else { "t3" };
        let cli = bin.join(script);
        let path = env::join_paths([Path::new("."), &bin]).unwrap();
        assert_eq!(
            resolve(None, Some(&path), None),
            Err(DiscoveryError::Missing)
        );
        fs::write(
            &cli,
            if cfg!(windows) {
                "@echo off\r\necho t3 v0.1.16\r\n"
            } else {
                "#!/bin/sh\necho t3 v0.1.16\n"
            },
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
        }
        assert_eq!(resolve(None, None, Some(home)).unwrap(), cli);
        assert_eq!(resolve(None, Some(&path), None).unwrap(), cli);
        assert_eq!(resolve(Some(cli.as_os_str()), None, None).unwrap(), cli);
        assert_eq!(
            resolve(Some(OsStr::new("relative")), Some(&path), None),
            Err(DiscoveryError::InvalidPath)
        );
        assert_eq!(
            resolve(Some(bin.join("missing").as_os_str()), Some(&path), None),
            Err(DiscoveryError::Missing)
        );
        assert!(
            matches!(cli.run(&["--version"]).await, Ok(Reply::Success(version)) if version.trim() == "t3 v0.1.16")
        );
    }

    #[tokio::test]
    async fn reject_truncated_output() {
        let large = vec![b'x'; MAX_BYTES as usize + 1];
        assert_eq!(
            read_pipe(&large[..]).await,
            Err(DiscoveryError::InvalidOutput)
        );
    }
}
