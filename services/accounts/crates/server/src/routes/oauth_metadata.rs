use std::sync::Arc;

use axum::Json;
use axum::extract::State;

use crate::app::App;
use crate::schemas::OAuthMetadataOut;

pub async fn oauth_metadata(State(app): State<Arc<App>>) -> Json<OAuthMetadataOut> {
    Json(OAuthMetadataOut::new(&app.api_origin))
}
