use std::sync::Arc;

use actions::action::Action;
use actions::answer_ai_feature::{AnswerAiFeature, Answering};
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use domain::ai_answer::AiFeature;

use crate::app::App;
use crate::caller::Visitor;
use crate::errors::ApiError;
use crate::schemas::{AiAnswerIn, AiAnswersOut};

pub async fn answer_ai_feature(
    State(app): State<Arc<App>>,
    visitor: Visitor,
    Path(feature): Path<String>,
    body: Bytes,
) -> Result<Json<AiAnswersOut>, ApiError> {
    let nobody = ApiError::refused(
        StatusCode::UNAUTHORIZED,
        "unauthenticated",
        "sign in to answer for your AI services",
    );
    let account = visitor.0.signed_in().ok_or(nobody)?.account().id();
    let feature = AiFeature::parse(&feature).ok_or(ApiError::refused(
        StatusCode::NOT_FOUND,
        "unknown-feature",
        "no AI feature has that name: the features are coach, talk and echoes",
    ))?;
    let sent: Option<AiAnswerIn> = serde_json::from_slice(&body).ok();
    let given = sent.and_then(|sent| sent.given(feature)).ok_or(ApiError::refused(
        StatusCode::BAD_REQUEST,
        "malformed",
        "send answer, on or off, and answeredAt, a whole number of epoch milliseconds above 0 and below 2^53",
    ))?;

    let answering = Answering { account, given };
    let answers = AnswerAiFeature::new(app.workbench.clone()).run(&answering).await?;

    Ok(Json(AiAnswersOut::from(&answers)))
}
