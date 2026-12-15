use std::error::Error;
use std::fmt;

use sync_core::errors::{JsonError, RegistryError};
use sync_server::errors::BindingError;

// Why the probe did not bind: its registry is no JSON or refused, or lacks what the probe names.
#[derive(Debug, PartialEq)]
pub enum ProbeError {
    NotJson(JsonError),
    Refused(RegistryError),
    Binding(BindingError),
    NoType(&'static str),
    NoField {
        type_name: &'static str,
        name: &'static str,
    },
    NotItsParent {
        type_name: &'static str,
        name: &'static str,
    },
}

impl fmt::Display for ProbeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotJson(error) => write!(formatter, "the probe registry is not JSON: {error}"),
            Self::Refused(error) => write!(formatter, "the probe registry is refused: {error}"),
            Self::Binding(error) => write!(formatter, "the probe does not bind: {error}"),
            Self::NoType(type_name) => write!(
                formatter,
                "the probe registry declares no type {type_name}, which the probe names"
            ),
            Self::NoField { type_name, name } => write!(
                formatter,
                "the probe registry declares no field {type_name}.{name}, which the probe names"
            ),
            Self::NotItsParent { type_name, name } => write!(
                formatter,
                "the probe registry names {type_name}.{name} no parent, which the probe's rules follow"
            ),
        }
    }
}

impl Error for ProbeError {}
