use std::error::Error;
use std::fmt;

use sync_core::errors::{JsonError, RegistryError};
use sync_server::errors::BindingError;

// Why the probe did not bind: its registry is no JSON or refused, or its commands differ.
#[derive(Debug, PartialEq)]
pub enum ProbeError {
    NotJson(JsonError),
    Refused(RegistryError),
    Binding(BindingError),
}

impl fmt::Display for ProbeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotJson(error) => write!(formatter, "the probe registry is not JSON: {error}"),
            Self::Refused(error) => write!(formatter, "the probe registry is refused: {error}"),
            Self::Binding(error) => write!(formatter, "the probe does not bind: {error}"),
        }
    }
}

impl Error for ProbeError {}
