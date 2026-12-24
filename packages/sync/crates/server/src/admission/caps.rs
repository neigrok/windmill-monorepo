use std::collections::BTreeMap;
use std::sync::Arc;

use sync_core::codes::RefusalCode;
use sync_core::declarations::types::TypeDecl;
use sync_core::id::{ScopeKey, TypeId};
use sync_core::json::{Json, Object};
use sync_core::number::Number;

use crate::admission::working::{HeldRow, Working};
use crate::errors::{FaultCause, StoreFault};
use crate::refusal::Refusal;

// Each scope's alive count per capped type after the admission, in the order it touched them.
#[derive(Debug)]
pub struct Counts {
    scopes: BTreeMap<ScopeKey, BTreeMap<TypeId, u64>>,
    scope_order: Vec<ScopeKey>,
    type_order: BTreeMap<ScopeKey, Vec<Arc<TypeDecl>>>,
}

impl Counts {
    // Step 12: the counter less the touched alive before, plus those alive after; below, a fault.
    pub fn new(working: &Working) -> Result<Self, StoreFault> {
        let mut alive_before: BTreeMap<ScopeKey, BTreeMap<TypeId, u64>> = BTreeMap::new();
        let mut alive_after: BTreeMap<ScopeKey, BTreeMap<TypeId, u64>> = BTreeMap::new();
        let mut scope_order: Vec<ScopeKey> = Vec::new();
        let mut type_order: BTreeMap<ScopeKey, Vec<Arc<TypeDecl>>> = BTreeMap::new();

        for record in working.records().in_order() {
            let type_decl = record.after().type_decl();
            if type_decl.cap().is_none() {
                continue;
            }

            let scope = record.address().scope();
            if !alive_before.contains_key(scope) {
                scope_order.push(scope.clone());
            }
            let before = alive_before.entry(scope.clone()).or_default();
            if !before.contains_key(&type_decl.id()) {
                type_order.entry(scope.clone()).or_default().push(Arc::clone(type_decl));
            }

            let was_alive = working
                .row(record.address())
                .and_then(HeldRow::row)
                .is_some_and(|row| row.record().is_alive());
            *before.entry(type_decl.id()).or_default() += u64::from(was_alive);
            let after = alive_after.entry(scope.clone()).or_default();
            *after.entry(type_decl.id()).or_default() +=
                u64::from(record.after().record().is_alive());
        }

        let mut scopes: BTreeMap<ScopeKey, BTreeMap<TypeId, u64>> = BTreeMap::new();
        for (scope, types) in &type_order {
            for type_decl in types {
                let type_id = type_decl.id();
                let counter = working.head(scope).map_or(0, |head| head.counter(type_id));
                let before = alive_before.get(scope).and_then(|counts| counts.get(&type_id));
                let before = before.copied().unwrap_or(0);
                let after = alive_after.get(scope).and_then(|counts| counts.get(&type_id));
                let after = after.copied().unwrap_or(0);
                if counter < before {
                    return Err(StoreFault::Fault(FaultCause::CounterBelowAlive {
                        scope: Box::new(scope.clone()),
                        type_name: type_decl.name().into(),
                        counter,
                        alive: before,
                    }));
                }

                scopes.entry(scope.clone()).or_default().insert(type_id, counter - before + after);
            }
        }

        Ok(Self {
            scopes,
            scope_order,
            type_order,
        })
    }

    // Step 12: a count that grows past its cap is refused `cap`, the first in the order touched.
    pub fn refuse_growth(&self, working: &Working) -> Result<(), Refusal> {
        for scope in &self.scope_order {
            for type_decl in self.type_order.get(scope).map_or(&[][..], Vec::as_slice) {
                let Some(cap) = type_decl.cap() else {
                    unreachable!("only capped types are counted");
                };
                let type_id = type_decl.id();
                let before = working.head(scope).map_or(0, |head| head.counter(type_id));
                let after = self.scopes.get(scope).and_then(|counts| counts.get(&type_id));
                let Some(&after) = after else {
                    unreachable!("every type in the order is counted");
                };
                if after > cap && after > before {
                    let detail = BTreeMap::from([
                        (Box::from("type"), Json::String(type_decl.name().into())),
                        (Box::from("cap"), Json::Number(Number::count(cap))),
                    ]);
                    let detail = Json::Object(Object::new(detail));
                    return Err(Refusal::new(RefusalCode::Cap).with_detail(detail));
                }
            }
        }

        Ok(())
    }

    pub fn scopes(&self) -> &BTreeMap<ScopeKey, BTreeMap<TypeId, u64>> {
        &self.scopes
    }
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::declarations::registry::Registry;
    use sync_core::id::{AccountId, ProductName, ReplicaId};
    use sync_core::limits::MAX_RECORD_BYTES;
    use sync_core::row::Row;
    use sync_core::seq::IntentNumber;

    use super::*;
    use crate::admission::join::JoinPass;
    use crate::admission::{identity, shape};
    use crate::ports::product::Origin;
    use crate::ports::store::{HeldScope, LockMode, ScopeHead, StoredRow};

    fn counted(registry: &Registry, cards: u64, intent: &str) -> Result<Counts, Refusal> {
        let working = joined(registry, cards, intent);
        let counts = Counts::new(&working).unwrap();
        counts.refuse_growth(&working).map(|()| counts)
    }

    fn joined(registry: &Registry, cards: u64, intent: &str) -> Working {
        let john = AccountId::new("John Doe").unwrap();
        let origin = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let server_now = EpochMs::new(1_000_000).unwrap();
        let intent = Json::parse(intent.as_bytes()).unwrap();
        let intent = shape::check(registry, &john, &origin, &intent, server_now).unwrap();

        let card = registry.type_decl("card").unwrap().id();
        let head = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap())
            .with_counter(card, cards);
        let row = Json::parse(
            br#"{"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
                "born": "1000:0:r_aaaaaaaaaaaa", "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]},
                "seq": 1, "rc": 1000, "ru": 1000}"#,
        )
        .unwrap();
        let row = StoredRow::new(head.key().clone(), &Row::decode(registry, &row).unwrap());

        let working = Working::new(&john, intent, server_now)
            .with_locked(vec![HeldScope::new(head, LockMode::NoKeyUpdate, false)])
            .with_rows(vec![row])
            .unwrap();
        let identified = identity::apply(&working).unwrap();
        JoinPass::new(working.with_identified(identified), None, MAX_RECORD_BYTES).run().unwrap()
    }

    #[test]
    fn a_count_already_past_its_cap_may_trade_one_record_for_another_but_never_grow() {
        let registry = probe();
        let card = registry.type_decl("card").unwrap().id();

        let traded = counted(
            &registry,
            4,
            r#"{"scope": "self/probe", "d": [
                {"t": "card", "id": "card0001", "born": "1000:0:r_aaaaaaaaaaaa", "life": ["dead", "2000:0:r_aaaaaaaaaaaa"]},
                {"t": "card", "id": "card0002", "born": "2000:0:r_aaaaaaaaaaaa", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"],
                 "f": {"title": ["Small task", "2000:0:r_aaaaaaaaaaaa"]}}]}"#,
        );
        let grown = counted(
            &registry,
            4,
            r#"{"scope": "self/probe", "d": [
                {"t": "card", "id": "card0002", "born": "2000:0:r_aaaaaaaaaaaa", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"],
                 "f": {"title": ["Small task", "2000:0:r_aaaaaaaaaaaa"]}}]}"#,
        );

        let scope = ScopeHead::product(
            AccountId::new("John Doe").unwrap(),
            ProductName::new("probe").unwrap(),
        );
        let scopes = BTreeMap::from([(scope.key().clone(), BTreeMap::from([(card, 4)]))]);
        let detail = Json::parse(br#"{"cap": 3, "type": "card"}"#).unwrap();
        assert_eq!(traded.map(|counts| counts.scopes().clone()), Ok(scopes));
        assert_eq!(
            grown.map(|counts| counts.scopes().clone()),
            Err(Refusal::new(RefusalCode::Cap).with_detail(detail))
        );
    }

    #[test]
    fn a_stored_counter_below_the_alive_records_it_counts_is_a_fault_naming_both_counts() {
        let registry = probe();

        let working = joined(
            &registry,
            0,
            r#"{"scope": "self/probe", "d": [
                {"t": "card", "id": "card0001", "born": "1000:0:r_aaaaaaaaaaaa", "life": ["dead", "2000:0:r_aaaaaaaaaaaa"]},
                {"t": "card", "id": "card0002", "born": "2000:0:r_aaaaaaaaaaaa", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"],
                 "f": {"title": ["Small task", "2000:0:r_aaaaaaaaaaaa"]}}]}"#,
        );
        let counted = Counts::new(&working).map(|counts| counts.scopes().clone());

        let fault = counted.map_err(|fault| fault.to_string());
        assert_eq!(
            fault,
            Err("fault: acct:John Doe/probe counts 0 alive card records, fewer than the 1 this admission found alive".into())
        );
    }

    fn probe() -> Registry {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        Registry::load(&Json::parse(document).unwrap()).unwrap()
    }
}
