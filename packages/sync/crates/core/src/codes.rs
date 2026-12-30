use std::time::Duration;

use crate::declarations::registry::Registry;
use crate::errors::ProductCodeError;
use crate::limits::TRANSIENT_RETRY;

// The closed list of error codes an endpoint answers in its envelope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorCode {
    Malformed,
    Unauthenticated,
    AccountMismatch,
    ReplicaForeign,
    ReplicaForked,
    Gap,
    RequestTooLarge,
    UpgradeRequired,
    Unavailable,
}

impl ErrorCode {
    pub fn status(self) -> HttpStatus {
        match self {
            Self::Malformed => HttpStatus(400),
            Self::Unauthenticated => HttpStatus(401),
            Self::AccountMismatch | Self::ReplicaForeign | Self::ReplicaForked | Self::Gap => {
                HttpStatus(409)
            }
            Self::RequestTooLarge => HttpStatus(413),
            Self::UpgradeRequired => HttpStatus(426),
            Self::Unavailable => HttpStatus(503),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Malformed => "malformed",
            Self::Unauthenticated => "unauthenticated",
            Self::AccountMismatch => "account-mismatch",
            Self::ReplicaForeign => "replica-foreign",
            Self::ReplicaForked => "replica-forked",
            Self::Gap => "gap",
            Self::RequestTooLarge => "request-too-large",
            Self::UpgradeRequired => "upgrade-required",
            Self::Unavailable => "unavailable",
        }
    }

    // How long its client waits before it sends the request again; of the rest, none is sent again as is.
    pub fn retry_after(self) -> Option<Duration> {
        match self {
            Self::Unavailable => Some(TRANSIENT_RETRY),
            Self::Malformed
            | Self::Unauthenticated
            | Self::AccountMismatch
            | Self::ReplicaForeign
            | Self::ReplicaForked
            | Self::Gap
            | Self::RequestTooLarge
            | Self::UpgradeRequired => None,
        }
    }
}

// The HTTP status an answer carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HttpStatus(u16);

impl HttpStatus {
    pub const OK: Self = Self(200);

    pub fn get(self) -> u16 {
        self.0
    }
}

// The engine's refusal codes, and a code a product's registry declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefusalCode {
    NotFound,
    ScopeDead,
    Forbidden,
    Invalid,
    TooLarge,
    ClockSkew,
    IdTaken,
    IdSpent,
    UnknownRecord,
    RecordDead,
    ParentDead,
    Stale,
    Cap,
    BaseUnknown,
    OutOfTurn,
    RequestConflict,
    RequestRunning,
    Internal,
    Product(ProductCode),
}

impl RefusalCode {
    // What a replica recovers from, sending its intent again.
    pub const RECOVERED: [Self; 3] = [Self::ClockSkew, Self::BaseUnknown, Self::OutOfTurn];

    pub fn name(&self) -> &str {
        match self {
            Self::NotFound => "not-found",
            Self::ScopeDead => "scope-dead",
            Self::Forbidden => "forbidden",
            Self::Invalid => "invalid",
            Self::TooLarge => "too-large",
            Self::ClockSkew => "clock-skew",
            Self::IdTaken => "id-taken",
            Self::IdSpent => "id-spent",
            Self::UnknownRecord => "unknown-record",
            Self::RecordDead => "record-dead",
            Self::ParentDead => "parent-dead",
            Self::Stale => "stale",
            Self::Cap => "cap",
            Self::BaseUnknown => "base-unknown",
            Self::OutOfTurn => "out-of-turn",
            Self::RequestConflict => "request-conflict",
            Self::RequestRunning => "request-running",
            Self::Internal => "internal",
            Self::Product(code) => code.as_str(),
        }
    }
}

// A refusal code a product's registry declares, which no engine code can be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProductCode(Box<str>);

impl ProductCode {
    pub fn new(registry: &Registry, code: &str) -> Result<Self, ProductCodeError> {
        let products = registry.products();
        let declared =
            products.iter().any(|product| product.codes().iter().any(|own| **own == *code));
        if !declared {
            return Err(ProductCodeError::new(code));
        }

        Ok(Self(code.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
