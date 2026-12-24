use std::collections::{BTreeMap, BTreeSet};

use sync_core::codes::RefusalCode;
use sync_core::id::{RecordKey, ScopeKey};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::number::Number;
use sync_core::receipt::{EffectReceipt, RowReceipt};

use crate::admission::apply::Applied;
use crate::admission::bounds::Bounds;
use crate::admission::working::{HeldRow, Working};
use crate::ports::store::{RowAddress, ScopeHead};
use crate::refusal::Refusal;

// A `scopedEffects` receipt, origin first; it names the caller's ids, so it goes into the result alone.
pub struct ScopedReceipt {
    effects: Vec<EffectReceipt>,
}

impl ScopedReceipt {
    // Read once seqs are final: owned scopes the batch writes and declared ones it leaves alone.
    pub fn new(working: &Working, applied: &Applied, declared: &BTreeSet<ScopeKey>) -> Self {
        let origin = working.intent().scope();
        let written = applied.batch().scopes();
        let caller = working.caller();
        let owned = written.values().filter(|head| head.owner() == caller).map(ScopeHead::key);
        // One caller's scopes sort by key as they do by reference.
        let others: BTreeSet<&ScopeKey> =
            declared.iter().chain(owned).filter(|scope| *scope != origin).collect();

        let mut rows: BTreeMap<&ScopeKey, BTreeMap<RecordKey, RowReceipt>> = BTreeMap::new();
        for change in applied.changes() {
            let after = change.after();
            let key = after.key();
            let address = RowAddress::new(change.scope().clone(), key.clone());
            let locked = working.row(&address).map(HeldRow::stored);
            let receipt = RowReceipt::new(locked.map(|row| (row.seq(), row.record())), after);
            rows.entry(change.scope()).or_default().insert(key, receipt);
        }

        let effects = [origin].into_iter().chain(others).map(|scope| {
            let locked = working.head(scope);
            let applied = written.get(scope).or(locked);
            let was_absent = scope != origin && working.created().contains(scope);
            let before = if was_absent { None } else { locked.or(applied) };
            EffectReceipt::new(
                scope.place().reference(),
                before.map(ScopeHead::seq),
                applied.map(ScopeHead::seq),
                rows.remove(scope).unwrap_or_default().into_values().collect(),
            )
        });
        Self {
            effects: effects.collect(),
        }
    }

    // `{windmillKit, command?}`: the receipt, refused past its byte bound, beside the command's own detail.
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
