use std::sync::Arc;

use actions::action::Action;
use actions::enter_by_restore_key::{EnterByRestoreKey, KeyOutcome, KeyVisit};
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;

use crate::app::App;
use crate::caller::{Client, Sent};
use crate::errors::ApiError;
use crate::routes::verify::signed_in;
use crate::schemas::{Fields, KeyAnswerIn, SignedInOut};

// Open to whoever holds the key, since the phone it came along to has no session yet.
pub async fn enter_by_restore_key(
    State(app): State<Arc<App>>,
    Client(client): Client,
    headers: HeaderMap,
    Fields(sent): Fields<KeyAnswerIn>,
) -> Result<Response, ApiError> {
    app.pages.check_json(&headers)?;
    let keys = app.restore_keys.as_ref().ok_or_else(ApiError::no_restore_keys)?;
    if !app.limits.admits_restore(client) {
        return Err(ApiError::rate_limited("rate limited"));
    }

    let answer = keys.signed(&sent.answer);
    let answer = answer.map_err(|unfit| ApiError::restore_key_refused(&unfit))?;
    let visit = KeyVisit {
        answer,
        user_agent: Sent::new(&headers).user_agent(),
    };
    match EnterByRestoreKey::new(app.workbench.clone(), keys.clone()).run(&visit).await? {
        KeyOutcome::SignedIn { account, token } => {
            let body = SignedInOut::new(&account, &token, Some("bearer"));
            Ok(signed_in(&app, &token, body))
        }
        KeyOutcome::ChallengeOver => Err(ApiError::restore_challenge_expired()),
        KeyOutcome::Refused(refusal) => Err(ApiError::restore_key_refused(&refusal)),
    }
}
