use std::sync::Arc;

use actions::action::Action;
use actions::read_standing::ReadStanding;
use axum::Json;
use axum::extract::State;
use axum::http::header::CACHE_CONTROL;
use axum::response::{IntoResponse, Response};

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;
use crate::schemas::SubscriptionOut;

pub async fn read_subscription(
    State(app): State<Arc<App>>,
    visitor: Visitor,
) -> Result<Response, ApiError> {
    let account = visitor.signed_in("sign in first")?.account();

    let action = ReadStanding::new(app.workbench.clone(), Arc::clone(&app.owners));
    let standing = action.run(account).await?;
    let shown = SubscriptionOut::new(&standing, &app.paid_line, false)?;

    Ok(([(CACHE_CONTROL, "no-store")], Json(shown)).into_response())
}
