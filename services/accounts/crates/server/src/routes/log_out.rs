use std::sync::Arc;

use actions::action::Action;
use actions::sign_out::SignOut;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::app::App;
use crate::caller::Sent;
use crate::errors::ApiError;

// The cookie goes whatever was sent.
pub async fn log_out(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let tokens = Sent::new(&headers).tokens();
    SignOut::new(app.workbench.clone()).run(&tokens).await?;

    let mut response = StatusCode::NO_CONTENT.into_response();
    app.cookies.clear_session(response.headers_mut());
    Ok(response)
}
