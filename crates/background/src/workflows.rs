//! Typed application operations supplied by the desktop composition root.
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub enum Command {}

impl Command {
    pub fn requires_admission(&self) -> bool {
        match *self {}
    }

    pub fn changes_state(&self) -> bool {
        match *self {}
    }
}

#[derive(Serialize, Deserialize)]
pub enum Reply {}

pub async fn dispatch(_: &crate::Context, command: Command) -> Reply {
    match command {}
}
