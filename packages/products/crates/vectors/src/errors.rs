use std::error::Error;
use std::fmt;

// A case this crate cannot put to a product, which is the file's fault or this crate's and never an answer.
#[derive(Debug)]
pub enum CaseError {
    Shape(serde_json::Error),
    Refused(String),
    Unknown { what: &'static str, name: String },
    Unnamed { read: String },
}

impl fmt::Display for CaseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CaseError::Shape(error) => write!(formatter, "a case is not shaped as read: {error}"),
            CaseError::Refused(reason) => {
                write!(
                    formatter,
                    "a product refuses a value a case holds: {reason}"
                )
            }
            CaseError::Unknown { what, name } => {
                write!(formatter, "no {what} goes by the name {name:?}")
            }
            CaseError::Unnamed { read } => write!(
                formatter,
                "the read {read:?} is neither the server's nor named a device's"
            ),
        }
    }
}

impl Error for CaseError {}

impl From<serde_json::Error> for CaseError {
    fn from(error: serde_json::Error) -> Self {
        CaseError::Shape(error)
    }
}

impl From<product_gym::errors::IdError> for CaseError {
    fn from(error: product_gym::errors::IdError) -> Self {
        CaseError::Refused(error.to_string())
    }
}

impl From<product_gym::errors::ValueError> for CaseError {
    fn from(error: product_gym::errors::ValueError) -> Self {
        CaseError::Refused(error.to_string())
    }
}

impl From<product_gym::errors::QueryError> for CaseError {
    fn from(error: product_gym::errors::QueryError) -> Self {
        CaseError::Refused(error.to_string())
    }
}

impl From<product_roadmap::errors::IdError> for CaseError {
    fn from(error: product_roadmap::errors::IdError) -> Self {
        CaseError::Refused(error.to_string())
    }
}

impl From<product_roadmap::errors::RoadmapError> for CaseError {
    fn from(error: product_roadmap::errors::RoadmapError) -> Self {
        CaseError::Refused(error.to_string())
    }
}

impl From<product_roadmap::errors::FolderError> for CaseError {
    fn from(error: product_roadmap::errors::FolderError) -> Self {
        CaseError::Refused(error.to_string())
    }
}

impl From<product_roadmap::errors::AccountError> for CaseError {
    fn from(error: product_roadmap::errors::AccountError) -> Self {
        CaseError::Refused(error.to_string())
    }
}
