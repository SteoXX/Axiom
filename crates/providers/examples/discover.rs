//! Explicit, read-only qualification against the installed T3 host CLI.
use axiom_engine::provider::{Discover, DiscoveryError};
use axiom_providers::T3;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), DiscoveryError> {
    let report = T3.discover().await?;
    println!("{report:#?}");
    Ok(())
}
