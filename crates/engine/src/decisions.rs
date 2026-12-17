//! Operator-selected autonomy for a single run.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Autonomy {
    Assisted,
    Supervised,
    #[default]
    Autonomous,
    FullAutonomous,
}
