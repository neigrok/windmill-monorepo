use std::sync::Arc;

use actions::action::Action;
use actions::mint_agent_key::{KeyMinting, MintAgentKey};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use domain::agent_key::KeyName;

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;
use crate::schemas::{Fields, KeyIn, MintedKeyOut};

const NOBODY: &str = "sign in to create an MCP key";

pub async fn mint_agent_key(
    State(app): State<Arc<App>>,
    visitor: Visitor,
    Fields(typed): Fields<KeyIn>,
) -> Result<(StatusCode, Json<MintedKeyOut>), ApiError> {
    let signed_in = visitor.signed_in(NOBODY)?;
    let minting = KeyMinting {
        session: signed_in.session().digest().clone(),
        name: KeyName::new(typed.name.as_deref().unwrap_or_default()),
    };
    let minted = MintAgentKey::new(app.workbench.clone()).run(&minting).await?;
    let minted = minted.ok_or(ApiError::unauthorized(NOBODY))?;

    Ok((StatusCode::CREATED, Json(MintedKeyOut::from(minted))))
}
