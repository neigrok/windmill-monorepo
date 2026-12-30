use std::error::Error;
use std::fmt;

use product_journal::errors::DayError;
use sync_core::errors::{JsonError, RegistryError};
use sync_server::errors::{BindingError, StoreFault};
use sync_server::ports::store::RowAddress;

use crate::binding::JournalBinding;

// Why journal does not bind: the registry is not one the library reads, or names what journal does not.
#[derive(Debug)]
pub enum BindError {
    NotJson(JsonError),
    Registry(RegistryError),
    Binding(BindingError),
}

impl fmt::Display for BindError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotJson(error) => write!(formatter, "the registry is not JSON: {error}"),
            Self::Registry(error) => write!(formatter, "the registry does not load: {error}"),
            Self::Binding(error) => write!(formatter, "{error}"),
        }
    }
}

impl Error for BindError {}

impl From<BindingError> for BindError {
    fn from(error: BindingError) -> Self {
        Self::Binding(error)
    }
}

// A page's row that no admission writes: its id is no day, or its source neither of the two.
#[derive(Clone, Debug, PartialEq)]
pub enum CodecError {
    Day { row: RowAddress, error: DayError },
    Source { row: RowAddress },
}

impl fmt::Display for CodecError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Day { row, error } => write!(
                formatter,
                "{} page {}: {error}",
                row.scope().as_str(),
                row.key().id().canonical().as_str()
            ),
            Self::Source { row } => write!(
                formatter,
                "{} page {}: its source is neither typed nor spoken",
                row.scope().as_str(),
                row.key().id().canonical().as_str()
            ),
        }
    }
}

impl Error for CodecError {}

impl From<CodecError> for StoreFault {
    fn from(error: CodecError) -> Self {
        StoreFault::adapter(JournalBinding::PRODUCT, &error)
    }
}
