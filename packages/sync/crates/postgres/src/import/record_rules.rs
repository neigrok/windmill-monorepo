use sync_core::clock::{EpochMs, SkewBound};
use sync_core::declarations::fields::{FieldDecl, Writer};
use sync_core::declarations::registry::Registry;
use sync_core::declarations::types::DeadRows;
use sync_core::jcs::ObjectWriter;
use sync_core::limits::MAX_RECORD_BYTES;
use sync_core::record::{Part, Record};
use sync_core::row::Row;
use sync_core::seq::Seq;
use sync_core::stamp::Stamp;
use sync_server::ports::store::{Stored, StoredRow};

use crate::import::errors::ImportRule;

// What a record breaks by itself, whatever stands around it: no admission would have left it so.
pub struct RecordRules<'r> {
    registry: &'r Registry,
    now: EpochMs,
    skew: SkewBound,
}

impl<'r> RecordRules<'r> {
    pub fn new(registry: &'r Registry, now: EpochMs) -> Self {
        Self {
            registry,
            now,
            skew: SkewBound::new(now),
        }
    }

    // The record as it was read, and as it would be stored.
    pub fn find_faults(&self, read: &Stored, stored: &StoredRow) -> Vec<ImportRule> {
        let record = read.record();
        let mut rules = Vec::new();

        if let Err(error) = self.registry.check_id(record.type_decl(), &read.id().to_json()) {
            rules.push(ImportRule::IdOffRule(error));
        }
        // An admission measures a new record before it numbers it.
        let mut bytes = stored.record_form().as_str().len();
        if !record.part_members(Part::Serials).is_empty() {
            let mut serials = ObjectWriter::new();
            record.write_part(Part::Serials, &mut serials);
            bytes = bytes + 1 - serials.finish().as_str().len();
        }
        if bytes > MAX_RECORD_BYTES.get() {
            rules.push(ImportRule::RecordTooLarge { bytes });
        }

        match read {
            Stored::Row(row) => rules.extend(self.find_row_faults(row)),
            Stored::Spent(_) if record.type_decl().dead_rows() != Some(DeadRows::Spent) => {
                rules.push(ImportRule::DeadSpent);
            }
            Stored::Spent(_) => {}
        }
        rules.extend(self.find_stamp_faults(record));
        rules.extend(self.find_field_faults(record));
        rules.extend(Self::find_text_faults(record, read.seq()));
        if record.is_alive() {
            rules.extend(Self::find_alive_faults(record));
        }
        rules
    }

    // A time past now, checked as an admission checks one that a client sends.
    pub fn find_time_fault(&self, what: &'static str, ms: u64) -> Option<ImportRule> {
        let now = self.now;
        self.skew.is_past(ms).then_some(ImportRule::TimePastNow { what, ms, now })
    }

    // A server's own clock dates a revision, so one after the import's is refused by any time at all.
    pub fn find_revision_time_fault(&self, archived_at: EpochMs) -> Option<ImportRule> {
        let now = self.now;
        (archived_at > now).then_some(ImportRule::RevisionAhead { archived_at, now })
    }

    // Its times and what a dead row keeps; an ru may precede its rc, as one written after a clock was set back does.
    fn find_row_faults(&self, row: &Row) -> Vec<ImportRule> {
        let record = row.record();
        let type_decl = record.type_decl();
        let mut rules = Vec::new();

        rules.extend(self.find_time_fault("rc", row.rc().get()));
        rules.extend(self.find_time_fault("ru", row.ru().get()));

        if record.is_alive() {
            return rules;
        }
        if type_decl.dead_rows() == Some(DeadRows::Spent) {
            rules.push(ImportRule::DeadKept);
        }
        if !type_decl.revivable() && *record != record.clone().without_fields() {
            rules.push(ImportRule::DeadHolding);
        }
        rules
    }

    fn find_stamp_faults(&self, record: &Record) -> Vec<ImportRule> {
        let lattices = record.lattices();
        let life = lattices.life().map(|life| life.stamp());
        let born = lattices.born().map(|born| born.stamp());
        let registers = lattices.registers().map(|(_, register)| register.stamp());
        let stamps: Vec<Stamp> = life.into_iter().chain(born).chain(registers).collect();

        let mut rules = Vec::new();
        if stamps.iter().any(Stamp::is_unset) {
            rules.push(ImportRule::StampUnset);
        }
        let latest = stamps.iter().map(Stamp::ms).max();
        rules.extend(latest.and_then(|ms| self.find_time_fault("stamp", ms)));
        rules
    }

    // A field a registry has retired since stays in the records that hold it, so one may stand here too.
    fn find_field_faults(&self, record: &Record) -> Vec<ImportRule> {
        let type_decl = record.type_decl();
        let mut rules = Vec::new();

        for (part, field) in record.undeclared_fields() {
            if !type_decl.retired().iter().any(|retired| **retired == *field) {
                rules.push(ImportRule::UnknownField {
                    part: part.name(),
                    field: field.into(),
                });
            }
        }
        for (field, register) in record.lattices().registers() {
            if let Err(error) = self.registry.check_field_value(field, register.value()) {
                rules.push(ImportRule::ValueOffRule {
                    field: field.name().into(),
                    error,
                });
            }
        }
        rules
    }

    fn find_text_faults(record: &Record, seq: Seq) -> Vec<ImportRule> {
        let mut rules = Vec::new();
        for (field, text) in record.texts() {
            rules.extend(Self::find_length_fault(field, text.text()));
            if text.rev() == Seq::ZERO || text.rev() > seq {
                rules.push(ImportRule::RevOutside {
                    field: field.name().into(),
                    rev: text.rev().get(),
                    seq: seq.get(),
                });
            }
        }
        rules
    }

    pub fn find_length_fault(field: &FieldDecl, text: &str) -> Option<ImportRule> {
        let bounds = field.bounds().filter(|bounds| bounds.is_exceeded_by(text))?;
        Some(ImportRule::TextTooLong {
            field: field.name().into(),
            max: bounds.max()?,
            unit: bounds.unit().name(),
        })
    }

    // What an alive record has: its life and its born where its type has them, a whole put, its serials.
    fn find_alive_faults(record: &Record) -> Vec<ImportRule> {
        let type_decl = record.type_decl();
        let lattices = record.lattices();
        let mut rules = Vec::new();

        if type_decl.life() && lattices.life().is_none() {
            rules.push(ImportRule::Lifeless);
        }
        if type_decl.identity().is_born() && lattices.born().is_none() {
            rules.push(ImportRule::Unborn);
        }

        if type_decl.whole_put() {
            let life = lattices.life().map(|life| life.stamp());
            let written = type_decl
                .fields()
                .iter()
                .filter(|field| field.writer() == Writer::Client && field.kind().is_lattice());
            let apart = written
                .filter(|field| lattices.register(field).map(|register| register.stamp()) != life);
            rules.extend(apart.map(|field| ImportRule::PutInPart {
                field: field.name().into(),
            }));
        }

        let unnumbered = type_decl.serial_fields().filter(|field| record.serial(field).is_none());
        rules.extend(unnumbered.map(|field| ImportRule::Unnumbered {
            field: field.name().into(),
        }));
        rules
    }
}
