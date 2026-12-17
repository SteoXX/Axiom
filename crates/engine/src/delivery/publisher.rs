//! The journal supplies a single-use dispatch grant only after durable intent.
use super::publication::{Destination, Remote};
use crate::feature::Error;
use std::path::Path;

pub trait Publisher<G> {
    fn observe(
        &self,
        root: &Path,
        dest: &Destination,
    ) -> impl Future<Output = Result<Remote, Error>>;
    /// Return Uncertain for every missing or ambiguous acknowledgement.
    /// Other errors must establish that no external effect was attempted.
    fn apply(&self, grant: G) -> impl Future<Output = Result<(), Error>>;
}
