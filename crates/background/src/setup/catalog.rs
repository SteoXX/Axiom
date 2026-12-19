//! Local metadata only. The T3 CLI has no pre-turn entitlement or quota API.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdvertisedModels {
    pub sol_medium: bool,
    pub terra_high: bool,
}
use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Deserialize)]
struct Catalog {
    models: Vec<Model>,
}
#[derive(Deserialize)]
struct Model {
    slug: String,
    visibility: String,
    supported_reasoning_levels: Vec<Reasoning>,
}
#[derive(Deserialize)]
struct Reasoning {
    effort: String,
}

pub(super) fn available() -> Option<AdvertisedModels> {
    let home = env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|p| p.join(".codex")))?;
    read(&home.join("models_cache.json"))
}

fn read(file: &Path) -> Option<AdvertisedModels> {
    const LIMIT: u64 = 8 * 1024 * 1024;
    let meta = fs::symlink_metadata(file).ok()?;
    if !file.is_absolute()
        || !meta.is_file()
        || meta.len() > LIMIT
        || meta.modified().ok()?.elapsed().ok()? > Duration::from_secs(86400)
    {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(file)
        .ok()?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > LIMIT {
        return None;
    }
    parse(&bytes)
}

fn parse(bytes: &[u8]) -> Option<AdvertisedModels> {
    let catalog: Catalog = serde_json::from_slice(bytes).ok()?;
    let has = |name: &str, effort: &str| {
        let mut matches = catalog.models.iter().filter(|m| m.slug == name);
        let Some(model) = matches.next() else {
            return Some(false);
        };
        matches.next().is_none().then(|| {
            model.visibility == "list"
                && model
                    .supported_reasoning_levels
                    .iter()
                    .any(|r| r.effort == effort)
        })
    };
    Some(AdvertisedModels {
        sol_medium: has("gpt-6.2-sol", "medium")?,
        terra_high: has("gpt-6.1-terra", "high")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_exact_visible_pairs_in_a_recent_bounded_catalog_count() {
        let model = r#"{"slug":"gpt-6.2-sol","visibility":"list","supported_reasoning_levels":[{"effort":"medium"}]}"#;
        let catalog = |models: &str| format!(r#"{{"models":[{models}]}}"#);
        assert_eq!(
            parse(catalog(model).as_bytes()),
            Some(AdvertisedModels {
                sol_medium: true,
                terra_high: false
            })
        );
        assert_eq!(
            parse(catalog(&model.replace("medium", "high")).as_bytes()),
            Some(AdvertisedModels::default())
        );
        assert_eq!(
            parse(catalog(&model.replace("list", "hide")).as_bytes()),
            Some(AdvertisedModels::default())
        );
        assert_eq!(parse(catalog(&format!("{model},{model}")).as_bytes()), None);
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("catalog");
        assert_eq!(read(&file), None);
        fs::write(&file, catalog(model)).unwrap();
        let handle = fs::File::options().write(true).open(&file).unwrap();
        handle
            .set_modified(std::time::SystemTime::UNIX_EPOCH)
            .unwrap();
        assert_eq!(read(&file), None);
        handle.set_len(8 * 1024 * 1024 + 1).unwrap();
        assert_eq!(read(&file), None);
    }
}
