use std::sync::Arc;

use actions::action::Action;
use actions::end_other_sessions::{EndOtherSessions, OtherSessions};
use axum::extract::State;
use axum::http::StatusCode;

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;

pub async fn end_other_sessions(
    State(app): State<Arc<App>>,
    visitor: Visitor,
) -> Result<StatusCode, ApiError> {
    let signed_in = visitor.signed_in("sign in to sign out your other devices")?;
    let others = OtherSessions {
        account: signed_in.account().id(),
        kept: signed_in.session().id(),
    };
    EndOtherSessions::new(app.workbench.clone()).run(&others).await?;

    Ok(StatusCode::NO_CONTENT)
}
