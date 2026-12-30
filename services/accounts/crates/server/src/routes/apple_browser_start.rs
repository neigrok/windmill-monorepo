use std::sync::Arc;

use actions::action::Action;
use actions::begin_apple_walk::BeginAppleWalk;
use axum::extract::State;
use axum::http::header::LOCATION;
use axum::http::{HeaderName, StatusCode, Uri};
use domain::secrets::Digest;

use crate::app::App;
use crate::errors::ApiError;
use crate::parameters::Parameters;

// An app sends a browser here with the digest of a verifier, and it goes on to Apple's page.
pub async fn apple_browser_start(
    State(app): State<Arc<App>>,
    uri: Uri,
) -> Result<(StatusCode, [(HeaderName, String); 1]), ApiError> {
    let apple = app.apple.as_ref().filter(|apple| apple.serves_browsers());
    let apple = apple.ok_or_else(ApiError::no_apple)?;

    let query = Parameters::new(uri.query().unwrap_or_default().as_bytes());
    let verifier = Digest::parse(query.text("challenge")).ok_or(ApiError::uncoded(
        StatusCode::BAD_REQUEST,
        "missing or invalid challenge",
    ))?;

    let begun = BeginAppleWalk::new(app.workbench.clone()).run(&verifier).await?;
    let page = apple.page_address(&begun.state, &begun.nonce).ok_or_else(ApiError::no_apple)?;
    Ok((StatusCode::FOUND, [(LOCATION, page)]))
}
