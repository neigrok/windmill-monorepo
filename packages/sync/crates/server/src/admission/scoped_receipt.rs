use std::collections::{BTreeMap, BTreeSet};

use sync_core::id::{AccountId, RecordKey, ScopeKey};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_core::record::{Born, Life, Record};
use sync_core::row::Row;
use sync_core::seq::Seq;
use sync_core::stamp::Stamp;

use crate::admission::apply::Applied;
use crate::admission::bounds::Bounds;
use crate::admission::result::IntentResult;
use crate::admission::working::{HeldRow, Working};
use crate::ports::store::{Epoch, RowAddress, ScopeHead, Stored};
use crate::refusal::{Refusal, RefusalCode};

// §6.4's receipt of a `scopedEffects` command: each scope of the caller's it wrote or declared, the
// origin first, then by reference. It names the caller's ids, so it goes into the result alone.
pub struct ScopedReceipt {
    effects: Vec<EffectReceipt>,
    epoch: Epoch,
    caller: AccountId,
}

// One scope's seq before and after the admission, each none while no scope stood there, and the
// rows it changed by type and id.
pub struct EffectReceipt {
    scope: Box<str>,
    before_seq: Option<Seq>,
    seq: Option<Seq>,
    rows: Vec<RowReceipt>,
}

// One changed row's seqs, and the version of every slot the admission changed.
pub struct RowReceipt {
    type_name: Box<str>,
    id: Json,
    before_row_seq: Option<Seq>,
    row_seq: Seq,
    slots: Vec<SlotVersion>,
}

// A slot of a record with its version: a born, a life or a field by its stamp, a text by its rev.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlotVersion {
    Born(Stamp),
    Life(Stamp),
    Field(Box<str>, Stamp),
    Text(Box<str>, Seq),
}

impl ScopedReceipt {
    // Read once every scope's seq is final: the scopes the batch writes that the caller owns, and the
    // declared ones it leaves alone. Another reader's overlay that died with a tree is not named.
    pub fn new(
        working: &Working,
        applied: &Applied,
        declared: &BTreeSet<ScopeKey>,
        caller: &AccountId,
        epoch: &Epoch,
    ) -> Self {
        let origin = working.intent().scope();
        let written = applied.batch().scopes();
        let owned = written.values().filter(|head| head.owner() == caller).map(ScopeHead::key);
        // One caller's scopes sort by key as they do by reference.
        let others: BTreeSet<&ScopeKey> =
            declared.iter().chain(owned).filter(|scope| *scope != origin).collect();

        let mut rows: BTreeMap<&ScopeKey, BTreeMap<RecordKey, RowReceipt>> = BTreeMap::new();
        for change in applied.changes() {
            let after = change.after();
            let key = RecordKey::new(after.type_decl().id(), after.id().clone());
            let address = RowAddress::new(change.scope().clone(), key.clone());
            let receipt = RowReceipt::new(working.row(&address).map(HeldRow::stored), after);
            rows.entry(change.scope()).or_default().insert(key, receipt);
        }

        let effects = [origin].into_iter().chain(others).map(|scope| {
            let locked = working.head(scope);
            let applied = written.get(scope).or(locked);
            let was_absent = scope != origin && working.created().contains(scope);
            let before = if was_absent { None } else { locked.or(applied) };
            EffectReceipt {
                scope: scope.place().reference().to_string().into(),
                before_seq: before.map(ScopeHead::seq),
                seq: applied.map(ScopeHead::seq),
                rows: rows.remove(scope).unwrap_or_default().into_values().collect(),
            }
        });
        Self {
            effects: effects.collect(),
            epoch: epoch.clone(),
            caller: caller.clone(),
        }
    }

    // `{windmillKit, command?}`: the receipt, refused past §9.7's bound, beside the command's own detail.
    pub fn detail(&self, command: Option<&Json>, bounds: Bounds) -> Result<Json, Refusal> {
        let kit = self.to_json();
        if Canonical::new(&kit).as_str().len() > bounds.receipt().get() {
            return Err(Refusal::new(RefusalCode::TooLarge));
        }

        let mut detail = BTreeMap::from([(Box::from("windmillKit"), kit)]);
        if let Some(command) = command {
            detail.insert(Box::from("command"), command.clone());
        }
        Ok(Json::Object(Object::new(detail)))
    }

    // Refused when the push response that carries the result alone could pass §9.7's bound on it.
    pub fn refuse_wide(&self, result: &IntentResult, bounds: Bounds) -> Result<(), Refusal> {
        let response = self.widest_response(result);
        if Canonical::new(&response).as_str().len() > bounds.response().get() {
            return Err(Refusal::new(RefusalCode::TooLarge));
        }
        Ok(())
    }

    // The push response that carries the result alone, every count in it at its widest.
    pub fn widest_response(&self, result: &IntentResult) -> Json {
        let widest = || Json::Number(Number::count(Number::MAX_SAFE_COUNT));

        let result = result.to_json();
        let members = result.as_object().map_or(&[][..], Object::members);
        let numbered = [(Box::from("n"), widest())].into_iter().chain(members.iter().cloned());
        let retry = BTreeMap::from([
            (Box::from("n"), widest()),
            (Box::from("retryAfterMs"), widest()),
        ]);

        let response = BTreeMap::from([
            (Box::from("serverTime"), widest()),
            (Box::from("epoch"), Json::String(self.epoch.as_str().into())),
            (Box::from("as"), Json::String(self.caller.as_str().into())),
            (Box::from("lastN"), widest()),
            (
                Box::from("results"),
                Json::Array([Json::Object(Object::new(numbered.collect()))].into()),
            ),
            (Box::from("retry"), Json::Object(Object::new(retry))),
        ]);
        Json::Object(Object::new(response))
    }

    // `{v: 1, effects}`.
    pub fn to_json(&self) -> Json {
        let effects = self.effects.iter().map(EffectReceipt::to_json).collect();
        let kit = BTreeMap::from([
            (Box::from("v"), Json::Number(Number::count(1))),
            (Box::from("effects"), Json::Array(effects)),
        ]);
        Json::Object(Object::new(kit))
    }
}

impl EffectReceipt {
    pub fn to_json(&self) -> Json {
        let seq_json = |seq: Option<Seq>| match seq {
            Some(seq) => Json::Number(Number::count(seq.get())),
            None => Json::Null,
        };

        let rows = self.rows.iter().map(RowReceipt::to_json).collect();
        let members = BTreeMap::from([
            (Box::from("scope"), Json::String(self.scope.clone())),
            (Box::from("beforeSeq"), seq_json(self.before_seq)),
            (Box::from("seq"), seq_json(self.seq)),
            (Box::from("rows"), Json::Array(rows)),
        ]);
        Json::Object(Object::new(members))
    }
}

impl RowReceipt {
    // Against the row as locked: no slot for what it keeps, none for a serial, every slot when new.
    pub fn new(before: Option<&Stored>, after: &Row) -> Self {
        Self {
            type_name: after.type_decl().name().into(),
            id: after.id().to_json(),
            before_row_seq: before.map(Stored::seq),
            row_seq: after.seq(),
            slots: SlotVersion::changed(before.map(Stored::record), after.record()),
        }
    }

    pub fn to_json(&self) -> Json {
        let before_row_seq = match self.before_row_seq {
            Some(seq) => Json::Number(Number::count(seq.get())),
            None => Json::Null,
        };
        let slots = self.slots.iter().map(SlotVersion::to_json).collect();
        let members = BTreeMap::from([
            (Box::from("t"), Json::String(self.type_name.clone())),
            (Box::from("id"), self.id.clone()),
            (Box::from("beforeRowSeq"), before_row_seq),
            (
                Box::from("rowSeq"),
                Json::Number(Number::count(self.row_seq.get())),
            ),
            (Box::from("slots"), Json::Array(slots)),
        ]);
        Json::Object(Object::new(members))
    }
}

impl SlotVersion {
    // The slots `after` holds otherwise than `before`: born, life, then fields, then texts, by name.
    pub fn changed(before: Option<&Record>, after: &Record) -> Vec<Self> {
        let lattices = after.lattices();
        let before_lattices = before.map(Record::lattices);

        let born = lattices.born();
        let born = born.filter(|born| before_lattices.and_then(|held| held.born()) != Some(*born));
        let life = lattices.life();
        let life = life.filter(|life| before_lattices.and_then(|held| held.life()) != Some(*life));

        let fields = lattices.registers().filter(|(field, register)| {
            before_lattices.and_then(|held| held.register(field)) != Some(*register)
        });
        let texts = after
            .texts()
            .filter(|(field, text)| before.and_then(|held| held.text(field)) != Some(*text));

        let born = born.copied().map(Born::stamp).map(Self::Born);
        let life = life.map(Life::stamp).map(Self::Life);
        let fields =
            fields.map(|(field, register)| Self::Field(field.name().into(), register.stamp()));
        let texts = texts.map(|(field, text)| Self::Text(field.name().into(), text.rev()));
        born.into_iter().chain(life).chain(fields).chain(texts).collect()
    }

    // `{slot: {kind, name?}, version: {kind: 'stamp', stamp} | {kind: 'text', revision}}`.
    pub fn to_json(&self) -> Json {
        let (kind, name) = match self {
            Self::Born(_) => ("born", None),
            Self::Life(_) => ("life", None),
            Self::Field(name, _) => ("field", Some(name)),
            Self::Text(name, _) => ("text", Some(name)),
        };
        let mut slot = BTreeMap::from([(Box::from("kind"), Json::String(kind.into()))]);
        if let Some(name) = name {
            slot.insert(Box::from("name"), Json::String(name.clone()));
        }

        let version = match self {
            Self::Born(stamp) | Self::Life(stamp) | Self::Field(_, stamp) => BTreeMap::from([
                (Box::from("kind"), Json::String("stamp".into())),
                (Box::from("stamp"), stamp.to_json()),
            ]),
            Self::Text(_, rev) => BTreeMap::from([
                (Box::from("kind"), Json::String("text".into())),
                (
                    Box::from("revision"),
                    Json::Number(Number::count(rev.get())),
                ),
            ]),
        };

        let members = BTreeMap::from([
            (Box::from("slot"), Json::Object(Object::new(slot))),
            (Box::from("version"), Json::Object(Object::new(version))),
        ]);
        Json::Object(Object::new(members))
    }
}

#[cfg(test)]
mod tests {
    use sync_core::declarations::registry::Registry;

    use super::*;

    #[test]
    fn a_changed_row_names_the_slots_it_holds_otherwise_than_before_and_every_slot_when_new() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let mark = |done: &str, memo: u64| {
            let row = format!(
                r#"{{"t": "mark", "id": "oak", "f": {{"done": [true, "{done}"]}},
                    "x": {{"memo": {{"text": "Big memo", "rev": {memo}, "merged": false}}}}, "seq": 5, "rc": 1000, "ru": 1000}}"#
            );
            Row::decode(&registry, &Json::parse(row.as_bytes()).unwrap()).unwrap()
        };
        let before = mark("1000:0:r_aaaaaaaaaaaa", 1);
        let ticked = mark("2000:0:r_aaaaaaaaaaaa", 1);
        let rewritten = mark("1000:0:r_aaaaaaaaaaaa", 5);

        let slots = [
            SlotVersion::changed(None, before.record()),
            SlotVersion::changed(Some(before.record()), before.record()),
            SlotVersion::changed(Some(before.record()), ticked.record()),
            SlotVersion::changed(Some(before.record()), rewritten.record()),
        ];

        let done = |stamp: &str| SlotVersion::Field("done".into(), Stamp::parse(stamp).unwrap());
        let memo = |rev: u64| SlotVersion::Text("memo".into(), Seq::new(rev).unwrap());
        assert_eq!(
            slots,
            [
                vec![done("1000:0:r_aaaaaaaaaaaa"), memo(1)],
                Vec::new(),
                vec![done("2000:0:r_aaaaaaaaaaaa")],
                vec![memo(5)],
            ]
        );
    }
}
