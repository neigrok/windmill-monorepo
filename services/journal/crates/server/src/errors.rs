use std::error::Error;
use std::fmt;

use actions::errors::ActionFailure;
use axum::extract::rejection::BytesRejection;
use axum::http::StatusCode;
use binding::errors::BindError;
use product_journal::errors::DayError;
use service_shell::errors::{InternalError, StartError as HostError, UnservedRead};
use service_shell::failure::Failure;
use service_shell::public::app_admission::AppInadmissible;

// Why the service never served: journal's own rails, the client Echoes asks through, or a step every product's start has.
#[derive(Debug)]
pub enum StartError {
    Binding(BindError),
    Models(reqwest::Error),
    Host(HostError),
}

impl fmt::Display for StartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Binding(error) => write!(formatter, "journal's rails did not bind: {error}"),
            Self::Models(error) => write!(
                formatter,
                "the client that asks Echoes' models was not built: {error}"
            ),
            Self::Host(error) => write!(formatter, "{error}"),
        }
    }
}

impl Error for StartError {}

impl From<HostError> for StartError {
    fn from(error: HostError) -> Self {
        Self::Host(error)
    }
}

// Why an app's REST request got no answer.
#[derive(Debug)]
pub enum ApiError {
    Inadmissible(AppInadmissible),
    // The request names nobody, and the sentence says what for it must.
    SignedOut(&'static str),
    BadDate,
    NoAdminToken,
    NotTheOwner,
    NoPage,
    Unserved(UnservedRead),
    Action(ActionFailure),
}

impl fmt::Display for ApiError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Inadmissible(inadmissible) => write!(formatter, "{inadmissible}"),
            Self::SignedOut(sentence) => formatter.write_str(sentence),
            Self::BadDate => formatter.write_str("bad date"),
            Self::NoAdminToken => formatter.write_str("admin token required"),
            Self::NotTheOwner => {
                formatter.write_str("only the owner of Windmill is told why a page has its echoes")
            }
            Self::NoPage => formatter.write_str("Echoes knows no page of that day"),
            Self::Unserved(unserved) => write!(formatter, "{unserved}"),
            Self::Action(failure) => write!(formatter, "{failure}"),
        }
    }
}

impl Error for ApiError {}

impl From<AppInadmissible> for ApiError {
    fn from(inadmissible: AppInadmissible) -> Self {
        Self::Inadmissible(inadmissible)
    }
}

impl From<DayError> for ApiError {
    fn from(error: DayError) -> Self {
        match error {
            DayError::Form | DayError::Absent => Self::BadDate,
        }
    }
}

impl From<UnservedRead> for ApiError {
    fn from(unserved: UnservedRead) -> Self {
        Self::Unserved(unserved)
    }
}

impl From<ActionFailure> for ApiError {
    fn from(failure: ActionFailure) -> Self {
        Self::Action(failure)
    }
}

impl From<ApiError> for Failure {
    fn from(error: ApiError) -> Self {
        match error {
            ApiError::Inadmissible(inadmissible) => Failure::from(inadmissible),
            ApiError::SignedOut(_) => {
                Self::refused(StatusCode::UNAUTHORIZED, "unauthenticated", &error)
            }
            ApiError::BadDate => Self::refused(StatusCode::BAD_REQUEST, "invalid", &error),
            ApiError::NoAdminToken | ApiError::NotTheOwner => {
                Self::refused(StatusCode::FORBIDDEN, "forbidden", &error)
            }
            ApiError::NoPage => Self::refused(StatusCode::NOT_FOUND, "not-found", &error),
            ApiError::Unserved(unserved) => Self::from(unserved),
            ApiError::Action(failure) if failure.is_transient() => Self::busy(&failure),
            ApiError::Action(failure) => Self::fault(&failure),
        }
    }
}

// Why the person's answer was not kept.
#[derive(Debug)]
pub enum AnswerError {
    Door(InternalError),
    AnsweredAt(u64),
    Action(ActionFailure),
}

impl fmt::Display for AnswerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Door(error) => write!(formatter, "{error}"),
            Self::AnsweredAt(answered_at) => write!(
                formatter,
                "answeredAt {answered_at} is outside 1 to 2^53 - 1, the milliseconds a person answers at"
            ),
            Self::Action(failure) => write!(formatter, "{failure}"),
        }
    }
}

impl Error for AnswerError {}

impl From<InternalError> for AnswerError {
    fn from(error: InternalError) -> Self {
        Self::Door(error)
    }
}

impl From<BytesRejection> for AnswerError {
    fn from(unread: BytesRejection) -> Self {
        Self::Door(InternalError::from(unread))
    }
}

impl From<ActionFailure> for AnswerError {
    fn from(failure: ActionFailure) -> Self {
        Self::Action(failure)
    }
}

impl From<AnswerError> for Failure {
    fn from(error: AnswerError) -> Self {
        match error {
            AnswerError::Door(error) => Failure::from(error),
            AnswerError::AnsweredAt(_) => Self::refused(StatusCode::BAD_REQUEST, "invalid", &error),
            AnswerError::Action(failure) if failure.is_transient() => Self::busy(&failure),
            AnswerError::Action(failure) => Self::fault(&failure),
        }
    }
}
