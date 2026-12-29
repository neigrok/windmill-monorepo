use std::fmt;
use std::sync::Arc;

use actions::action::ActionError;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use domain::owed::ProductService;
use service_web::failure::Failure;
use storage::errors::StoreFault;

// Why a product service is answered no. It goes by the status, so no body says more.
#[derive(Debug)]
pub enum InternalError {
    // On every door that means the two sides hold different secrets.
    NoSecret,
    AnothersDoor(ProductService),
    NoDoor,
    Malformed(&'static str),
    SessionEnded,
    Action(ActionError),
}

impl fmt::Display for InternalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSecret => formatter.write_str("no service's secret came with the request"),
            Self::AnothersDoor(asker) => {
                write!(
                    formatter,
                    "the {} service asked at another's door",
                    asker.name()
                )
            }
            Self::NoDoor => formatter.write_str("no product has that door"),
            Self::Malformed(expected) => write!(formatter, "the body is not {expected}"),
            Self::SessionEnded => formatter.write_str("the session has ended"),
            Self::Action(error) => write!(formatter, "{error}"),
        }
    }
}

impl From<ActionError> for InternalError {
    fn from(error: ActionError) -> Self {
        Self::Action(error)
    }
}

impl IntoResponse for InternalError {
    fn into_response(self) -> Response {
        let failure = match &self {
            Self::NoSecret | Self::AnothersDoor(_) => {
                Failure::refused(StatusCode::UNAUTHORIZED, "unauthorized", &self)
            }
            Self::NoDoor => Failure::refused(StatusCode::NOT_FOUND, "no-door", &self),
            Self::Malformed(_) => Failure::refused(StatusCode::BAD_REQUEST, "malformed", &self),
            Self::SessionEnded => Failure::refused(StatusCode::NOT_FOUND, "session-ended", &self),
            Self::Action(
                ActionError::Contended { .. } | ActionError::Store(StoreFault::Unreachable),
            ) => Failure::busy(&self),
            Self::Action(ActionError::Store(
                StoreFault::Refused { .. } | StoreFault::Unread { .. },
            )) => Failure::fault(&self),
        };

        let mut response = failure.status().into_response();
        response.extensions_mut().insert(Arc::new(failure));
        response
    }
}
