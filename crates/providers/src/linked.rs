//! Read a single snapshot on explicit request. T3 owns contact with linked hosts.
use super::{Probe, Reply, T3, cli, flags, server_readiness, version};
use axiom_engine::{
    linked::{Access, EnvironmentId, Inventory, Link, LinkError, LinkedEnvironments, Status},
    provider::{DiscoveryError, Readiness, Support},
};
use serde::Deserialize;

impl LinkedEnvironments for T3 {
    async fn links(&self) -> Result<Inventory, LinkError> {
        inventory(&cli::locate().await?).await
    }
}

// Drop machine names, URLs, diagnostics and all other fields at the CLI boundary.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Summary {
    environment_id: EnvironmentId,
    status: Status,
    access: Access,
}

pub(super) async fn inventory(cli: &impl Probe) -> Result<Inventory, LinkError> {
    if version(cli).await?.to_string() != "0.1.16" {
        return Err(LinkError::Unsupported);
    }
    let Reply::Success(help) = cli.run(&["environment", "list", "--help"]).await? else {
        return Err(LinkError::Unsupported);
    };
    if flags(&help, "environment list", &["--json"]) != Support::Supported {
        return Err(LinkError::Unsupported);
    }
    // The CLI can list links even when its local server is down.
    if server_readiness(cli).await != Readiness::Ready {
        return Err(LinkError::ServerUnavailable);
    }
    let Reply::Success(json) = cli.run(&["environment", "list", "--json"]).await? else {
        return Err(DiscoveryError::Failed.into());
    };
    let entries: Vec<Summary> =
        serde_json::from_str(&json).map_err(|_| DiscoveryError::InvalidOutput)?;
    let mut links = Inventory::new();
    for entry in entries {
        let link = Link {
            status: entry.status,
            access: entry.access,
        };
        if links.insert(entry.environment_id, link).is_some() {
            return Err(DiscoveryError::InvalidOutput.into());
        }
    }
    Ok(links)
}
