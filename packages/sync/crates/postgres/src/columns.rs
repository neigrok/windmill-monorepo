use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::TypeDecl;
use sync_core::digest::{AccountMark, Digest, PayloadDigest, RowHash};
use sync_core::errors::{DigestError, IdError};
use sync_core::id::{AccountId, AccountName, RecordId, ReplicaId, ScopeKey, TypeId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::number::Number;
use sync_core::seq::{FenceOrder, IntentNumber, NameOrder, Seq, Serial};
use sync_server::ports::store::{AccountState, Epoch};

use crate::errors::{ColumnError, NamedBy};

// One column of the engine's tables, read back into the engine's values and checked as it is read.
#[derive(Clone, Copy)]
pub struct Column {
    name: &'static str,
}

impl Column {
    pub const fn new(name: &'static str) -> Self {
        Self { name }
    }

    pub fn count(self, value: i64) -> Result<u64, ColumnError> {
        let count = u64::try_from(value).ok().filter(|count| *count <= Number::MAX_SAFE_COUNT);
        count.ok_or_else(|| self.unexpected(value.to_string(), "a safe count"))
    }

    pub fn seq(self, value: i64) -> Result<Seq, ColumnError> {
        let seq = u64::try_from(value).ok().and_then(Seq::new);
        seq.ok_or_else(|| self.unexpected(value.to_string(), "a seq"))
    }

    pub fn epoch_ms(self, value: i64) -> Result<EpochMs, ColumnError> {
        let ms = u64::try_from(value).ok().and_then(EpochMs::new);
        ms.ok_or_else(|| self.unexpected(value.to_string(), "a time in epoch ms"))
    }

    pub fn serial(self, value: i64) -> Result<Serial, ColumnError> {
        let serial = u64::try_from(value).ok().and_then(Serial::new);
        serial.ok_or_else(|| self.unexpected(value.to_string(), "a serial"))
    }

    pub fn name_order(self, value: i64) -> Result<NameOrder, ColumnError> {
        let order = u64::try_from(value).ok().and_then(NameOrder::new);
        order.ok_or_else(|| self.unexpected(value.to_string(), "a name order"))
    }

    pub fn fence_order(self, value: i64) -> Result<FenceOrder, ColumnError> {
        let order = u64::try_from(value).ok().and_then(FenceOrder::new);
        order.ok_or_else(|| self.unexpected(value.to_string(), "a fence order"))
    }

    pub fn intent_number(self, value: i64) -> Result<IntentNumber, ColumnError> {
        let n = u64::try_from(value).ok().and_then(IntentNumber::new);
        n.ok_or_else(|| self.unexpected(value.to_string(), "an intent number"))
    }

    pub fn type_decl<'r>(
        self,
        registry: &'r Registry,
        name: &str,
    ) -> Result<&'r Arc<TypeDecl>, ColumnError> {
        registry.type_decl(name).ok_or_else(|| ColumnError::UndeclaredType {
            column: self.name,
            type_name: name.into(),
        })
    }

    pub fn type_id(self, registry: &Registry, name: &str) -> Result<TypeId, ColumnError> {
        Ok(self.type_decl(registry, name)?.id())
    }

    pub fn scope_key(self, value: &str) -> Result<ScopeKey, ColumnError> {
        ScopeKey::parse(value).map_err(|error| self.id_error(error))
    }

    pub fn account(self, value: &str) -> Result<AccountId, ColumnError> {
        AccountId::new(value).map_err(|error| self.id_error(error))
    }

    pub fn account_name(self, value: &str) -> Result<AccountName, ColumnError> {
        AccountName::new(value).map_err(|error| ColumnError::Name {
            column: self.name,
            error,
        })
    }

    pub fn epoch(self, value: &str) -> Result<Epoch, ColumnError> {
        Epoch::new(value).map_err(|error| ColumnError::Epoch {
            column: self.name,
            error,
        })
    }

    pub fn replica(self, value: &str) -> Result<ReplicaId, ColumnError> {
        ReplicaId::new(value).map_err(|error| self.id_error(error))
    }

    // A record id's JCS bytes, proven: two spellings of one id would be two rows of one record.
    pub fn record_id(self, value: &[u8]) -> Result<RecordId, ColumnError> {
        let json = Json::parse(value).map_err(|error| ColumnError::Json {
            column: self.name,
            error,
        })?;
        let id = RecordId::new(&json).map_err(|error| self.id_error(error))?;

        if id.canonical().as_str().as_bytes() != value {
            let found = String::from_utf8_lossy(value).into_owned();
            return Err(self.unexpected(found, "a record id in its canonical form"));
        }
        Ok(id)
    }

    pub fn canonical(self, value: &[u8]) -> Result<Canonical, ColumnError> {
        Canonical::parse(value).map_err(|error| ColumnError::Canonical {
            column: self.name,
            error,
        })
    }

    pub fn json(self, value: &str) -> Result<Json, ColumnError> {
        Json::parse(value.as_bytes()).map_err(|error| ColumnError::Json {
            column: self.name,
            error,
        })
    }

    // A digest as `encode(column, 'hex')` reads it.
    pub fn digest(self, hex: &str) -> Result<Digest, ColumnError> {
        Digest::parse(hex).map_err(|error| self.digest_error(error))
    }

    pub fn row_hash(self, value: &[u8]) -> Result<RowHash, ColumnError> {
        let Ok(bytes) = <[u8; 32]>::try_from(value) else {
            return Err(self.unexpected(format!("{} bytes", value.len()), "a sha256"));
        };
        Ok(RowHash::from_bytes(bytes))
    }

    pub fn account_mark(self, value: &[u8]) -> Result<AccountMark, ColumnError> {
        let Ok(bytes) = <[u8; 32]>::try_from(value) else {
            return Err(self.unexpected(format!("{} bytes", value.len()), "a sha256"));
        };
        Ok(AccountMark::from_bytes(bytes))
    }

    pub fn payload_digest(self, hex: &str) -> Result<PayloadDigest, ColumnError> {
        PayloadDigest::parse(hex).map_err(|error| self.digest_error(error))
    }

    // A text as its hash was kept for: cut or altered since, it is none.
    pub fn proven(self, text: Vec<u8>, kept: &[u8]) -> Result<String, ColumnError> {
        let kept = self.row_hash(kept)?;
        let found = RowHash::sha256(&text);
        if found != kept {
            return Err(ColumnError::Unproven {
                column: self.name,
                found,
                kept,
            });
        }

        self.text(text)
    }

    pub fn text(self, value: Vec<u8>) -> Result<String, ColumnError> {
        String::from_utf8(value).map_err(|error| ColumnError::Utf8 {
            column: self.name,
            error: error.utf8_error(),
        })
    }

    pub fn account_state(self, value: &str) -> Result<AccountState, ColumnError> {
        match value {
            "open" => Ok(AccountState::Open),
            "fenced" => Ok(AccountState::Fenced),
            "erased" => Ok(AccountState::Erased),
            found => Err(self.unexpected(found.to_string(), "open, fenced or erased")),
        }
    }

    // `found` is told as it is: of a text that holds a product's content, its kind.
    pub fn unexpected(self, found: String, expected: &'static str) -> ColumnError {
        ColumnError::Unexpected {
            column: self.name,
            found,
            expected,
        }
    }

    // A column that holds another value than the one its key, its owner or the registry decides; nothing is a null.
    pub fn unnamed(self, found: Option<&str>, named: Option<&str>, by: NamedBy) -> ColumnError {
        ColumnError::Unnamed {
            column: self.name,
            found: found.unwrap_or("nothing").into(),
            named: named.unwrap_or("nothing").into(),
            by,
        }
    }

    pub fn digest_error(self, error: DigestError) -> ColumnError {
        ColumnError::Digest {
            column: self.name,
            error,
        }
    }

    pub fn id_error(self, error: IdError) -> ColumnError {
        ColumnError::Id {
            column: self.name,
            error,
        }
    }
}
