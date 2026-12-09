mod ai;
mod backend;

pub use ai::{AiSource, ReaderSecret};
pub use backend::{BackendSource, TimeZone};
use std::fmt;

// Why a source cannot be set up from what the service was given: an address that is not one it reads, or a secret of
// a form its door never accepts, or, for `Tls`, an HTTP client the image cannot build.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SetupFailure {
    Url,
    Secret,
    Tls,
}

impl fmt::Display for SetupFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Url => formatter.write_str("url"),
            Self::Secret => formatter.write_str("secret"),
            Self::Tls => formatter.write_str("tls"),
        }
    }
}

impl std::error::Error for SetupFailure {}
