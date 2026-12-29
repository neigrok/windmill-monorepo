use std::sync::Arc;

use actions::action::Action;
use actions::sign_in_by_provider::{ProviderOutcome, ProviderVisit, SignInByProvider};
use axum::extract::State;
use axum::http::header::LOCATION;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use url::form_urlencoded;

use crate::app::App;
use crate::caller::Sent;
use crate::cookies::Cookies;
use crate::errors::ApiError;

// Google sends the browser back here. However it ends the browser goes on to the app, and a failed one stays signed in as it was.
pub async fn google_callback(
    State(app): State<Arc<App>>,
    uri: Uri,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let sent_to = |path: &str| {
        let mut response = (StatusCode::FOUND, [(LOCATION, app.page(path))]).into_response();
        app.cookies.clear_state(response.headers_mut());
        response
    };
    let Some(google) = &app.google else {
        return Ok(sent_to("/#/"));
    };

    let query = uri.query().unwrap_or_default().as_bytes();
    let named = |name: &str| {
        let found = form_urlencoded::parse(query).find(|(key, _)| key == name);
        found.map(|(_, value)| value.into_owned()).filter(|value| !value.is_empty())
    };
    let given = Sent::new(&headers).cookie(Cookies::STATE);
    let is_ours = given.is_some_and(|given| named("state").as_deref() == Some(given));
    let Some(code) = named("code").filter(|_| is_ours) else {
        return Ok(sent_to("/?signin=google_failed"));
    };

    let identity = match google.redeem(&code).await {
        Ok(identity) => identity,
        Err(error) => {
            tracing::warn!(%error, "a sign-in with Google failed");
            return Ok(sent_to("/?signin=google_failed"));
        }
    };
    let visit = ProviderVisit {
        identity,
        user_agent: Sent::new(&headers).user_agent(),
    };
    match SignInByProvider::new(app.workbench.clone()).run(&visit).await? {
        ProviderOutcome::SignedIn(sign_in) => {
            let mut response = sent_to("/#/");
            app.cookies.set_session(response.headers_mut(), &sign_in.token);
            Ok(response)
        }
        ProviderOutcome::Refused | ProviderOutcome::Ticketed { .. } => {
            Ok(sent_to("/?signin=google_failed"))
        }
        ProviderOutcome::Erasing => Ok(sent_to("/?signin=account-erasing")),
    }
}
