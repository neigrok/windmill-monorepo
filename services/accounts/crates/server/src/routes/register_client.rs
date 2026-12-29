use std::sync::Arc;

use actions::action::Action;
use actions::register_client::{ClientRegistration, RegisterClient, RegistrationOutcome};
use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use domain::agent_client::ClientName;

use crate::app::App;
use crate::errors::ApiError;
use crate::schemas::{ClientIn, RegisteredClientOut};

pub async fn register_client(
    State(app): State<Arc<App>>,
    body: Bytes,
) -> Result<(StatusCode, Json<RegisteredClientOut>), ApiError> {
    let sent: ClientIn = serde_json::from_slice(&body).map_err(|_| {
        let sentence = "expected a JSON body, its redirect_uris and client_name of text";
        ApiError::oauth(StatusCode::BAD_REQUEST, "invalid_client_metadata", sentence)
    })?;

    let registration = ClientRegistration {
        redirects: sent.redirect_uris,
        name: ClientName::new(&sent.client_name),
    };
    match RegisterClient::new(app.workbench.clone()).run(&registration).await? {
        RegistrationOutcome::Registered(client) => Ok((
            StatusCode::CREATED,
            Json(RegisteredClientOut::from(&client)),
        )),
        RegistrationOutcome::BadRedirect => Err(ApiError::oauth(
            StatusCode::BAD_REQUEST,
            "invalid_redirect_uri",
            "redirect_uris must be non-empty, https or loopback, at most 5, and at most 512 characters each",
        )),
        RegistrationOutcome::Crowded { unapproved } => Err(ApiError::crowded(unapproved)),
    }
}
