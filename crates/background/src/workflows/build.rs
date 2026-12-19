use crate::Context;
use axiom_engine::{
    clarification::ProjectId,
    product::{Error, build::Action},
};

pub(super) async fn dispatch(
    _ctx: &Context,
    _project: ProjectId,
    _sequence: i64,
    _action: Action,
) -> Result<(), Error> {
    Err(Error::Denied)
}
