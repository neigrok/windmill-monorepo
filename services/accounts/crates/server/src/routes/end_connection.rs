use std::sync::Arc;

use actions::action::Action;
use actions::end_connection::{ConnectionEnding, EndConnection};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use domain::agent_client::ClientId;

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;

pub async fn end_connection(
    State(app): State<Arc<App>>,
    Visitor(caller): Visitor,
    Path(client): Path<String>,
) -> Result<StatusCode, ApiError> {
    let nobody = || ApiError::login_required("sign in to disconnect a tool");
    let account = caller.signed_in().ok_or_else(nobody)?.account().id();
    // No client goes by another shape of name, so it is as good as gone.
    let Some(client) = ClientId::parse(&client) else {
        return Ok(StatusCode::NO_CONTENT);
    };

    let ending = ConnectionEnding { account, client };
    EndConnection::new(app.workbench.clone()).run(&ending).await?;
    Ok(StatusCode::NO_CONTENT)
}
