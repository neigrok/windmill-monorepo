use axum::body::Body;
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use bytes::Bytes;
use sync_core::jcs::Canonical;
use sync_server::envelope::{Answer, ErrorCode};

use crate::allowance::Share;
use crate::errors::ShareRefusal;
use crate::line::RequestLine;

// An answer its exchange's share holds until the last of it has left.
pub struct HeldAnswer {
    answer: Answer,
    share: Option<Share>,
}

impl HeldAnswer {
    pub fn new(answer: Answer, mut share: Share) -> Result<Self, ShareRefusal> {
        share.hold(answer.body().as_str().len())?;
        Ok(Self {
            answer,
            share: Some(share),
        })
    }

    // One a door gives to an exchange that has no share: a few words.
    pub fn unheld(answer: Answer) -> Self {
        Self {
            answer,
            share: None,
        }
    }

    pub fn outcome(&self) -> &'static str {
        self.answer.refusal().map_or("ok", ErrorCode::name)
    }

    // `outcome` is what its line says of it.
    pub fn response(self, outcome: &'static str, mut line: RequestLine) -> Response {
        line.answer(outcome, &self.answer);
        let written = line.written().clone();
        let status = self.answer.status().get();
        let Ok(status) = StatusCode::from_u16(status) else {
            unreachable!("{status} is no HTTP status, and every answer's is one");
        };

        let text = AnswerText {
            text: self.answer.into_body().shrunk(),
            _share: self.share,
            _line: line,
        };
        let mut response = Response::new(Body::from(Bytes::from_owner(text)));
        *response.status_mut() = status;
        response.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        response.extensions_mut().insert(written);
        response
    }
}

// An answer's text as the connection writes it, dropped with its last byte or with the connection: then its
// share is given back and its line written.
struct AnswerText {
    text: Canonical,
    _share: Option<Share>,
    _line: RequestLine,
}

impl AsRef<[u8]> for AnswerText {
    fn as_ref(&self) -> &[u8] {
        self.text.as_str().as_bytes()
    }
}
