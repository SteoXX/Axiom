//! Startup barrier. The scheduler inspects outstanding leases on the first scan.
pub async fn startup(_: &crate::Context) -> Result<(), axiom_engine::scheduler::Error> {
    Ok(())
}
