//! Qualification examples must use the shared gate even when run by hand.
pub fn require() -> Result<(), String> {
    let gate = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scripts/m10/qualify_t3.py")
        .canonicalize()
        .map_err(|_| "missing qualification gate")?;
    let configured = std::env::var_os("AXIOM_T3_PATH")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .and_then(|p| p.canonicalize().ok());
    if configured.as_ref() != Some(&gate) {
        return Err("configure the shared qualification gate in docs/TESTING.md".into());
    }
    Ok(())
}
