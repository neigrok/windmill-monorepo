use std::sync::Arc;

use actions::action::Action;
use actions::list_connections::ListConnections;
use axum::Json;
use axum::extract::State;

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;
use crate::schemas::{ConnectionOut, ConnectionsOut};

pub async fn list_connections(
    State(app): State<Arc<App>>,
    Visitor(caller): Visitor,
) -> Result<Json<ConnectionsOut>, ApiError> {
    let nobody = || ApiError::login_required("sign in to see your connected tools");
    let account = caller.signed_in().ok_or_else(nobody)?.account().id();
    let agents = ListConnections::new(app.workbench.clone(), app.mcp.clone()).run(&account).await?;

    Ok(Json(ConnectionsOut {
        grants: agents.iter().map(ConnectionOut::from).collect(),
    }))
}
