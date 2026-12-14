use std::error::Error;
use std::fmt;

use sync_core::errors::{JsonError, RegistryError};
use sync_server::errors::BindingError;

// Why the probe did not bind: its registry is no JSON or refused, or its commands or rules differ.
#[derive(Debug, PartialEq)]
pub enum ProbeError {
    NotJson(JsonError),
    Refused(RegistryError),
    Binding(BindingError),
    Undeclared(&'static str),
}

impl fmt::Display for ProbeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotJson(error) => write!(formatter, "the probe registry is not JSON: {error}"),
            Self::Refused(error) => write!(formatter, "the probe registry is refused: {error}"),
            Self::Binding(error) => write!(formatter, "the probe does not bind: {error}"),
            Self::Undeclared(part) => {
                write!(
                    formatter,
                    "the probe registry declares no {part}, which its rules read"
                )
            }
        }
    }
}

impl Error for ProbeError {}
