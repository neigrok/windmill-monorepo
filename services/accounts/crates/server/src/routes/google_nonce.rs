use std::sync::Arc;

use actions::action::Action;
use actions::mint_google_nonce::MintGoogleNonce;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};

use crate::app::App;
use crate::errors::ApiError;
use crate::schemas::NonceOut;

pub async fn google_nonce(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
) -> Result<(StatusCode, Json<NonceOut>), ApiError> {
    app.pages.check(&headers)?;
    app.google.as_ref().ok_or_else(ApiError::no_google)?;

    let minted = MintGoogleNonce::new(app.workbench.clone()).run(&()).await?;
    Ok((
        StatusCode::CREATED,
        Json(NonceOut {
            nonce: minted.nonce.as_str().to_owned(),
            expires_at: minted.expires_at.get(),
        }),
    ))
}
