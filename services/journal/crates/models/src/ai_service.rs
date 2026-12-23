use std::time::Duration;

use echoes::answers::Refusal;
use echoes::passages::Atoms;
use echoes::ports::{CallId, Curator, Pass, Segmenter};
use echoes::verdicts::{CuratorQuestion, Verdict};
use reqwest::Response;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::{Instant, timeout};

use crate::answer_stream::{AnswerStream, CallEnd};
use crate::echo_models::EchoModels;

// The AI service's text door, which both of Echoes' answers are asked of.

impl EchoModels {
    // One call, both of its asks counted.
    pub const CALL_DEADLINE: Duration = Duration::from_secs(660);
    // The service sends a heartbeat well within it.
    pub const CALL_SILENCE: Duration = Duration::from_secs(60);
    pub const MOST_REFUSAL_BYTES: usize = 64 * 1024;

    // The answer's text. One that broke off, or never connected, is asked for again under its name, and charged once.
    async fn ask(
        &self,
        pass: &Pass,
        call: &CallId,
        step: &'static str,
        question: &Value,
    ) -> Result<Value, Refusal> {
        let started = Instant::now();
        let mut asks = 1;
        let mut end = self.ask_once(pass, call, question, EchoModels::CALL_DEADLINE).await;
        let left = EchoModels::CALL_DEADLINE.saturating_sub(started.elapsed());
        let is_unanswered = matches!(end, CallEnd::Broken | CallEnd::Unreached);
        if is_unanswered && !left.is_zero() {
            asks = 2;
            let again = self.ask_once(pass, call, question, left).await;
            // One ask that reached the service may have been paid for, whatever became of the other.
            end = match (end, again) {
                (CallEnd::Broken, CallEnd::Unreached) => CallEnd::Broken,
                (_, again) => again,
            };
        }

        let code = end.code();
        let duration_ms = started.elapsed().as_millis() as u64;
        if code == "completed" {
            tracing::info!(step, code, asks, duration_ms, "journal.echo.call");
        } else {
            tracing::warn!(step, code, asks, duration_ms, "journal.echo.call");
        }

        let text = end.answer()?;
        serde_json::from_str(&text).map_err(|_| Refusal::Unusable)
    }

    async fn ask_once(
        &self,
        pass: &Pass,
        call: &CallId,
        question: &Value,
        deadline: Duration,
    ) -> CallEnd {
        let door = format!("/v1/calls/{}/text", call.as_str());
        let mut url = EchoModels::url(&self.ai_service, &door);
        url.set_query(Some("label=echoes"));
        let asked = self
            .client
            .put(url)
            .timeout(deadline)
            .bearer_auth(pass.as_str())
            .header("Accept", "text/event-stream")
            .json(question);

        let mut answer = match timeout(EchoModels::CALL_SILENCE, asked.send()).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(error)) if error.is_connect() => return CallEnd::Unreached,
            Ok(Err(_)) | Err(_) => return CallEnd::Broken,
        };
        if !answer.status().is_success() {
            return EchoModels::refusal(answer).await;
        }

        let mut stream = AnswerStream::new();
        loop {
            match timeout(EchoModels::CALL_SILENCE, answer.chunk()).await {
                Ok(Ok(Some(bytes))) => {
                    if let Some(end) = stream.feed(&bytes) {
                        return end;
                    }
                }
                Ok(Ok(None) | Err(_)) | Err(_) => return CallEnd::Broken,
            }
        }
    }

    // A refusal before the stream is read by its code, never by its status. One without a code is not the service's.
    async fn refusal(mut answer: Response) -> CallEnd {
        let mut body = Vec::new();
        while let Ok(Ok(Some(bytes))) = timeout(EchoModels::CALL_SILENCE, answer.chunk()).await {
            body.extend_from_slice(&bytes);
            if body.len() > EchoModels::MOST_REFUSAL_BYTES {
                return CallEnd::Broken;
            }
        }

        let refusal = serde_json::from_slice::<Value>(&body).ok();
        refusal.as_ref().and_then(CallEnd::refused).unwrap_or(CallEnd::Broken)
    }

    // A class and an effort, which head each step's version. `versions.rs` names the model that class is served by.
    fn question(prompt: &str, text: &str, schema: Value) -> Value {
        json!({
            "model": "medium",
            "effort": "low",
            "cache": false,
            "system": [prompt],
            "messages": [{"role": "user", "parts": [{"text": text}]}],
            "output": {"maxTokens": 16_000, "schema": schema},
        })
    }
}

impl Segmenter for EchoModels {
    async fn find_starts(
        &self,
        pass: &Pass,
        call: &CallId,
        numbered_atoms: &str,
    ) -> Result<Vec<i64>, Refusal> {
        let schema = json!({
            "type": "object",
            "properties": {"starts": {"type": "array", "items": {"type": "integer"}}},
            "required": ["starts"],
            "additionalProperties": false,
        });
        let question = EchoModels::question(Atoms::PROMPT, numbered_atoms, schema);

        let answer = self.ask(pass, call, "cut", &question).await?;

        let starts = answer["starts"].as_array().ok_or(Refusal::Unusable)?;
        Ok(starts.iter().filter_map(Value::as_i64).collect())
    }
}

#[derive(Deserialize)]
struct VerdictIn {
    pairing: i64,
    related: bool,
    relation: f64,
    speaker_is_self: bool,
}

impl Curator for EchoModels {
    async fn judge(
        &self,
        pass: &Pass,
        call: &CallId,
        question: &CuratorQuestion,
    ) -> Result<Vec<Verdict>, Refusal> {
        let schema = json!({
            "type": "object",
            "properties": {"verdicts": {"type": "array", "items": {
                "type": "object",
                "properties": {
                    "pairing": {"type": "integer"},
                    "related": {"type": "boolean"},
                    "relation": {"type": "number"},
                    "speaker_is_self": {"type": "boolean"},
                },
                "required": ["pairing", "related", "relation", "speaker_is_self"],
                "additionalProperties": false,
            }}},
            "required": ["verdicts"],
            "additionalProperties": false,
        });
        let question = EchoModels::question(CuratorQuestion::PROMPT, question.text(), schema);

        let answer = self.ask(pass, call, "judge", &question).await?;

        let verdicts = answer["verdicts"].as_array().ok_or(Refusal::Unusable)?;
        let whole = verdicts.iter().filter_map(|verdict| VerdictIn::deserialize(verdict).ok());
        let whole = whole.map(|verdict| {
            Verdict::new(
                verdict.pairing,
                verdict.related,
                verdict.relation,
                verdict.speaker_is_self,
            )
        });
        Ok(whole.collect())
    }
}
