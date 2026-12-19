//! Stable identities for catalog registrations and work.
use serde::{Deserialize, Serialize};
use std::fmt;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidId;

impl fmt::Display for InvalidId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("expected a non-nil UUID")
    }
}

impl std::error::Error for InvalidId {}

macro_rules! identity {
    ($name:ident) => {
        #[derive(
            Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd, Serialize, Deserialize,
        )]
        #[serde(try_from = "Uuid")]
        pub struct $name(Uuid);

        impl $name {
            pub fn new() -> Self {
                Self(Uuid::new_v4())
            }

            pub fn parse(value: &str) -> Result<Self, InvalidId> {
                Uuid::try_parse(value.trim())
                    .map_err(|_| InvalidId)?
                    .try_into()
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl TryFrom<Uuid> for $name {
            type Error = InvalidId;

            fn try_from(id: Uuid) -> Result<Self, Self::Error> {
                (!id.is_nil()).then_some(Self(id)).ok_or(InvalidId)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }
    };
}

identity!(RepositoryId);
identity!(RequestId);
identity!(RunId);
identity!(PlanId);
identity!(OperationId);
identity!(ProfileId);
identity!(DefectId);

#[cfg(test)]
mod tests {
    use super::*;
    use serde::de::value::{Error, StrDeserializer};

    #[test]
    fn identities_round_trip_and_reject_nil_at_both_boundaries() {
        let run = RunId::new();
        assert_eq!(RunId::parse(&run.to_string()), Ok(run));
        assert_eq!(RepositoryId::parse(""), Err(InvalidId));
        let nil = Uuid::nil().to_string();
        assert_eq!(RequestId::parse(&nil), Err(InvalidId));
        assert!(RunId::deserialize(StrDeserializer::<Error>::new(&nil)).is_err());
    }
}
