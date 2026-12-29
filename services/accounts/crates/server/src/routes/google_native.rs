use std::sync::Arc;

use actions::action::Action;
use actions::spend_google_nonce::SpendGoogleNonce;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use domain::caller::Caller;
use domain::door::Provider;
use vendors::oidc::IdToken;

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;
use crate::identity_answer::answer_identity;
use crate::schemas::{Fields, GoogleTokenIn};

// The statement Google's own sheet gives a phone. It is judged before its nonce, so a failed one takes none.
pub async fn google_native(
    State(app): State<Arc<App>>,
    Visitor(caller): Visitor,
    headers: HeaderMap,
    Fields(sent): Fields<GoogleTokenIn>,
) -> Result<Response, ApiError> {
    app.pages.check_json(&headers)?;
    let google = app.google.as_ref().ok_or_else(ApiError::no_google)?;

    let token = sent.identity_token.unwrap_or_default();
    if !(1..=IdToken::MOST_BYTES).contains(&token.len()) {
        return Err(ApiError::uncoded(
            StatusCode::BAD_REQUEST,
            "missing or invalid identity token",
        ));
    }
    // Who sends a credential asks for a door to that account, so one whose session has ended never opens another.
    match caller {
        Caller::Anonymous | Caller::SignedIn(_) => {}
        Caller::Lapsed | Caller::Refused => return Err(ApiError::disagreeing_credentials()),
    }

    let verified = google.verify(&token, app.workbench.clock.now()).await;
    let verified = verified.map_err(|error| ApiError::provider_failed(Provider::Google, &error))?;
    if !SpendGoogleNonce::new(app.workbench.clone()).run(&verified.nonce).await? {
        return Err(ApiError::google_nonce_expired());
    }

    answer_identity(&app, &caller, &headers, verified.identity).await
}
