use std::sync::Arc;

use actions::action::Action;
use actions::read_ai_answers::ReadAiAnswers;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;
use crate::schemas::AiAnswersOut;

pub async fn read_ai_answers(
    State(app): State<Arc<App>>,
    visitor: Visitor,
) -> Result<Json<AiAnswersOut>, ApiError> {
    let nobody = ApiError::refused(
        StatusCode::UNAUTHORIZED,
        "unauthenticated",
        "sign in to read your AI services",
    );
    let account = visitor.0.signed_in().ok_or(nobody)?.account().id();

    let answers = ReadAiAnswers::new(app.workbench.clone()).run(&account).await?;

    Ok(Json(AiAnswersOut::from(&answers)))
}
