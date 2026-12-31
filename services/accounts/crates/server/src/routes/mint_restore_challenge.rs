use std::sync::Arc;

use actions::action::Action;
use actions::mint_challenge::MintChallenge;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use domain::challenge::Signer;

use crate::app::App;
use crate::caller::Client;
use crate::errors::ApiError;
use crate::schemas::ChallengeOut;

pub async fn mint_restore_challenge(
    State(app): State<Arc<App>>,
    Client(client): Client,
    headers: HeaderMap,
) -> Result<(StatusCode, Json<ChallengeOut>), ApiError> {
    app.pages.check(&headers)?;
    app.restore_keys.as_ref().ok_or_else(ApiError::no_restore_keys)?;
    if !app.limits.admits_restore(client) {
        return Err(ApiError::rate_limited("rate limited"));
    }

    let minted = MintChallenge::new(app.workbench.clone()).run(&Signer::RestoreKey).await?;
    Ok((
        StatusCode::CREATED,
        Json(ChallengeOut {
            challenge: minted.challenge.as_str().to_owned(),
            expires_at: minted.expires_at.get(),
        }),
    ))
}
