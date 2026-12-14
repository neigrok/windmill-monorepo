use std::borrow::Cow;
use std::sync::Arc;

use sync_core::declarations::fields::FieldDecl;
use sync_core::delta::{Delta, TextBase};
use sync_core::errors::MergeError;
use sync_core::join::Joined;
use sync_core::json::Object;
use sync_core::limits::ByteCount;
use sync_core::record::{Lattices, Life, Record, Register, Text};
use sync_core::row::Row;
use sync_core::seq::Seq;
use sync_core::stamp::{ServerStamp, Stamp};
use sync_core::text::merge::MergedText;

use crate::admission::working::{Effect, HeldRow, JoinedRecord, Pending, Records, Working};
use crate::ports::product::{IntentDelta, ServerDelta, WriteStamp};
use crate::ports::runtime::Compute;
use crate::ports::store::{Revision, RevisionKey, TextField};
use crate::refusal::{Refusal, RefusalCode};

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

    // Whether the pass merges or replaces a text: the CPU-bound work §7.5 sends off the I/O loop.
    pub fn merges_text(&self) -> bool {
        let mut pending = self.working.pending();
        pending.any(|pending| match pending {
            Pending::Intent(IntentDelta::Replica { delta, .. }) => delta.texts().next().is_some(),
            Pending::Intent(IntentDelta::Server(delta)) => !delta.texts().is_empty(),
            Pending::Effect(appended) => match appended.effect() {
                Effect::Command(command) => {
                    !command.delta().texts().is_empty() || !command.replacements().is_empty()
                }
                Effect::Check(delta) => !delta.texts().is_empty(),
            },
        })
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

// §10.3: the stored and same-intent stamps a minting pass observes before its one tick.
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
            (Some(joined), _) => joined.after(),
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

        let seq = self.working.next_seq(address.scope());
        let mut archived = Vec::new();
        for (field, write) in delta.texts() {
            let stored =
                before.text(field).cloned().unwrap_or_else(|| Text::new("", Seq::ZERO, false));
            let text_field = TextField::new(address.clone(), field.id());
            let base_revision = match write.base() {
                TextBase::Rev(rev) => {
                    let key = RevisionKey::new(text_field.clone(), *rev);
                    self.working.revision(&key).map(Revision::text)
                }
                TextBase::Text(_) => None,
            };

            let merged =
                MergedText::new(&stored, write, base_revision).map_err(|error| match error {
                    MergeError::BaseUnknown { .. } => Refusal::new(RefusalCode::BaseUnknown),
                })?;
            Self::check_length(field, merged.text())?;
            if merged.text() == stored.text() && merged.merged() == stored.merged() {
                continue;
            }

            after = Self::with_text(after, field, Text::new(merged.text(), seq, merged.merged()));
            if stored.rev() > Seq::ZERO {
                let key = RevisionKey::new(text_field, stored.rev());
                archived.push(Revision::new(key, stored.text(), Object::default()));
            }
        }

        let replacements = match pending {
            Pending::Effect(appended) => match appended.effect() {
                Effect::Command(command) => Some(command.replacements()),
                Effect::Check(_) => None,
            },
            Pending::Intent(_) => None,
        };
        for (field_id, replacement) in replacements.into_iter().flatten() {
            let type_decl = Arc::clone(after.type_decl());
            let Some(field) = type_decl.field_by_id(*field_id) else {
                unreachable!("a command delta replaces texts of its own type's fields alone");
            };
            Self::check_length(field, replacement.text())?;

            let stored =
                before.text(field).cloned().unwrap_or_else(|| Text::new("", Seq::ZERO, false));
            after = Self::with_text(after, field, Text::new(replacement.text(), seq, false));
            let archives = !replacement.archive_nonempty() || !stored.text().is_empty();
            if stored.rev() > Seq::ZERO && archives {
                let key =
                    RevisionKey::new(TextField::new(address.clone(), field.id()), stored.rev());
                archived.push(Revision::new(
                    key,
                    stored.text(),
                    replacement.archive().clone(),
                ));
            }
        }

        if let Pending::Effect(appended) = pending {
            let type_decl = Arc::clone(after.type_decl());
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
        let changed = original != Some(&after);

        // The bound holds the row as step 13 stores it, before step 11 numbers a new record.
        if changed {
            let server_now = self.working.server_now();
            let rc = held.and_then(HeldRow::row).map_or(server_now, Row::rc);
            let stored = Row::new(
                address.key().id().clone(),
                after.clone(),
                seq,
                rc,
                server_now,
            );
            if stored.full_form().as_str().len() > self.record_bound.get() {
                return Err(Refusal::new(RefusalCode::TooLarge));
            }
        }

        let is_new = match joined_before {
            Some(joined) => joined.is_new(),
            None => identified.is_new(),
        };
        let record = JoinedRecord::new(address, after, is_new, changed)
            .with_earlier(joined_before)
            .with_archived(archived)
            .with_write(identified.op(), pending.source())
            .with_parent(parent);
        Ok(record)
    }

    fn stamped(&self, delta: &ServerDelta) -> Result<Delta, Refusal> {
        delta.stamped(self.minted).map_err(|_| Refusal::new(RefusalCode::Invalid))
    }

    fn with_text(after: Record, field: &FieldDecl, text: Text) -> Record {
        let Ok(after) = after.with_text(field, text) else {
            unreachable!("a text write names a text field of its record's own type");
        };
        after
    }

    // A text's length in its field's unit, within the field's max.
    fn check_length(field: &FieldDecl, text: &str) -> Result<(), Refusal> {
        let Some(bounds) = field.bounds() else {
            return Ok(());
        };
        let too_long = bounds.max().is_some_and(|max| bounds.unit().measure(text) > max);
        if too_long {
            return Err(Refusal::new(RefusalCode::TooLarge));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::declarations::registry::Registry;
    use sync_core::id::{AccountId, ProductName, RecordId, ReplicaId, TreeId};
    use sync_core::json::Json;
    use sync_core::limits::MAX_RECORD_BYTES;
    use sync_core::record::{Born, LifeState};
    use sync_core::seq::IntentNumber;

    use super::*;
    use crate::admission::identity::{self, Identified, Op};
    use crate::admission::shape;
    use crate::admission::working::{Appended, ScopedEffects};
    use crate::ports::product::{
        CommandDelta, CommandOutcome, Effects, IdState, Origin, TextReplacement,
    };
    use crate::ports::store::{HeldScope, ScopeHead, StoredRow};

    fn probe() -> Registry {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        Registry::load(&Json::parse(document).unwrap()).unwrap()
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

        let head = ScopeHead::product(john, ProductName::new("probe").unwrap());
        let scope = head.key().clone();
        let row = Json::parse(
            br#"{"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
                "born": "1000:0:r_aaaaaaaaaaaa", "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]},
                "seq": 1, "rc": 1000, "ru": 1000}"#,
        )
        .unwrap();
        let row = StoredRow::new(scope.clone(), &Row::decode(&registry, &row).unwrap());
        let working = Working::new(intent, server_now)
            .with_locked(vec![HeldScope::new(head, false)])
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
    fn a_command_replacement_applies_and_archives_even_when_its_text_equals_the_stored_one() {
        let registry = probe();
        let john = AccountId::new("John Doe").unwrap();
        let origin = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let server_now = EpochMs::new(1_000_000).unwrap();
        let intent = Json::parse(
            br#"{"scope": "self/overlay/b_00000001", "d": [{"t": "mark", "id": "oak",
                "f": {"done": [true, "3000:0:r_aaaaaaaaaaaa"]}}]}"#,
        )
        .unwrap();
        let intent = shape::check(&registry, &john, &origin, &intent, server_now).unwrap();

        let head = ScopeHead::overlay(john, TreeId::new("b_00000001").unwrap())
            .with_seq(Seq::new(1).unwrap());
        let scope = head.key().clone();
        let row = Json::parse(
            br#"{"t": "mark", "id": "oak", "x": {"memo": {"text": "Same memo", "rev": 1, "merged": false}},
                "seq": 1, "rc": 1000, "ru": 1000}"#,
        )
        .unwrap();
        let row = StoredRow::new(scope.clone(), &Row::decode(&registry, &row).unwrap());
        let working = Working::new(intent, server_now)
            .with_locked(vec![HeldScope::new(head, false)])
            .with_rows(vec![row])
            .unwrap();
        let identified = identity::apply(&working).unwrap();
        let working = working.with_identified(identified);

        let mark = registry.type_decl("mark").unwrap();
        let memo = mark.field("memo").unwrap();
        let id = RecordId::new(&Json::String("oak".into())).unwrap();
        let replaced = CommandDelta::new(ServerDelta::new(Arc::clone(mark), id))
            .with_replacement(
                memo,
                TextReplacement::new("Same memo", false, Object::default()),
            )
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
        let text = record.after().text(memo).unwrap();
        let archived: Vec<&str> = record.archived().iter().map(Revision::text).collect();
        assert_eq!(text, &Text::new("Same memo", Seq::new(2).unwrap(), false));
        assert_eq!(archived, ["Same memo"]);
    }
}
