use sync_core::declarations::registry::Registry;
use sync_core::json::Json;

use crate::errors::ProductCodeError;

// An intent's answer when a rule stops it: a code of the closed list, and its detail if any.
#[derive(Clone, Debug, PartialEq)]
pub struct Refusal {
    code: RefusalCode,
    detail: Option<Json>,
}

impl Refusal {
    pub fn new(code: RefusalCode) -> Self {
        Self { code, detail: None }
    }

    pub fn with_detail(self, detail: Json) -> Self {
        Self {
            detail: Some(detail),
            ..self
        }
    }

    pub fn code(&self) -> &RefusalCode {
        &self.code
    }

    pub fn detail(&self) -> Option<&Json> {
        self.detail.as_ref()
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
    RequestConflict,
    RequestRunning,
    Internal,
    Product(ProductCode),
}

impl RefusalCode {
    // The code a refusal names: one of the engine's, else one a product of the registry declares.
    pub fn new(registry: &Registry, name: &str) -> Result<Self, ProductCodeError> {
        let engine = [
            Self::NotFound,
            Self::ScopeDead,
            Self::Forbidden,
            Self::Invalid,
            Self::TooLarge,
            Self::ClockSkew,
            Self::IdTaken,
            Self::IdSpent,
            Self::UnknownRecord,
            Self::RecordDead,
            Self::ParentDead,
            Self::Stale,
            Self::Cap,
            Self::BaseUnknown,
            Self::RequestConflict,
            Self::RequestRunning,
            Self::Internal,
        ];
        let named = engine.into_iter().find(|code| code.name() == name);

        match named {
            Some(code) => Ok(code),
            None => ProductCode::new(registry, name).map(Self::Product),
        }
    }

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
