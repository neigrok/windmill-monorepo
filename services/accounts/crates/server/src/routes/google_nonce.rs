use std::sync::Arc;

use actions::action::Action;
use actions::mint_challenge::MintChallenge;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use domain::challenge::Signer;

use crate::app::App;
use crate::errors::ApiError;
use crate::schemas::NonceOut;

pub async fn google_nonce(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
) -> Result<(StatusCode, Json<NonceOut>), ApiError> {
    app.pages.check(&headers)?;
    app.google.as_ref().ok_or_else(ApiError::no_google)?;

    let minted = MintChallenge::new(app.workbench.clone()).run(&Signer::Google).await?;
    Ok((
        StatusCode::CREATED,
        Json(NonceOut {
            nonce: minted.challenge.as_str().to_owned(),
            expires_at: minted.expires_at.get(),
        }),
    ))
}
