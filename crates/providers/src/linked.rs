//! Read a single snapshot on explicit request. T3 owns contact with linked hosts.
use super::{Probe, T3, cli, command_output, flags, server_readiness, version};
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
    let help = command_output(cli.run(&["environment", "list", "--help"]).await?)?;
    match flags(&help, "environment list", &["--json"]) {
        Support::Supported => (),
        Support::Unsupported => return Err(LinkError::Unsupported),
        Support::Unverified => return Err(LinkError::Unverified),
    }
    // The CLI can list links even when its local server is down.
    match server_readiness(cli).await? {
        Readiness::Ready => (),
        Readiness::NotReady => return Err(LinkError::ServerOffline),
        Readiness::Unverified => return Err(LinkError::ServerUnverified),
    }
    let json = command_output(cli.run(&["environment", "list", "--json"]).await?)?;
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
