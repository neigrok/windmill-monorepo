use std::sync::Arc;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use domain::account::DisplayName;
use domain::caller::Caller;
use domain::door::{Identity, Provider};
use vendors::apple::Apple;
use vendors::oidc::IdToken;

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;
use crate::identity_answer::answer_identity;
use crate::schemas::{AppleTokenIn, Fields};

const LONGEST_CODE: usize = 1024;

pub async fn apple_native(
    State(app): State<Arc<App>>,
    Visitor(caller): Visitor,
    headers: HeaderMap,
    Fields(sent): Fields<AppleTokenIn>,
) -> Result<Response, ApiError> {
    app.pages.check_json(&headers)?;
    let apple = app.apple.as_ref().filter(|_| app.serves_apple_tokens);
    let apple = apple.ok_or_else(ApiError::no_apple)?;

    let token = sent.identity_token.unwrap_or_default();
    let nonce = sent.nonce.unwrap_or_default();
    let is_whole = (1..=IdToken::MOST_BYTES).contains(&token.len())
        && (1..=Apple::LONGEST_NONCE).contains(&nonce.len());
    if !is_whole {
        return Err(ApiError::uncoded(
            StatusCode::BAD_REQUEST,
            "missing or invalid identity token or nonce",
        ));
    }
    if caller == Caller::Refused {
        return Err(ApiError::disagreeing_credentials());
    }

    let now = app.workbench.clock.now();
    let identity = apple.verify(&token, &nonce, now).await;
    let identity = identity.map_err(|error| ApiError::provider_failed(Provider::Apple, &error))?;
    let identity = Identity {
        name: sent.name.as_deref().and_then(DisplayName::parse),
        ..identity
    };

    // The code only brings the refresh token Apple gave the same person, so one that fails stops nobody.
    let code = sent.authorization_code.unwrap_or_default();
    if !apple.keeps_tokens() || !(1..=LONGEST_CODE).contains(&code.len()) {
        return answer_identity(&app, &caller, &headers, identity).await;
    }
    let refresh_token = match apple.redeem(&code, now).await {
        Ok(granted) if granted.subject == identity.subject => granted.refresh_token,
        Ok(_) => {
            tracing::warn!("Apple's code is of another person than its token, and none is kept");
            None
        }
        Err(error) => {
            tracing::warn!(%error, "Apple's code brought no refresh token, and none is kept");
            None
        }
    };

    let identity = Identity {
        refresh_token,
        ..identity
    };
    answer_identity(&app, &caller, &headers, identity).await
}
