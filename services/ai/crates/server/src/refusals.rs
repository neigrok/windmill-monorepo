use crate::{
    pass::PassRefusal,
    wire::{AllowanceResponse, RefusalResponse},
};
use ai_domain::StaticCode;
use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use std::{collections::HashMap, sync::Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Pass(PassRefusal),
    Code(StaticCode),
}

impl Refusal {
    pub fn parse(value: &str) -> Result<Self, StaticCode> {
        PassRefusal::parse(value)
            .map(Self::Pass)
            .or_else(|_| StaticCode::parse(value).map(Self::Code))
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pass(refusal) => refusal.as_str(),
            Self::Code(code) => code.as_str(),
        }
    }

    pub fn status(self) -> StatusCode {
        let Self::Code(code) = self else {
            return StatusCode::UNAUTHORIZED;
        };
        match code {
            StaticCode::FundingRequired | StaticCode::DeviceBound => StatusCode::FORBIDDEN,
            StaticCode::CallUnknown | StaticCode::NotFound => StatusCode::NOT_FOUND,
            StaticCode::Conflict => StatusCode::CONFLICT,
            StaticCode::ResultGone | StaticCode::PictureGone => StatusCode::GONE,
            StaticCode::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            StaticCode::SubjectExhausted
            | StaticCode::FreeMonthExhausted
            | StaticCode::FreeDayExhausted
            | StaticCode::BackgroundExhausted
            | StaticCode::ConcurrencyExhausted
            | StaticCode::RateLimited => StatusCode::TOO_MANY_REQUESTS,
            StaticCode::Busy
            | StaticCode::Paused
            | StaticCode::AccountingUnavailable
            | StaticCode::ProviderUnavailable => StatusCode::SERVICE_UNAVAILABLE,
            _ => StatusCode::BAD_REQUEST,
        }
    }

    pub fn answer(self, allowance: Option<AllowanceResponse>) -> Response {
        let mut response = (
            self.status(),
            Json(RefusalResponse {
                allowance,
                code: self.as_str(),
            }),
        )
            .into_response();
        response.extensions_mut().insert(self);
        response
    }
}

impl From<PassRefusal> for Refusal {
    fn from(refusal: PassRefusal) -> Self {
        Self::Pass(refusal)
    }
}

impl From<StaticCode> for Refusal {
    fn from(code: StaticCode) -> Self {
        Self::Code(code)
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        self.answer(None)
    }
}

impl IntoResponse for PassRefusal {
    fn into_response(self) -> Response {
        Refusal::Pass(self).into_response()
    }
}

#[derive(Default)]
pub struct RefusalCounts {
    counts: Mutex<HashMap<(&'static str, Option<&'static str>), u64>>,
}

impl RefusalCounts {
    pub fn count(&self, refusal: impl Into<Refusal>, reason: Option<&'static str>) {
        *self
            .counts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry((refusal.into().as_str(), reason))
            .or_default() += 1;
    }

    pub fn count_code(&self, code: StaticCode) -> bool {
        let counted = matches!(code.wire(), StaticCode::Busy | StaticCode::RateLimited);
        if counted {
            self.count(code.wire(), code.reason());
        }
        counted
    }

    pub fn flush(&self) {
        for ((code, reason), count) in self
            .counts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain()
        {
            tracing::info!(
                operation = "request.refused",
                code,
                reason,
                count,
                "refusals"
            );
        }
    }
}
