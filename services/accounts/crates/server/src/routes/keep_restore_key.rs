use std::sync::Arc;

use actions::action::Action;
use actions::keep_restore_key::{KeepRestoreKey, KeepingOutcome, KeyKeeping};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;
use crate::schemas::{Fields, KeyAnswerIn};

pub async fn keep_restore_key(
    State(app): State<Arc<App>>,
    visitor: Visitor,
    headers: HeaderMap,
    Fields(sent): Fields<KeyAnswerIn>,
) -> Result<StatusCode, ApiError> {
    app.pages.check_json(&headers)?;
    let keys = app.restore_keys.as_ref().ok_or_else(ApiError::no_restore_keys)?;
    let signed_in = visitor.signed_in("sign in to keep a restore key")?;

    let made = keys.made(&sent.answer);
    let made = made.map_err(|unfit| ApiError::restore_key_unfit(&unfit))?;
    let keeping = KeyKeeping {
        session: signed_in.session().id(),
        made,
    };
    match KeepRestoreKey::new(app.workbench.clone()).run(&keeping).await? {
        KeepingOutcome::Kept => Ok(StatusCode::NO_CONTENT),
        KeepingOutcome::Taken => Err(ApiError::restore_key_unfit(
            &"another session keeps a key of that name",
        )),
    }
}
