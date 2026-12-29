use std::sync::Arc;

use actions::action::Action;
use actions::remove_doors::{DoorsToRemove, RemoveDoors};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use domain::door::Provider;

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;

pub async fn remove_google(
    State(app): State<Arc<App>>,
    visitor: Visitor,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    app.pages.check(&headers)?;
    let signed_in = visitor.signed_in("sign in to remove Google")?;

    let doors = DoorsToRemove {
        account: signed_in.account().id(),
        provider: Provider::Google,
    };
    if !RemoveDoors::new(app.workbench.clone()).run(&doors).await? {
        return Err(ApiError::uncoded(
            StatusCode::NOT_FOUND,
            "no Google sign-in method",
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}
