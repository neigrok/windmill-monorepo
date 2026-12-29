use std::sync::Arc;

use actions::action::Action;
use actions::rename_account::{RenameAccount, Renaming};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use domain::account::DisplayName;

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;
use crate::schemas::{AccountOut, Fields, RenameIn, UserOut};

const NOBODY: &str = "sign in to edit your profile";

pub async fn rename(
    State(app): State<Arc<App>>,
    visitor: Visitor,
    Fields(typed): Fields<RenameIn>,
) -> Result<Json<AccountOut>, ApiError> {
    let signed_in = visitor.signed_in(NOBODY)?;
    let name = DisplayName::parse(typed.name.as_deref().unwrap_or_default());
    let name = name.ok_or(ApiError::uncoded(
        StatusCode::BAD_REQUEST,
        "That name's blank, or too long — 80 characters at most.",
    ))?;

    let renaming = Renaming {
        account: signed_in.account().id(),
        name,
    };
    let renamed = RenameAccount::new(app.workbench.clone()).run(&renaming).await?;
    let renamed = renamed.ok_or(ApiError::unauthorized(NOBODY))?;

    Ok(Json(AccountOut {
        user: UserOut::from(&renamed),
    }))
}
