use std::sync::Arc;

use actions::action::Action;
use actions::hear_apple_answer::HearAppleAnswer;
use actions::prove_apple_walk::{ProveAppleWalk, WalkProof};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::LOCATION;
use axum::response::{IntoResponse, Response};
use domain::door::Identity;
use domain::secrets::Digest;

use crate::app::App;
use crate::errors::ApiError;
use crate::parameters::Parameters;
use crate::schemas::AppleUserIn;

// Apple's page posts its answer from its own site, so without our cookies: the state alone says which walk it ends.
pub async fn apple_browser_return(
    State(app): State<Arc<App>>,
    body: Bytes,
) -> Result<Response, ApiError> {
    let sent_on = |said: &[(&str, &str)]| {
        let address = app.page(&format!("/signin/apple?{}", Parameters::encoded(said)));
        (StatusCode::SEE_OTHER, [(LOCATION, address)]).into_response()
    };
    let apple = app.apple.as_ref().filter(|apple| apple.serves_browsers());
    let apple = apple.ok_or_else(ApiError::no_apple)?;

    let answer = Parameters::new(&body);
    let state = Digest::new(answer.text("state"));
    let Some(walk) = HearAppleAnswer::new(app.workbench.clone()).run(&state).await? else {
        return Ok(sent_on(&[("error", "expired")]));
    };
    if answer.text("error") == "user_cancelled_authorize" {
        return Ok(sent_on(&[("error", "cancelled")]));
    }

    let now = app.workbench.clock.now();
    let identity = match apple.redeem_answer(answer.text("code"), walk.nonce(), now).await {
        Ok(identity) => identity,
        Err(error) => {
            tracing::warn!(%error, "a sign-in at Apple's page failed");
            return Ok(sent_on(&[("error", "failed")]));
        }
    };

    let user: AppleUserIn = serde_json::from_str(answer.text("user")).unwrap_or_default();
    let proof = WalkProof {
        state,
        identity: Identity {
            name: user.display_name(),
            ..identity
        },
    };
    match ProveAppleWalk::new(app.workbench.clone()).run(&proof).await? {
        Some(code) => Ok(sent_on(&[("code", code.as_str())])),
        None => Ok(sent_on(&[("error", "expired")])),
    }
}
