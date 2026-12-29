use std::sync::Arc;

use actions::action::Action;
use actions::list_agent_keys::ListAgentKeys;
use axum::Json;
use axum::extract::State;

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;
use crate::schemas::{KeyOut, KeysOut};

pub async fn list_agent_keys(
    State(app): State<Arc<App>>,
    visitor: Visitor,
) -> Result<Json<KeysOut>, ApiError> {
    let signed_in = visitor.signed_in("sign in to see your MCP keys")?;
    let keys = ListAgentKeys::new(app.workbench.clone()).run(&signed_in.account().id()).await?;

    Ok(Json(KeysOut {
        keys: keys.iter().map(KeyOut::from).collect(),
    }))
}
