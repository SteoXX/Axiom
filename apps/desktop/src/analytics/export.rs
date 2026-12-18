//! Write only a typed report, to a new private file on the user's machine.
use super::*;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

fn write_new(report: &Report, path: &Path) -> Result<(), Error> {
    let body = report.export_json()?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(|_| Error::Storage)?;
    if file
        .write_all(body.as_bytes())
        .and_then(|_| file.sync_all())
        .is_err()
    {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(Error::Storage);
    }
    Ok(())
}

pub(super) async fn save(report: Report) -> Result<PathBuf, Error> {
    let dir = crate::profile_path().ok_or(Error::Storage)?;
    tokio::task::spawn_blocking(move || {
        let path = dir
            .canonicalize()
            .map_err(|_| Error::Storage)?
            .join(format!("analytics-{}.json", RunId::new()));
        write_new(&report, &path)?;
        Ok(path)
    })
    .await
    .map_err(|_| Error::Storage)?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_export_never_overwrites_a_previous_file() {
        let path = std::env::temp_dir().join(format!("analytics-test-{}.json", RunId::new()));
        let report = Report::default();
        write_new(&report, &path).unwrap();
        let exported = fs::read_to_string(&path).unwrap();
        assert_eq!(exported, report.export_json().unwrap());
        assert_eq!(write_new(&report, &path), Err(Error::Storage));
        assert_eq!(fs::read_to_string(&path).unwrap(), exported);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
        }
        fs::remove_file(path).unwrap();
    }
}
