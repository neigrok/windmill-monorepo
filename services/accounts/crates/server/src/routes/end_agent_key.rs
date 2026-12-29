use std::sync::Arc;

use actions::action::Action;
use actions::end_agent_key::{EndAgentKey, KeyEnding, KeyEndingOutcome};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use domain::agent_key::AgentKeyId;
use uuid::Uuid;

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;

pub async fn end_agent_key(
    State(app): State<Arc<App>>,
    visitor: Visitor,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let signed_in = visitor.signed_in("sign in to revoke an MCP key")?;
    let unknown = || ApiError::uncoded(StatusCode::NOT_FOUND, "no such key");
    let id = Uuid::parse_str(&id).map_err(|_| unknown())?;

    let ending = KeyEnding {
        account: signed_in.account().id(),
        key: AgentKeyId::new(id),
    };
    match EndAgentKey::new(app.workbench.clone()).run(&ending).await? {
        KeyEndingOutcome::Ended => Ok(StatusCode::NO_CONTENT),
        KeyEndingOutcome::NoneOfTheirs => Err(unknown()),
    }
}
