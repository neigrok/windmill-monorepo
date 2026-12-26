use std::sync::Arc;

use product_journal::day::Day;
use product_journal::document::{Document, Source};
use product_journal::errors::DayError;
use sync_core::digest::RegistryFingerprint;
use sync_core::id::{RecordId, ScopeKey};
use sync_core::json::Json;
use sync_core::row::Row;
use sync_server::ports::product::TypeTable;
use sync_server::ports::store::RowAddress;

use crate::declarations::JournalType;
use crate::errors::CodecError;

// Reads the engine's records as the pages they are.
pub struct PageCodec {
    declarations: Arc<TypeTable<JournalType>>,
}

impl PageCodec {
    pub fn new(declarations: Arc<TypeTable<JournalType>>) -> Self {
        Self { declarations }
    }

    pub fn declarations(&self) -> &TypeTable<JournalType> {
        &self.declarations
    }

    pub fn registry_fingerprint(&self) -> RegistryFingerprint {
        self.declarations.registry().fingerprint()
    }

    // The day a page is keyed by. The registry holds its form, and only the calendar tells whether it exists.
    pub fn day(id: &RecordId) -> Result<Day, DayError> {
        match id.to_json() {
            Json::String(text) => Day::new(&text),
            Json::Null | Json::Bool(_) | Json::Number(_) | Json::Array(_) | Json::Object(_) => {
                Err(DayError::Form)
            }
        }
    }

    // The day of a page that was stored, which is one that exists.
    pub fn row_day(row: &RowAddress) -> Result<Day, CodecError> {
        Self::day(row.key().id()).map_err(|error| CodecError::Day {
            row: row.clone(),
            error,
        })
    }

    // A page's words and how they arrived, or none of a record that is no page. One only rated has no words.
    pub fn page(&self, scope: &ScopeKey, row: &Row) -> Result<Option<(Day, Document)>, CodecError> {
        match self.declarations.product_type(row.type_decl().id()) {
            JournalType::Page => {}
            JournalType::Invitations => return Ok(None),
        }

        let address = RowAddress::new(scope.clone(), row.key());
        let day = Self::row_day(&address)?;

        let body = self.declarations.field(JournalType::Page, "body");
        let words = row.record().text(body).map_or("", |body| body.text());

        let source = self.declarations.field(JournalType::Page, "source");
        let arrived = row.record().lattices().register(source).map(|source| source.value());
        let source = match arrived.map(Json::as_str) {
            None | Some(Some("typed")) => Source::Typed,
            Some(Some("spoken")) => Source::Spoken,
            Some(Some(_) | None) => return Err(CodecError::Source { row: address }),
        };

        Ok(Some((day, Document::new(words.to_owned(), source))))
    }
}
