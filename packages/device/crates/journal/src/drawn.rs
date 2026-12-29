use product_journal::day::Day;
use product_journal::errors::{Breach, Field, Violation};
use product_journal::first_run::{FirstRun, WrittenFirstRun};
use product_journal::page::{Page, WrittenPage};
use sync_core::id::{RecordId, ScopeRef};
use sync_core::json::Json;
use sync_core::record::Record;
use sync_replica::errors::FrameFault;
use sync_replica::model::references::RecordName;

// The journal's one scope, and the names its records stand under.
pub struct JournalScope {
    scope: ScopeRef,
}

impl JournalScope {
    pub const PRODUCT: &'static str = "journal";
    pub const PAGE: &'static str = "page";
    pub const FIRST_RUN: &'static str = "journalState";

    pub fn new() -> Result<JournalScope, FrameFault> {
        let scope = ScopeRef::new("self/journal");
        let scope = scope.map_err(|_| FrameFault::shape("scope", "the journal's"))?;

        Ok(JournalScope { scope })
    }

    pub fn scope(&self) -> &ScopeRef {
        &self.scope
    }

    pub fn page(&self, day: Day) -> RecordName {
        RecordName::new(JournalScope::PAGE, RecordId::named(&day.text()))
    }

    pub fn first_run(&self) -> RecordName {
        RecordName::new(
            JournalScope::FIRST_RUN,
            RecordId::named(JournalScope::FIRST_RUN),
        )
    }
}

// A record of the journal as the store draws it, read into the journal's own values.
pub struct DrawnRecord<'r> {
    record: &'r Record,
}

impl<'r> DrawnRecord<'r> {
    pub fn new(record: &'r Record) -> DrawnRecord<'r> {
        DrawnRecord { record }
    }

    pub fn page(&self, day: Day) -> Result<Page, Violation> {
        let written = WrittenPage {
            body: self.text(Field::Body),
            mood: self.number(Field::Mood)?,
            energy: self.number(Field::Energy)?,
            source: self.word(Field::Source)?,
        };

        Page::new(day, written)
    }

    pub fn first_run(&self) -> Result<FirstRun, Violation> {
        FirstRun::new(&WrittenFirstRun {
            placeholder: self.word(Field::Placeholder)?,
            privacy_line: self.word(Field::PrivacyLine)?,
            first_page: self.word(Field::FirstPage)?,
            scales: self.word(Field::Scales)?,
        })
    }

    fn text(&self, field: Field) -> Option<String> {
        let declared = self.record.type_decl().field(field.name())?;
        self.record.text(declared).map(|text| text.text().to_owned())
    }

    fn word(&self, field: Field) -> Result<Option<String>, Violation> {
        match self.value(field) {
            None | Some(Json::Null) => Ok(None),
            Some(value) => match value.as_str() {
                Some(word) => Ok(Some(word.to_owned())),
                None => Err(Violation::new(field, Breach::NotOneOf)),
            },
        }
    }

    fn number(&self, field: Field) -> Result<Option<i64>, Violation> {
        match self.value(field) {
            None | Some(Json::Null) => Ok(None),
            Some(value) => match value.as_number().and_then(|number| number.safe_integer()) {
                Some(number) => Ok(Some(number)),
                None => Err(Violation::new(field, Breach::NotOneOf)),
            },
        }
    }

    fn value(&self, field: Field) -> Option<&'r Json> {
        let declared = self.record.type_decl().field(field.name())?;
        self.record.lattices().register(declared).map(|register| register.value())
    }
}
