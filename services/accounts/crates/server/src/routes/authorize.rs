use std::sync::Arc;

use actions::action::Action;
use actions::check_consent::CheckConsent;
use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use axum::http::header::LOCATION;
use axum::response::{IntoResponse, Response};
use domain::agent_client::RedirectUri;
use domain::consent::{ConsentRefused, ConsentRequest};

use crate::app::App;
use crate::errors::ApiError;
use crate::parameters::Parameters;

const CONSENT_PAGE: &str = "/#/oauth/authorize";

// Sends a browser on to where its person decides. A fault is told to the agent, or on our page until its redirect is proven.
pub async fn authorize(
    State(app): State<Arc<App>>,
    RawQuery(query): RawQuery,
) -> Result<Response, ApiError> {
    let sent = Parameters::new(query.unwrap_or_default().as_bytes());
    let state = sent.text("state");
    let request = ConsentRequest {
        client: sent.text("client_id").to_owned(),
        redirect: sent.text("redirect_uri").to_owned(),
        response_type: sent.text("response_type").to_owned(),
        challenge: sent.text("code_challenge").to_owned(),
        challenge_method: sent.text("code_challenge_method").to_owned(),
        resource: sent.text("resource").to_owned(),
        scope: sent.text("scope").to_owned(),
    };

    let told = |redirect: &RedirectUri, code: &str, sentence: &str| {
        let pairs = [
            ("error", code),
            ("error_description", sentence),
            ("state", state),
        ];
        redirect.with_query(&Parameters::encoded(&pairs))
    };
    let checked = CheckConsent::new(app.workbench.clone(), app.mcp.clone()).run(&request).await?;
    let location = match checked {
        Ok(_) => {
            let pairs = [
                ("client_id", request.client.as_str()),
                ("redirect_uri", &request.redirect),
                ("code_challenge", &request.challenge),
                ("code_challenge_method", ConsentRequest::CHALLENGE_METHOD),
                ("resource", &request.resource),
                ("scope", &request.scope),
                ("state", state),
            ];
            app.page(&format!("{CONSENT_PAGE}?{}", Parameters::encoded(&pairs)))
        }
        Err(ConsentRefused::UnknownClient) => {
            app.page(&format!("{CONSENT_PAGE}?error=invalid_client"))
        }
        Err(ConsentRefused::ForeignRedirect) => {
            app.page(&format!("{CONSENT_PAGE}?error=invalid_redirect_uri"))
        }
        Err(ConsentRefused::ResponseType(redirect)) => {
            let pairs = [("error", "unsupported_response_type"), ("state", state)];
            redirect.with_query(&Parameters::encoded(&pairs))
        }
        Err(ConsentRefused::Challenge(redirect)) => {
            told(&redirect, "invalid_request", "PKCE S256 required")
        }
        Err(ConsentRefused::Resource(redirect)) => {
            told(&redirect, "invalid_target", &app.foreign_resource())
        }
        Err(ConsentRefused::Scope(redirect)) => {
            told(&redirect, "invalid_scope", &app.foreign_scope())
        }
    };

    Ok((StatusCode::FOUND, [(LOCATION, location)]).into_response())
}
