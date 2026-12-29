use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::LOCATION;
use axum::response::{IntoResponse, Response};

use crate::app::App;

// Sends a browser to Google, with a state it must bring back so that no other page can end this sign-in for it.
pub async fn google_start(State(app): State<Arc<App>>) -> Response {
    let Some(google) = &app.google else {
        return (StatusCode::FOUND, [(LOCATION, app.page("/#/"))]).into_response();
    };

    let state = app.workbench.mint.token();
    let consent = google.consent_address(state.as_str());
    let mut response = (StatusCode::FOUND, [(LOCATION, consent)]).into_response();
    app.cookies.set_state(response.headers_mut(), &state);
    response
}
