use std::sync::Arc;

use actions::action::Action;
use actions::read_profile::ReadProfile;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;
use crate::schemas::MeOut;

// The apps ask it to learn whether they are signed in, so nobody is an answer and not a refusal.
pub async fn me(
    State(app): State<Arc<App>>,
    Visitor(caller): Visitor,
) -> Result<Response, ApiError> {
    let Some(signed_in) = caller.signed_in() else {
        return Ok((StatusCode::UNAUTHORIZED, Json(json!({}))).into_response());
    };

    let account = signed_in.account();
    let doors = ReadProfile::new(app.workbench.clone()).run(&account.id()).await?;

    Ok(Json(MeOut::new(account, signed_in.session(), doors)).into_response())
}
