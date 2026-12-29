use std::sync::Arc;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use domain::account::DisplayName;
use domain::caller::Caller;
use domain::door::{Identity, Provider};

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;
use crate::identity_answer::answer_identity;
use crate::schemas::{AppleCodeIn, Fields};

pub async fn apple(
    State(app): State<Arc<App>>,
    Visitor(caller): Visitor,
    headers: HeaderMap,
    Fields(sent): Fields<AppleCodeIn>,
) -> Result<Response, ApiError> {
    app.pages.check_json(&headers)?;
    let apple = app.apple.as_ref().filter(|apple| apple.redeems_codes());
    let apple = apple.ok_or_else(ApiError::no_apple)?;

    let code = sent.authorization_code.filter(|code| !code.is_empty());
    let code = code.ok_or(ApiError::uncoded(
        StatusCode::BAD_REQUEST,
        "missing authorization code",
    ))?;
    if caller == Caller::Refused {
        return Err(ApiError::disagreeing_credentials());
    }

    let identity = apple.redeem(&code, app.workbench.clock.now()).await;
    let identity = identity.map_err(|error| ApiError::provider_failed(Provider::Apple, &error))?;
    let identity = Identity {
        name: sent.name.as_deref().and_then(DisplayName::parse),
        ..identity
    };
    answer_identity(&app, &caller, &headers, identity).await
}
