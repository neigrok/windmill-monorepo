use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use sync_core::delta::{Delta, TextBase, TextWrite};
use sync_core::errors::MergeError;
use sync_core::join::Joined;
use sync_core::json::Object;
use sync_core::limits::ByteCount;
use sync_core::record::{Lattices, Life, Record, Register, Text};
use sync_core::row::Row;
use sync_core::seq::Seq;
use sync_core::stamp::{ServerStamp, Stamp};
use sync_core::text::merge::MergedText;

use crate::admission::working::{HeadWrite, HeldRow, JoinedRecord, Pending, Records, Working};
use crate::ports::product::{HistoryWrite, IntentDelta, ServerDelta, WriteStamp};
use crate::ports::runtime::Compute;
use crate::ports::store::{Revision, RevisionKey, TextField};
use crate::refusal::{Refusal, RefusalCode};
use crate::revisions::HistoryChange;

// One pass of step 9 under its minted stamp; it owns the working set, so it runs off the loop whole.
#[derive(Debug)]
pub struct JoinPass {
    working: Working,
    minted: Option<ServerStamp>,
    record_bound: ByteCount,
}

impl JoinPass {
    pub fn new(working: Working, minted: Option<ServerStamp>, record_bound: ByteCount) -> Self {
        Self {
            working,
            minted,
            record_bound,
        }
    }

    // Whether the pass merges or replaces a text: CPU-bound work, sent off the I/O loop.
    pub fn merges_text(&self) -> bool {
        self.working.pending().any(|pending| !pending.texts().is_empty())
    }

    pub fn run(self) -> Result<Working, Refusal> {
        let JoinPass {
            mut working,
            minted,
            record_bound,
        } = self;
        let mut records = working.take_records();

        for pending in working.pending() {
            let joined_so_far = JoinedSoFar::new(&working, &records, minted.as_ref(), record_bound);
            let record = joined_so_far.join(&pending)?;
            records = records.with_record(record);
        }

        Ok(working.with_joined(records, minted))
    }
}

impl Compute for JoinPass {
    type Output = Result<Working, Refusal>;

    fn compute(self) -> Self::Output {
        self.run()
    }
}

// The stored and same-intent stamps a minting pass observes before its one tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observed {
    stamps: Vec<Stamp>,
}

impl Observed {
    pub fn new(working: &Working) -> Option<Self> {
        let intent = working.intent();
        let minting: Vec<Pending<'_>> = working
            .pending()
            .filter(|pending| pending.server_delta().is_some_and(ServerDelta::mints))
            .collect();

        let write_map_mints = !working.intent_joined()
            && working.command().is_some_and(|command| {
                command.write().iter().any(|entry| {
                    let born = entry.born() == Some(WriteStamp::Minted);
                    born || entry.fields().values().any(|stamp| *stamp == WriteStamp::Minted)
                })
            });
        if minting.is_empty() && !write_map_mints {
            return None;
        }

        let mut stamps = Vec::new();
        for pending in minting {
            let Some(delta) = pending.server_delta() else {
                unreachable!("a minting delta is the server's");
            };
            let address = pending.address(intent.scope());
            let stored = working.row(&address).map(|held| held.record().lattices());
            let same_intent = intent.deltas().iter().filter_map(|other| match other {
                IntentDelta::Replica { id, delta: other } => {
                    let same_record = intent.scope() == address.scope()
                        && other.type_decl().id() == address.key().type_id()
                        && id == address.key().id();
                    same_record.then(|| other.lattices())
                }
                IntentDelta::Server(_) => None,
            });

            for lattices in stored.into_iter().chain(same_intent) {
                let life = lattices.life().filter(|_| delta.life().is_some());
                stamps.extend(life.map(Life::stamp));
                for field_id in delta.registers().keys() {
                    let field = delta.type_decl().field_by_id(*field_id);
                    let register = field.and_then(|field| lattices.register(field));
                    stamps.extend(register.map(Register::stamp));
                }
            }
        }

        Some(Self { stamps })
    }

    pub fn stamps(&self) -> &[Stamp] {
        &self.stamps
    }
}

// One delta joined into its record: as joined so far this admission, else as stored, else empty.
struct JoinedSoFar<'j> {
    working: &'j Working,
    records: &'j Records,
    minted: Option<&'j ServerStamp>,
    record_bound: ByteCount,
}

impl<'j> JoinedSoFar<'j> {
    fn new(
        working: &'j Working,
        records: &'j Records,
        minted: Option<&'j ServerStamp>,
        record_bound: ByteCount,
    ) -> Self {
        Self {
            working,
            records,
            minted,
            record_bound,
        }
    }

    fn join(&self, pending: &Pending<'_>) -> Result<JoinedRecord, Refusal> {
        let address = pending.address(self.working.intent().scope());
        let identified = match pending {
            Pending::Intent(_) => {
                let Some(identified) = self.working.identified().get(address.key()) else {
                    unreachable!("a pass joins only the intent deltas identity admitted");
                };
                *identified
            }
            Pending::Effect(appended) => appended.identified(),
        };

        let delta: Cow<'_, Delta> = match pending {
            Pending::Intent(IntentDelta::Replica { delta, .. }) => Cow::Borrowed(delta),
            Pending::Intent(IntentDelta::Server(delta)) => Cow::Owned(self.stamped(delta)?),
            Pending::Effect(appended) => Cow::Owned(self.stamped(appended.effect().delta())?),
        };

        let held = self.working.row(&address);
        let joined_before = self.records.get(&address);
        let empty;
        let before = match (joined_before, held) {
            (Some(joined), _) => joined.after().record(),
            (None, Some(held)) => held.record(),
            (None, None) => {
                empty = Record::new(Lattices::new(delta.type_decl()));
                &empty
            }
        };

        let Ok(joined) = Joined::new(before, &delta) else {
            unreachable!("a delta joins a record of its own type under one registry");
        };
        let mut after = joined.after();
        let type_decl = Arc::clone(after.type_decl());

        // A head this admission wrote has no committed rev: no base names it and no history takes it.
        let seq = self.working.next_seq(address.scope());
        let is_committed = |head: &Text| head.rev() > Seq::ZERO && head.rev() < seq;
        let mut histories = BTreeMap::new();
        let merge_history = HistoryWrite::Archive(Object::default());
        for (field_id, write) in pending.texts() {
            let Some(field) = type_decl.field_by_id(field_id) else {
                unreachable!("a delta writes texts of its own type's fields alone");
            };
            let text_field = TextField::new(address.clone(), field_id);
            let stored =
                before.text(field).cloned().unwrap_or_else(|| Text::new("", Seq::ZERO, false));

            let head = match write {
                HeadWrite::Merge(write) => self.merged(&text_field, &stored, write, seq)?,
                HeadWrite::Replace(replacement) => Text::new(replacement.text(), seq, false),
            };
            if field.bounds().is_some_and(|bounds| bounds.is_exceeded_by(head.text())) {
                return Err(Refusal::new(RefusalCode::TooLarge));
            }

            let unmoved = head.text() == stored.text() && head.merged() == stored.merged();
            let history = match write {
                HeadWrite::Merge(_) if unmoved => continue,
                HeadWrite::Merge(_) => &merge_history,
                HeadWrite::Replace(replacement) => replacement.history(),
            };
            let Ok(written) = after.with_text(field, head) else {
                unreachable!("a text write names a text field of its record's own type");
            };
            after = written;

            let archived = |archive: &Object| {
                let key = RevisionKey::new(text_field.clone(), stored.rev());
                let archived_at = self.working.server_now();
                let revision = Revision::new(key, stored.text(), archive.clone(), archived_at);
                HistoryChange::Archived(revision)
            };
            let change = match history {
                HistoryWrite::Archive(archive) => is_committed(&stored).then(|| archived(archive)),
                HistoryWrite::ArchiveNonempty(archive) => {
                    let is_kept = is_committed(&stored) && !stored.text().is_empty();
                    is_kept.then(|| archived(archive))
                }
                HistoryWrite::Forget => Some(HistoryChange::Forgotten),
            };
            if let Some(change) = change {
                histories.insert(text_field, change);
            }
        }

        if let Pending::Effect(appended) = pending {
            for (field_id, serial) in appended.effect().delta().serials() {
                let Some(field) = type_decl.field_by_id(*field_id) else {
                    unreachable!("a server delta holds serials of its own type's fields alone");
                };
                let Ok(numbered) = after.with_serial(field, *serial) else {
                    unreachable!("a server delta holds serials of serial fields alone");
                };
                after = numbered;
            }
        }

        let parent = after.type_decl().parent().and_then(|field| after.lattices().register(field));
        let parent = parent.map(|register| register.value().clone());
        if !after.is_alive() && !after.type_decl().revivable() {
            after = after.without_fields();
        }

        let original = held.map(HeldRow::record);
        let changed = original.is_none_or(|original| !original.same_values(&after));

        let server_now = self.working.server_now();
        let rc = held.and_then(HeldRow::row).map_or(server_now, Row::rc);
        let after = Row::new(address.key().id().clone(), after, seq, rc, server_now);
        let is_new = match joined_before {
            Some(joined) => joined.is_new(),
            None => identified.is_new(),
        };
        let record = JoinedRecord::new(address, after, is_new, changed);

        // The bound holds the row as step 13 stores it, before step 11 numbers a new record.
        let measured_length = record.measured_length();
        if measured_length.is_some_and(|length| length > self.record_bound.get()) {
            return Err(Refusal::new(RefusalCode::TooLarge));
        }

        let record = record
            .with_earlier(joined_before)
            .with_histories(histories)
            .with_write(identified.op(), pending.source())
            .with_parent(parent);
        Ok(record)
    }

    fn stamped(&self, delta: &ServerDelta) -> Result<Delta, Refusal> {
        delta.stamped(self.minted).map_err(|_| Refusal::new(RefusalCode::Invalid))
    }

    // The head a write merges to over its base: a text, or a kept revision this admission neither wrote nor forgot.
    fn merged(
        &self,
        text_field: &TextField,
        stored: &Text,
        write: &TextWrite,
        seq: Seq,
    ) -> Result<Text, Refusal> {
        let base_revision = match write.base() {
            TextBase::Rev(rev) if *rev >= seq => {
                return Err(Refusal::new(RefusalCode::BaseUnknown));
            }
            TextBase::Rev(rev) => {
                let joined_before = self.records.get(text_field.row());
                let history = joined_before.and_then(|joined| joined.histories().get(text_field));
                let is_forgotten = history == Some(&HistoryChange::Forgotten);
                let key = RevisionKey::new(text_field.clone(), *rev);
                self.working.revision(&key).filter(|_| !is_forgotten).map(Revision::text)
            }
            TextBase::Text(_) => None,
        };

        let merged =
            MergedText::new(stored, write, base_revision).map_err(|error| match error {
                MergeError::BaseUnknown { .. } => Refusal::new(RefusalCode::BaseUnknown),
            })?;
        Ok(Text::new(merged.text(), seq, merged.merged()))
    }
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::declarations::registry::Registry;
    use sync_core::id::{AccountId, ProductName, RecordId, ReplicaId, TreeId};
    use sync_core::jcs::Canonical;
    use sync_core::json::Json;
    use sync_core::limits::MAX_RECORD_BYTES;
    use sync_core::record::{Born, LifeState};
    use sync_core::seq::IntentNumber;

    use super::*;
    use crate::admission::identity::{self, Identified, Op};
    use crate::admission::shape;
    use crate::admission::working::{Appended, Effect, ScopedEffects};
    use crate::ports::product::{
        CommandDelta, CommandOutcome, Effects, IdState, Origin, TextReplacement,
    };
    use crate::ports::store::{HeldScope, LockMode, ScopeHead, StoredRow};

    fn probe() -> Registry {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        Registry::load(&Json::parse(document).unwrap()).unwrap()
    }

    // The heads a record's joins put into its texts' histories.
    fn archived(record: &JoinedRecord) -> Vec<&Revision> {
        let archived = record.histories().values().filter_map(|change| match change {
            HistoryChange::Archived(revision) => Some(revision),
            HistoryChange::Forgotten => None,
        });
        archived.collect()
    }

    #[test]
    fn a_minting_pass_observes_the_stored_and_same_intent_stamps_of_what_its_server_delta_writes() {
        let registry = probe();
        let john = AccountId::new("John Doe").unwrap();
        let origin = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let server_now = EpochMs::new(1_000_000).unwrap();
        let intent = Json::parse(
            br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": "1000:0:r_aaaaaaaaaaaa",
                "f": {"title": ["Bigger task", "3500:0:r_aaaaaaaaaaaa"]}}]}"#,
        )
        .unwrap();
        let intent = shape::check(&registry, &john, &origin, &intent, server_now).unwrap();

        let head = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let scope = head.key().clone();
        let row = Json::parse(
            br#"{"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
                "born": "1000:0:r_aaaaaaaaaaaa", "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]},
                "seq": 1, "rc": 1000, "ru": 1000}"#,
        )
        .unwrap();
        let row = StoredRow::new(scope.clone(), &Row::decode(&registry, &row).unwrap());
        let working = Working::new(&john, intent, server_now)
            .with_locked(vec![HeldScope::new(head, LockMode::NoKeyUpdate, false)])
            .with_rows(vec![row])
            .unwrap();
        let identified = identity::apply(&working).unwrap();
        let working = working.with_identified(identified);

        let card = registry.type_decl("card").unwrap();
        let title = card.field("title").unwrap();
        let born = Stamp::parse("1000:0:r_aaaaaaaaaaaa").unwrap();
        let id = RecordId::new(&Json::String("card0001".into())).unwrap();
        let closed = ServerDelta::new(Arc::clone(card), id)
            .with_born(WriteStamp::Carried(born))
            .with_life(LifeState::Dead, WriteStamp::Minted)
            .with_register(title, Json::String("Done".into()), WriteStamp::Minted)
            .unwrap();
        let alive = IdState::Alive {
            born: Some(Born::new(born)),
        };
        let appended = Appended::new(
            scope,
            Identified::new(Op::Delete, alive),
            Effect::Check(closed),
        );
        let working = working.with_appended(vec![appended]);

        let observed = Observed::new(&working).unwrap();

        let stamps: Vec<Json> = observed.stamps().iter().map(Stamp::to_json).collect();
        let expected = [
            "1000:0:r_aaaaaaaaaaaa",
            "1000:0:r_aaaaaaaaaaaa",
            "3500:0:r_aaaaaaaaaaaa",
        ];
        assert_eq!(stamps, expected.map(|stamp| Json::String(stamp.into())));
    }

    #[test]
    fn a_replacement_equal_to_the_stored_text_archives_it_beside_a_change_and_changes_nothing_alone()
     {
        let registry = probe();
        let john = AccountId::new("John Doe").unwrap();
        let origin = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let server_now = EpochMs::new(1_000_000).unwrap();
        let mark = registry.type_decl("mark").unwrap();
        let memo = mark.field("memo").unwrap();
        let replaced = |intent: &str| {
            let intent = Json::parse(intent.as_bytes()).unwrap();
            let intent = shape::check(&registry, &john, &origin, &intent, server_now).unwrap();

            let head = ScopeHead::overlay(john.clone(), TreeId::new("b_00000001").unwrap())
                .with_seq(Seq::new(1).unwrap());
            let scope = head.key().clone();
            let row = Json::parse(
                br#"{"t": "mark", "id": "oak", "x": {"memo": {"text": "Same memo", "rev": 1, "merged": false}},
                    "seq": 1, "rc": 1000, "ru": 1000}"#,
            )
            .unwrap();
            let row = StoredRow::new(scope.clone(), &Row::decode(&registry, &row).unwrap());
            let working = Working::new(&john, intent, server_now)
                .with_locked(vec![HeldScope::new(head, LockMode::NoKeyUpdate, false)])
                .with_rows(vec![row])
                .unwrap();
            let identified = identity::apply(&working).unwrap();
            let working = working.with_identified(identified);

            let id = RecordId::new(&Json::String("oak".into())).unwrap();
            let history = HistoryWrite::Archive(Object::default());
            let replacement = TextReplacement::new("Same memo", history);
            let replaced = CommandDelta::new(ServerDelta::new(Arc::clone(mark), id))
                .with_replacement(memo, replacement)
                .unwrap();
            let mut effects = Effects::new();
            effects.push(scope.clone(), replaced);
            let outcome = CommandOutcome::new(effects, Vec::new(), None);
            let effects = ScopedEffects::commanded(&scope, outcome.effects());
            let appended = identity::apply_effects(&working, &effects).unwrap();
            let working = working.with_command(outcome).with_appended(appended);

            let working = JoinPass::new(working, None, MAX_RECORD_BYTES).run().unwrap();

            let Some(record) = working.records().in_order().next() else {
                unreachable!("the pass joined the mark");
            };
            let text = record.after().record().text(memo).unwrap().clone();
            let archived: Vec<String> =
                archived(record).iter().map(|revision| revision.text().to_string()).collect();
            (record.changed(), text, archived)
        };

        let beside_a_change = replaced(
            r#"{"scope": "self/overlay/b_00000001", "d": [{"t": "mark", "id": "oak",
                "f": {"done": [true, "3000:0:r_aaaaaaaaaaaa"]}}]}"#,
        );
        let (changed_alone, ..) = replaced(
            r#"{"scope": "self/overlay/b_00000001", "cmd": {"name": "probe.captureOverlay", "args": {}}}"#,
        );

        let head = Text::new("Same memo", Seq::new(2).unwrap(), false);
        assert_eq!(beside_a_change, (true, head, vec!["Same memo".to_string()]));
        assert!(!changed_alone);
    }

    #[test]
    fn a_replacement_keeps_to_its_fields_bound_and_archives_the_head_with_its_metadata_an_empty_one_if_asked()
     {
        let registry = probe();
        let john = AccountId::new("John Doe").unwrap();
        let server = Origin::Server { request: None };
        let server_now = EpochMs::new(1_000_000).unwrap();
        let mark = registry.type_decl("mark").unwrap();
        let memo = mark.field("memo").unwrap();
        let replaced = |stored: &str, text: &str, history: fn(Object) -> HistoryWrite| {
            let intent = Json::parse(
                br#"{"scope": "self/overlay/b_00000001", "cmd": {"name": "probe.captureOverlay", "args": {}}}"#,
            )
            .unwrap();
            let intent = shape::check(&registry, &john, &server, &intent, server_now).unwrap();

            let head = ScopeHead::overlay(john.clone(), TreeId::new("b_00000001").unwrap())
                .with_seq(Seq::new(1).unwrap());
            let scope = head.key().clone();
            let row = format!(
                r#"{{"t": "mark", "id": "oak", "x": {{"memo": {{"text": "{stored}", "rev": 1, "merged": false}}}},
                    "seq": 1, "rc": 1000, "ru": 1000}}"#
            );
            let row = Json::parse(row.as_bytes()).unwrap();
            let row = StoredRow::new(scope.clone(), &Row::decode(&registry, &row).unwrap());
            let working = Working::new(&john, intent, server_now)
                .with_locked(vec![HeldScope::new(head, LockMode::NoKeyUpdate, false)])
                .with_rows(vec![row])
                .unwrap();

            let Json::Object(archive) = Json::parse(br#"{"reason": "Synthetic"}"#).unwrap() else {
                unreachable!("the metadata is an object");
            };
            let replaced =
                CommandDelta::new(ServerDelta::new(Arc::clone(mark), RecordId::named("oak")))
                    .with_replacement(memo, TextReplacement::new(text, history(archive)))
                    .unwrap();
            let mut effects = Effects::new();
            effects.push(scope.clone(), replaced);
            let effects = ScopedEffects::commanded(&scope, &effects);
            let appended = identity::apply_effects(&working, &effects).unwrap();
            let working = working.with_appended(appended);

            let working = JoinPass::new(working, None, MAX_RECORD_BYTES).run()?;
            let Some(record) = working.records().in_order().next() else {
                unreachable!("the pass joined the mark");
            };
            let archived = archived(record).into_iter().map(|revision| {
                let archive = Canonical::new(&Json::Object(revision.archive().clone()));
                format!("{:?} with {}", revision.text(), archive.as_str())
            });
            Ok(archived.collect::<Vec<String>>())
        };

        let at_the_bound = replaced("Big memo", &"a".repeat(40), HistoryWrite::ArchiveNonempty);
        let past_the_bound = replaced("Big memo", &"a".repeat(41), HistoryWrite::ArchiveNonempty);
        let over_an_empty_head = replaced("", "Big memo", HistoryWrite::ArchiveNonempty);
        let archiving_an_empty_head = replaced("", "Big memo", HistoryWrite::Archive);

        let big_memo = r#""Big memo" with {"reason":"Synthetic"}"#.to_string();
        let empty = r#""" with {"reason":"Synthetic"}"#.to_string();
        assert_eq!(at_the_bound, Ok(vec![big_memo]));
        assert_eq!(past_the_bound, Err(Refusal::new(RefusalCode::TooLarge)));
        assert_eq!(over_an_empty_head, Ok(Vec::new()));
        assert_eq!(archiving_an_empty_head, Ok(vec![empty]));
    }

    #[test]
    fn a_merge_to_the_stored_text_moves_no_head_beside_a_changed_field_unless_it_clears_the_merged_flag()
     {
        let registry = probe();
        let john = AccountId::new("John Doe").unwrap();
        let origin = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let server_now = EpochMs::new(1_000_000).unwrap();
        let memo = registry.type_decl("mark").unwrap().field("memo").unwrap();
        let joined = |merged: bool| {
            let intent = Json::parse(
                br#"{"scope": "self/overlay/b_00000001", "d": [{"t": "mark", "id": "oak",
                    "f": {"done": [true, "2000:0:r_aaaaaaaaaaaa"]},
                    "x": {"memo": {"text": "Big memo", "base": {"rev": 1}}}}]}"#,
            )
            .unwrap();
            let intent = shape::check(&registry, &john, &origin, &intent, server_now).unwrap();

            let head = ScopeHead::overlay(john.clone(), TreeId::new("b_00000001").unwrap())
                .with_seq(Seq::new(1).unwrap());
            let row = format!(
                r#"{{"t": "mark", "id": "oak", "x": {{"memo": {{"text": "Big memo", "rev": 1, "merged": {merged}}}}},
                    "seq": 1, "rc": 1000, "ru": 1000}}"#
            );
            let row = Json::parse(row.as_bytes()).unwrap();
            let row = StoredRow::new(head.key().clone(), &Row::decode(&registry, &row).unwrap());
            let working = Working::new(&john, intent, server_now)
                .with_locked(vec![HeldScope::new(head, LockMode::NoKeyUpdate, false)])
                .with_rows(vec![row])
                .unwrap();
            let identified = identity::apply(&working).unwrap();
            let working = working.with_identified(identified);

            let working = JoinPass::new(working, None, MAX_RECORD_BYTES).run().unwrap();
            let Some(record) = working.records().in_order().next() else {
                unreachable!("the pass joined the mark");
            };
            let head = record.after().record().text(memo).cloned();
            let archived: Vec<u64> =
                archived(record).iter().map(|revision| revision.key().rev().get()).collect();
            (head, archived)
        };

        let beside_a_settled_head = joined(false);
        let beside_a_merged_head = joined(true);

        let stored = Text::new("Big memo", Seq::new(1).unwrap(), false);
        let cleared = Text::new("Big memo", Seq::new(2).unwrap(), false);
        assert_eq!(beside_a_settled_head, (Some(stored), Vec::new()));
        assert_eq!(beside_a_merged_head, (Some(cleared), vec![1]));
    }

    #[test]
    fn a_text_this_admission_wrote_has_no_rev_to_archive_or_to_name_as_a_base() {
        let registry = probe();
        let john = AccountId::new("John Doe").unwrap();
        let origin = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let server_now = EpochMs::new(1_000_000).unwrap();
        let rewritten = |base: &str| {
            let intent = Json::parse(
                br#"{"scope": "self/overlay/b_00000001", "d": [{"t": "mark", "id": "oak",
                    "x": {"memo": {"text": "Bigger memo", "base": {"rev": 1}}}}]}"#,
            )
            .unwrap();
            let intent = shape::check(&registry, &john, &origin, &intent, server_now).unwrap();

            let head = ScopeHead::overlay(john.clone(), TreeId::new("b_00000001").unwrap())
                .with_seq(Seq::new(1).unwrap());
            let scope = head.key().clone();
            let row = Json::parse(
                br#"{"t": "mark", "id": "oak", "x": {"memo": {"text": "Big memo", "rev": 1, "merged": false}},
                    "seq": 1, "rc": 1000, "ru": 1000}"#,
            )
            .unwrap();
            let row = StoredRow::new(scope.clone(), &Row::decode(&registry, &row).unwrap());
            let working = Working::new(&john, intent, server_now)
                .with_locked(vec![HeldScope::new(head, LockMode::NoKeyUpdate, false)])
                .with_rows(vec![row])
                .unwrap();
            let identified = identity::apply(&working).unwrap();
            let working = working.with_identified(identified);
            let working = JoinPass::new(working, None, MAX_RECORD_BYTES).run().unwrap();

            let delta = format!(
                r#"{{"t": "mark", "id": "oak", "x": {{"memo": {{"text": "Biggest memo", "base": {base}}}}}}}"#
            );
            let delta = Json::parse(delta.as_bytes()).unwrap();
            let mut effects = Effects::new();
            effects.push(
                scope.clone(),
                ServerDelta::decode(&registry, &delta).unwrap(),
            );
            let effects = ScopedEffects::checked(&scope, &effects);
            let appended = identity::apply_effects(&working, &effects).unwrap();
            let working = working.with_appended(appended);

            let working = JoinPass::new(working, None, MAX_RECORD_BYTES).run()?;
            let Some(record) = working.records().in_order().next() else {
                unreachable!("both passes joined the mark");
            };
            let archived: Vec<(u64, String)> = archived(record)
                .iter()
                .map(|revision| (revision.key().rev().get(), revision.text().to_string()))
                .collect();
            Ok(archived)
        };

        let by_text = rewritten(r#"{"text": "Bigger memo"}"#);
        let by_rev = rewritten(r#"{"rev": 2}"#);

        assert_eq!(by_text, Ok(vec![(1, "Big memo".to_string())]));
        assert_eq!(by_rev, Err(Refusal::new(RefusalCode::BaseUnknown)));
    }

    #[test]
    fn a_text_forgotten_keeps_no_head_whichever_write_came_first_and_leaves_a_later_one_no_base() {
        let registry = probe();
        let john = AccountId::new("John Doe").unwrap();
        let server = Origin::Server { request: None };
        let server_now = EpochMs::new(1_000_000).unwrap();
        let mark = registry.type_decl("mark").unwrap();
        let memo = mark.field("memo").unwrap();
        let written = |writes: &[&str]| {
            let intent = Json::parse(
                br#"{"scope": "self/overlay/b_00000001", "cmd": {"name": "probe.captureOverlay", "args": {}}}"#,
            )
            .unwrap();
            let intent = shape::check(&registry, &john, &server, &intent, server_now).unwrap();

            let head = ScopeHead::overlay(john.clone(), TreeId::new("b_00000001").unwrap())
                .with_seq(Seq::new(2).unwrap());
            let scope = head.key().clone();
            let row = Json::parse(
                br#"{"t": "mark", "id": "oak", "x": {"memo": {"text": "Memo 2", "rev": 2, "merged": false}},
                    "seq": 2, "rc": 1000, "ru": 1000}"#,
            )
            .unwrap();
            let row = StoredRow::new(scope.clone(), &Row::decode(&registry, &row).unwrap());
            let text_field = TextField::new(row.address().clone(), memo.id());
            let first_rev = RevisionKey::new(text_field, Seq::new(1).unwrap());
            let replaced_at = EpochMs::new(1000).unwrap();
            let kept = Revision::new(first_rev, "Memo 1", Object::default(), replaced_at);
            let working = Working::new(&john, intent, server_now)
                .with_locked(vec![HeldScope::new(head, LockMode::NoKeyUpdate, false)])
                .with_rows(vec![row])
                .unwrap()
                .with_revisions(vec![kept]);

            let mut effects = Effects::new();
            for write in writes {
                let delta = ServerDelta::new(Arc::clone(mark), RecordId::named("oak"));
                let delta = CommandDelta::new(delta);
                let archive = HistoryWrite::Archive(Object::default());
                let over_the_first = TextBase::Rev(Seq::new(1).unwrap());
                let delta = match *write {
                    "forget" => {
                        let forgotten = TextReplacement::new("", HistoryWrite::Forget);
                        delta.with_replacement(memo, forgotten)
                    }
                    "replace" => {
                        delta.with_replacement(memo, TextReplacement::new("Memo 3", archive))
                    }
                    "merge" => delta.with_text(memo, TextWrite::new("Memo 3", over_the_first)),
                    other => unreachable!("no write is named {other}"),
                };
                effects.push(scope.clone(), delta.unwrap());
            }
            let effects = ScopedEffects::commanded(&scope, &effects);
            let appended = identity::apply_effects(&working, &effects).unwrap();
            let working = working.with_appended(appended);

            let working = JoinPass::new(working, None, MAX_RECORD_BYTES).run()?;
            let Some(record) = working.records().in_order().next() else {
                unreachable!("the pass joined the mark");
            };
            let head = record.after().record().text(memo).unwrap().text().to_string();
            let changes = record.histories().values().map(|change| match change {
                HistoryChange::Archived(revision) => format!("keeps {}", revision.text()),
                HistoryChange::Forgotten => "forgotten".to_string(),
            });
            Ok((head, changes.collect::<Vec<String>>()))
        };

        let left = |head: &str, change: &str| Ok((head.to_string(), vec![change.to_string()]));
        assert_eq!(written(&["replace"]), left("Memo 3", "keeps Memo 2"));
        assert_eq!(written(&["forget"]), left("", "forgotten"));
        assert_eq!(written(&["forget", "forget"]), left("", "forgotten"));
        assert_eq!(written(&["forget", "replace"]), left("Memo 3", "forgotten"));
        assert_eq!(written(&["replace", "forget"]), left("", "forgotten"));
        assert_eq!(written(&["merge", "forget"]), left("", "forgotten"));

        let over_a_forgotten_base = written(&["forget", "merge"]);
        let base_unknown = Err(Refusal::new(RefusalCode::BaseUnknown));
        assert_eq!(written(&["replace", "merge"]).map(|_| ()), Ok(()));
        assert_eq!(over_a_forgotten_base, base_unknown);
    }
}
