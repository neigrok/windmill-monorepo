use actions::action::Action;
use actions::resolve_credential::{ResolveCredential, SentToken};
use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use domain::credential::Audience;
use domain::secrets::Digest;

use crate::internal::askers::Asker;
use crate::internal::errors::InternalError;
use crate::internal::routes::InternalApp;
use crate::internal::schemas::{CredentialOut, SentTokenIn};

pub async fn resolve_credential(
    State(app): State<InternalApp>,
    Asker(asker): Asker,
    body: Bytes,
) -> Result<Json<CredentialOut>, InternalError> {
    let sent: SentTokenIn = serde_json::from_slice(&body)
        .map_err(|_| InternalError::Malformed("a token and an audience, app or mcp"))?;

    let sent = SentToken {
        token: Digest::new(&sent.token),
        audience: Audience::from(sent.audience),
    };
    let credential = ResolveCredential::new(app.workbench, app.mcp).run(&sent).await?;

    let Some(credential) = credential else {
        return Ok(Json(CredentialOut::Unknown));
    };
    Ok(Json(CredentialOut::new(&credential, asker, &app.owners)))
}
