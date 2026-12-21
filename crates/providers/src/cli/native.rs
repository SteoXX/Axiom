//! Native service ownership and read-only machine policy qualification.
//! Linux retains its process-private mount and launcher receipt.
#[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::guardian_entry;
mod policy;
#[cfg(windows)]
pub(super) mod windows;
#[cfg(not(target_os = "linux"))]
pub use policy::{REQUIREMENTS, native_settings};
#[cfg(not(target_os = "linux"))]
mod service;
#[cfg(not(target_os = "linux"))]
pub use service::WorkerService;
#[cfg(not(target_os = "linux"))]
pub(crate) use service::{
    attest, before_effect, check_query, clean_environment, local_query, policy_present,
};
