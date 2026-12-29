use std::sync::Arc;

use actions::action::Action;
use actions::end_session::{EndSession, EndingOutcome, SessionEnding};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use domain::caller::Caller;
use domain::session::SessionId;
use uuid::Uuid;

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;

pub async fn end_session(
    State(app): State<Arc<App>>,
    Visitor(caller): Visitor,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let is_lapsed = matches!(caller, Caller::Lapsed);
    let outcome = match Uuid::parse_str(&id) {
        // No session goes by another shape of name, so it is as good as ended.
        Err(_) => EndingOutcome::Ended,
        Ok(id) => {
            let ending = SessionEnding {
                session: SessionId::new(id),
                caller,
            };
            EndSession::new(app.workbench.clone()).run(&ending).await?
        }
    };

    let is_callers = match outcome {
        EndingOutcome::Ended => false,
        EndingOutcome::CallersOwnEnded => true,
        EndingOutcome::NobodySignedIn => {
            return Err(ApiError::unauthorized("sign in to revoke a device"));
        }
        EndingOutcome::SomeoneElses => {
            return Err(ApiError::uncoded(
                StatusCode::NOT_FOUND,
                "no such session of this account",
            ));
        }
    };

    // The cookie of a session that has ended goes with it, the caller's own ended now or, on a repeat, before.
    let mut response = StatusCode::NO_CONTENT.into_response();
    if is_callers || is_lapsed {
        app.cookies.clear_session(response.headers_mut());
    }
    Ok(response)
}
