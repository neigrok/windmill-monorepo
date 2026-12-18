use std::collections::BTreeMap;
use std::sync::Arc;

use sync_core::declarations::identity::IdentityKind;
use sync_core::delta::{TextBase, TextWrite};
use sync_core::errors::RecordError;
use sync_core::id::RecordKey;
use sync_core::json::Object;
use sync_core::record::LifeState;
use sync_core::seq::Seq;

use crate::admission::identity;
use crate::admission::restore_shape::{Operation, OperationKind, Preimage, Restore, Values};
use crate::admission::result::{InverseDetail, OperationOutcome};
use crate::admission::working::{HeldRow, Working};
use crate::errors::RuleError;
use crate::ports::inverse::SkipCode;
use crate::ports::product::{
    CommandDelta, CommandOutcome, Effects, IdState, ServerDelta, TextReplacement, WriteStamp,
};
use crate::ports::store::{Epoch, RowAddress, Stored};

// Step 8's run of a restore (§6.4): each operation in order against the records as stored, and one delta
// a record from those that hold, in the order the operations first name it.
pub fn run(
    restore: &Restore,
    working: &Working,
    epoch: &Epoch,
) -> Result<CommandOutcome, RuleError> {
    let operations = restore.operations();
    if !restore.expected_epoch().names(epoch) {
        let skipped = vec![OperationOutcome::Skipped(SkipCode::EpochChanged); operations.len()];
        let detail = InverseDetail::new(skipped).to_json();
        return Ok(CommandOutcome::new(
            Effects::new(),
            Vec::new(),
            Some(detail),
        ));
    }

    let mut records: BTreeMap<RecordKey, RestoredRecord<'_>> = BTreeMap::new();
    let mut outcomes = Vec::with_capacity(operations.len());
    for (index, operation) in operations.iter().enumerate() {
        let record = records
            .entry(operation.key())
            .or_insert_with(|| RestoredRecord::new(index, operation, working));
        if let Some(broken) = record.broken_condition(operation) {
            outcomes.push(OperationOutcome::Skipped(broken));
            continue;
        }

        record.write(operation)?;
        outcomes.push(OperationOutcome::Applied);
    }

    let mut records: Vec<RestoredRecord<'_>> = records.into_values().collect();
    records.sort_by_key(|record| record.first_operation);
    let mut effects = Effects::new();
    for delta in records.into_iter().filter_map(|record| record.delta) {
        effects.push(working.intent().scope().clone(), delta);
    }

    let detail = InverseDetail::new(outcomes).to_json();
    Ok(CommandOutcome::new(effects, Vec::new(), Some(detail)))
}

// One record a restore names: as stored, and what the operations that held so far write to it.
struct RestoredRecord<'w> {
    first_operation: usize,
    stored: Option<&'w Stored>,
    id_state: IdState,
    delta: Option<CommandDelta>,
}

impl<'w> RestoredRecord<'w> {
    fn new(first_operation: usize, operation: &Operation, working: &'w Working) -> Self {
        let address = RowAddress::new(working.intent().scope().clone(), operation.key());
        Self {
            first_operation,
            stored: working.row(&address).map(HeldRow::stored),
            id_state: identity::id_state(operation.type_decl(), &address, working),
            delta: None,
        }
    }

    // The condition of the operation's own that the record breaks, none while it holds.
    fn broken_condition(&self, operation: &Operation) -> Option<SkipCode> {
        match operation.kind() {
            OperationKind::Slot { expected, .. } => {
                let record = self.stored.map(Stored::record);
                let Some(record) = record.filter(|record| expected.is_met(record)) else {
                    return Some(SkipCode::VersionChanged);
                };

                let is_writable = record.is_alive() || operation.type_decl().may_return();
                (!is_writable).then_some(SkipCode::RecordDead)
            }
            OperationKind::CreatedRecord(footprint) => {
                let is_current = self
                    .stored
                    .is_some_and(|stored| footprint.is_current(stored.record(), stored.seq()));
                (!is_current).then_some(SkipCode::RecordChanged)
            }
            OperationKind::CreateRecord(_) => {
                let is_absent = self.id_state == IdState::None && self.delta.is_none();
                (!is_absent).then_some(SkipCode::RecordPresent)
            }
        }
    }

    fn write(&mut self, operation: &Operation) -> Result<(), RecordError> {
        let delta = match self.delta.take() {
            Some(delta) => delta,
            None => CommandDelta::new(self.opened(operation)),
        };

        let delta = match operation.kind() {
            OperationKind::Slot { before, .. } => match before {
                Preimage::Life { state, values } => {
                    let delta = delta.with_life(*state, WriteStamp::Minted);
                    let is_dead = self.stored.is_some_and(|stored| !stored.record().is_alive());
                    if is_dead {
                        Self::with_values(delta, operation, values)?
                    } else {
                        delta
                    }
                }
                Preimage::Register { field, value } => {
                    let field = operation.field(*field);
                    delta.with_register(field, value.clone(), WriteStamp::Minted)?
                }
                Preimage::Text { field, text } => {
                    let replacement = TextReplacement::new(text, false, Object::default());
                    delta.with_replacement(operation.field(*field), replacement)?
                }
            },
            OperationKind::CreatedRecord(_) => delta.with_life(LifeState::Dead, WriteStamp::Minted),
            OperationKind::CreateRecord(values) => Self::with_values(delta, operation, values)?,
        };
        self.delta = Some(delta);
        Ok(())
    }

    // The delta before any operation writes to it: a new record's birth, or the stored record's, with the
    // life a keyed or a dead record has to carry.
    fn opened(&self, operation: &Operation) -> ServerDelta {
        let type_decl = operation.type_decl();
        let delta = ServerDelta::new(Arc::clone(type_decl), operation.id().clone());
        let Some(record) = self.stored.map(Stored::record) else {
            let alive = delta.with_life(LifeState::Alive, WriteStamp::Minted);
            return match type_decl.identity().is_born() {
                true => alive.with_born(WriteStamp::Minted),
                false => alive,
            };
        };

        let delta = match record.lattices().born() {
            Some(born) => delta.with_born(WriteStamp::Carried(born.stamp())),
            None => delta,
        };
        let is_keyed = type_decl.identity().kind() == IdentityKind::Keyed;
        match record.lattices().life() {
            Some(life) if is_keyed || !life.is_alive() => {
                delta.with_life(life.state(), WriteStamp::Carried(life.stamp()))
            }
            Some(_) | None => delta,
        }
    }

    // A record's own values, each text onto the empty head a new or a revived record has.
    fn with_values(
        mut delta: CommandDelta,
        operation: &Operation,
        values: &Values,
    ) -> Result<CommandDelta, RecordError> {
        for (field, value) in values.registers() {
            let field = operation.field(*field);
            delta = delta.with_register(field, value.clone(), WriteStamp::Minted)?;
        }
        for (field, text) in values.texts() {
            let write = TextWrite::new(text, TextBase::Rev(Seq::ZERO));
            delta = delta.with_text(operation.field(*field), write)?;
        }
        Ok(delta)
    }
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::declarations::registry::Registry;
    use sync_core::id::{AccountId, ProductName, ScopeKey, ScopeRef, TreeId};
    use sync_core::jcs::Canonical;
    use sync_core::json::Json;
    use sync_core::row::Row;

    use super::*;
    use crate::admission::shape;
    use crate::ports::product::Origin;
    use crate::ports::store::{HeldScope, LockMode, ScopeHead, StoredRow};

    fn probe() -> Registry {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        Registry::load(&Json::parse(document).unwrap()).unwrap()
    }

    // The deltas a restore of John's into `scope` makes over the rows it holds.
    fn restored(
        registry: &Registry,
        scope: &str,
        command: &str,
        rows: &[&str],
        operations: &str,
    ) -> Vec<String> {
        let john = AccountId::new("John Doe").unwrap();
        let tree = TreeId::new("b_00000001").unwrap();
        let product = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let board = registry.type_decl("board").unwrap().id();
        let head =
            ScopeHead::tree(tree.clone(), john.clone(), product.key().clone(), board).unwrap();
        let heads = [product, head, ScopeHead::overlay(john.clone(), tree)];
        let key = ScopeKey::new(&ScopeRef::new(scope).unwrap(), Some(&john)).unwrap();
        let rows = rows.iter().map(|row| {
            let row = Json::parse(row.as_bytes()).unwrap();
            StoredRow::new(key.clone(), &Row::decode(registry, &row).unwrap())
        });

        let server_now = EpochMs::new(1_000_000).unwrap();
        let intent = format!(
            r#"{{"scope": "{scope}", "cmd": {{"name": "{command}", "args": {{"expectedEpoch": "ep-1", "operations": [{operations}]}}}}}}"#
        );
        let intent = Json::parse(intent.as_bytes()).unwrap();
        let server = Origin::Server { request: None };
        let intent = shape::check(registry, &john, &server, &intent, server_now).unwrap();
        let working = Working::new(&john, intent, server_now)
            .with_locked(
                heads.map(|head| HeldScope::new(head, LockMode::NoKeyUpdate, false)).to_vec(),
            )
            .with_rows(rows.collect())
            .unwrap();

        let restore = working.intent().restore().unwrap();
        let outcome = run(restore, &working, &Epoch::new("ep-1").unwrap()).unwrap();

        let deltas = outcome.effects().deltas().get(&key).into_iter().flatten();
        deltas.map(|delta| Canonical::new(&delta.to_json()).as_str().to_string()).collect()
    }

    #[test]
    fn what_holds_is_one_delta_a_record_in_the_order_first_named_with_the_birth_and_life_it_needs()
    {
        let deltas = restored(
            &probe(),
            "self/probe",
            "probe.restore",
            &[
                r#"{"t": "card", "id": "card0001", "life": ["alive", "1000:0:srv"], "born": "1000:0:srv",
                    "f": {"title": ["Small task", "2000:0:srv"]}, "seq": 1, "rc": 1000, "ru": 2000}"#,
                r#"{"t": "day", "id": "2000-01-01", "life": ["alive", "1000:0:srv"],
                    "f": {"score": [5, "2000:0:srv"]}, "seq": 2, "rc": 1000, "ru": 2000}"#,
                r#"{"t": "run", "id": "run00001", "life": ["alive", "1000:0:srv"], "born": "1000:0:srv",
                    "seq": 3, "rc": 1000, "ru": 1000}"#,
            ],
            r#"{"kind": "createdRecord", "t": "run", "id": "run00001", "rowSeq": 3, "footprint": [
                    {"slot": {"kind": "born"}, "version": {"kind": "stamp", "stamp": "1000:0:srv"}},
                    {"slot": {"kind": "life"}, "version": {"kind": "stamp", "stamp": "1000:0:srv"}}]},
                {"kind": "field", "t": "day", "id": "2000-01-01", "slot": {"kind": "field", "name": "score"},
                    "expected": {"kind": "stamp", "stamp": "2000:0:srv"}, "before": 0},
                {"kind": "field", "t": "card", "id": "card0001", "slot": {"kind": "field", "name": "title"},
                    "expected": {"kind": "stamp", "stamp": "2000:0:srv"}, "before": "Big task"},
                {"kind": "createRecord", "t": "card", "id": "card0002", "values": {"f": {"title": "New task"}}},
                {"kind": "field", "t": "card", "id": "card0001", "slot": {"kind": "field", "name": "body"},
                    "expected": {"kind": "absent", "born": "1000:0:srv"}, "before": "Earlier"}"#,
        );

        assert_eq!(
            deltas,
            [
                r#"{"born":"1000:0:srv","id":"run00001","life":["dead",null],"t":"run"}"#,
                r#"{"f":{"score":[0,null]},"id":"2000-01-01","life":["alive","1000:0:srv"],"t":"day"}"#,
                r#"{"born":"1000:0:srv","f":{"body":["Earlier",null],"title":["Big task",null]},"id":"card0001","t":"card"}"#,
                r#"{"born":null,"f":{"title":["New task",null]},"id":"card0002","life":["alive",null],"t":"card"}"#,
            ]
        );
    }

    #[test]
    fn a_dead_record_is_written_under_the_life_it_died_in_and_a_text_replaces_its_head() {
        let of_a_tree = restored(
            &probe(),
            "tree/b_00000001",
            "probe.restoreTree",
            &[
                r#"{"t": "tag", "id": "oak", "life": ["dead", "3000:0:srv"], "born": "1000:0:srv",
                    "f": {"label": ["Oak", "2000:0:srv"]}, "seq": 1, "rc": 1000, "ru": 3000}"#,
                r#"{"t": "link", "id": ["ash", "oak"], "life": ["dead", "3000:0:srv"], "seq": 2, "rc": 1000, "ru": 3000}"#,
            ],
            r#"{"kind": "field", "t": "tag", "id": "oak", "slot": {"kind": "field", "name": "label"},
                    "expected": {"kind": "stamp", "stamp": "2000:0:srv"}, "before": "Ash"},
                {"kind": "field", "t": "link", "id": ["ash", "oak"], "slot": {"kind": "life"},
                    "expected": {"kind": "stamp", "stamp": "3000:0:srv"}, "before": "alive", "values": {"f": {"strength": 5}}}"#,
        );
        let of_an_overlay = restored(
            &probe(),
            "self/overlay/b_00000001",
            "probe.restoreOverlay",
            &[
                r#"{"t": "mark", "id": "oak", "x": {"memo": {"text": "Later memo", "rev": 1, "merged": false}}, "seq": 1, "rc": 1000, "ru": 1000}"#,
            ],
            r#"{"kind": "field", "t": "mark", "id": "oak", "slot": {"kind": "text", "name": "memo"},
                    "expected": {"kind": "text", "revision": 1}, "before": "Earlier memo"}"#,
        );

        assert_eq!(
            [of_a_tree, of_an_overlay].concat(),
            [
                r#"{"born":"1000:0:srv","f":{"label":["Ash",null]},"id":"oak","life":["dead","3000:0:srv"],"t":"tag"}"#,
                r#"{"f":{"strength":[5,null]},"id":["ash","oak"],"life":["alive",null],"t":"link"}"#,
                r#"{"id":"oak","t":"mark","x":{"memo":{"archive":{},"archiveNonempty":false,"replace":true,"text":"Earlier memo"}}}"#,
            ]
        );
    }

    #[test]
    fn a_new_and_a_revived_record_take_each_text_onto_an_empty_head() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let document = String::from_utf8(document.to_vec()).unwrap();
        let living_marks = document.replacen(
            r#""life": false,
      "visibleWhen": ["done", "memo"],"#,
            r#""life": true, "deadRows": "keep","#,
            1,
        );
        assert_ne!(living_marks, document);
        let registry = Registry::load(&Json::parse(living_marks.as_bytes()).unwrap()).unwrap();

        let deltas = restored(
            &registry,
            "self/overlay/b_00000001",
            "probe.restoreOverlay",
            &[
                r#"{"t": "mark", "id": "oak", "life": ["dead", "3000:0:srv"], "seq": 1, "rc": 1000, "ru": 3000}"#,
            ],
            r#"{"kind": "field", "t": "mark", "id": "oak", "slot": {"kind": "life"},
                    "expected": {"kind": "stamp", "stamp": "3000:0:srv"}, "before": "alive", "values": {"x": {"memo": "Earlier memo"}}},
                {"kind": "createRecord", "t": "mark", "id": "ash", "values": {"x": {"memo": "New memo"}}}"#,
        );

        assert_eq!(
            deltas,
            [
                r#"{"id":"oak","life":["alive",null],"t":"mark","x":{"memo":{"base":{"rev":0},"text":"Earlier memo"}}}"#,
                r#"{"id":"ash","life":["alive",null],"t":"mark","x":{"memo":{"base":{"rev":0},"text":"New memo"}}}"#,
            ]
        );
    }

    #[test]
    fn a_restore_expecting_an_epoch_no_store_could_hold_skips_every_operation_epoch_changed() {
        let registry = probe();
        let john = AccountId::new("John Doe").unwrap();
        let product = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let server_now = EpochMs::new(1_000_000).unwrap();
        let epoch = Epoch::new("ep-1").unwrap();

        let detail = |claim: &str| {
            let intent = format!(
                r#"{{"scope": "self/probe", "cmd": {{"name": "probe.restore", "args": {{"expectedEpoch": "{claim}", "operations": [
                    {{"kind": "createRecord", "t": "card", "id": "card0002", "values": {{"f": {{"title": "New task"}}}}}},
                    {{"kind": "createRecord", "t": "card", "id": "card0003", "values": {{"f": {{"title": "Small task"}}}}}}]}}}}}}"#
            );
            let intent = Json::parse(intent.as_bytes()).unwrap();
            let server = Origin::Server { request: None };
            let intent = shape::check(&registry, &john, &server, &intent, server_now).unwrap();

            let held = HeldScope::new(product.clone(), LockMode::NoKeyUpdate, false);
            let working = Working::new(&john, intent, server_now)
                .with_locked(vec![held])
                .with_rows(Vec::new())
                .unwrap();

            let restore = working.intent().restore().unwrap();
            let outcome = run(restore, &working, &epoch).unwrap();
            Canonical::new(outcome.detail().unwrap()).into_string()
        };

        let current = detail("ep-1");
        let past_d18 = detail("Epoch one, written sixty-five bytes long: one past what D-18 lets");

        assert_eq!(
            [current, past_d18],
            [
                r#"{"inverse":{"outcomes":[{"index":0,"s":"applied"},{"index":1,"s":"applied"}]}}"#,
                r#"{"inverse":{"outcomes":[{"code":"epoch-changed","index":0,"s":"skipped"},{"code":"epoch-changed","index":1,"s":"skipped"}]}}"#,
            ]
        );
    }
}
