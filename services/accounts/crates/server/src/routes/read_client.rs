use std::sync::Arc;

use actions::action::Action;
use actions::read_client::ReadClient;
use axum::Json;
use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use domain::agent_client::ClientId;

use crate::app::App;
use crate::errors::ApiError;
use crate::parameters::Parameters;
use crate::schemas::ClientOut;

// The page a person decides on shows the name the agent registered, and not one its link says.
pub async fn read_client(
    State(app): State<Arc<App>>,
    RawQuery(query): RawQuery,
) -> Result<Json<ClientOut>, ApiError> {
    let sent = Parameters::new(query.unwrap_or_default().as_bytes());
    let unknown = || ApiError::oauth(StatusCode::NOT_FOUND, "invalid_client", "unknown client");
    let id = ClientId::parse(sent.text("client_id")).ok_or_else(unknown)?;
    let client = ReadClient::new(app.workbench.clone()).run(&id).await?.ok_or_else(unknown)?;

    Ok(Json(ClientOut::from(&client)))
}
