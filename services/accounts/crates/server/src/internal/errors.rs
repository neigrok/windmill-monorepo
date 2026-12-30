use std::fmt;
use std::sync::Arc;

use actions::action::ActionError;
use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use domain::owed::ProductService;
use service_web::failure::Failure;
use storage::errors::StoreFault;

use crate::internal::schemas::RefusalOut;

// Why a product service is answered no. It goes by the status, and by a code where one status says two things.
#[derive(Debug)]
pub enum InternalError {
    // On every door that means the two sides hold different secrets.
    NoSecret,
    AnothersDoor(ProductService),
    NoDoor,
    Malformed(&'static str),
    SessionEnded,
    NoAccount,
    // The person's own answer, which is no fault of either service.
    FeatureUnasked,
    FeatureOff,
    // No key to sign with is set here.
    NoPasses,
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
            Self::NoAccount => formatter.write_str("no account stands by that id"),
            Self::FeatureUnasked => {
                formatter.write_str("the person was not asked about the feature")
            }
            Self::FeatureOff => formatter.write_str("the person turned the feature off"),
            Self::NoPasses => formatter.write_str("no key signs AI passes here"),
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
            Self::NoAccount => Failure::refused(StatusCode::NOT_FOUND, "no-account", &self),
            Self::FeatureUnasked => {
                Failure::refused(StatusCode::CONFLICT, "feature_unasked", &self)
            }
            Self::FeatureOff => Failure::refused(StatusCode::CONFLICT, "feature_off", &self),
            Self::NoPasses => Failure::busy(&self),
            Self::Action(
                ActionError::Contended { .. } | ActionError::Store(StoreFault::Unreachable),
            ) => Failure::busy(&self),
            Self::Action(ActionError::Store(
                StoreFault::Refused { .. } | StoreFault::Unread { .. },
            )) => Failure::fault(&self),
        };

        let code = match &self {
            Self::FeatureUnasked => Some("feature_unasked"),
            Self::FeatureOff => Some("feature_off"),
            Self::NoSecret
            | Self::AnothersDoor(_)
            | Self::NoDoor
            | Self::Malformed(_)
            | Self::SessionEnded
            | Self::NoAccount
            | Self::NoPasses
            | Self::Action(_) => None,
        };

        let mut response = match code {
            Some(code) => (failure.status(), Json(RefusalOut { code })).into_response(),
            None => failure.status().into_response(),
        };
        response.extensions_mut().insert(Arc::new(failure));
        response
    }
}
