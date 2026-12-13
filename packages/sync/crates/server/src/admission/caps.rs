use std::collections::BTreeMap;
use std::sync::Arc;

use sync_core::declarations::types::TypeDecl;
use sync_core::id::{ScopeKey, TypeId};
use sync_core::json::{Json, Object};
use sync_core::number::Number;

use crate::admission::working::{HeldRow, Working};
use crate::refusal::{Refusal, RefusalCode};

// Each scope's count of alive records per capped type, after the admission.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    scopes: BTreeMap<ScopeKey, BTreeMap<TypeId, u64>>,
}

impl Counts {
    // Step 12: each capped count after the joins; one that grows past its cap is refused `cap`.
    pub fn new(working: &Working) -> Result<Self, Refusal> {
        let mut scopes: BTreeMap<ScopeKey, BTreeMap<TypeId, u64>> = BTreeMap::new();
        let mut scope_order: Vec<ScopeKey> = Vec::new();
        let mut type_order: BTreeMap<ScopeKey, Vec<Arc<TypeDecl>>> = BTreeMap::new();

        for record in working.records().in_order() {
            let type_decl = record.after().type_decl();
            if type_decl.cap().is_none() {
                continue;
            }

            let scope = record.address().scope();
            let before = working.head(scope).map_or(0, |head| head.counter(type_decl.id()));
            let was_alive = working
                .row(record.address())
                .and_then(HeldRow::row)
                .is_some_and(|row| row.record().is_alive());
            let is_alive = record.after().is_alive();

            if !scopes.contains_key(scope) {
                scope_order.push(scope.clone());
            }
            let counts = scopes.entry(scope.clone()).or_default();
            if !counts.contains_key(&type_decl.id()) {
                type_order.entry(scope.clone()).or_default().push(Arc::clone(type_decl));
            }
            let count = counts.entry(type_decl.id()).or_insert(before);
            *count = (*count + u64::from(is_alive)).saturating_sub(u64::from(was_alive));
        }

        for scope in &scope_order {
            for type_decl in type_order.get(scope).map_or(&[][..], Vec::as_slice) {
                let Some(cap) = type_decl.cap() else {
                    unreachable!("only capped types are counted");
                };
                let type_id = type_decl.id();
                let before = working.head(scope).map_or(0, |head| head.counter(type_id));
                let after = scopes.get(scope).and_then(|counts| counts.get(&type_id)).copied();
                let after = after.unwrap_or(before);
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

        Ok(Self { scopes })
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
    use crate::ports::store::{HeldScope, ScopeHead, StoredRow};

    fn counted(registry: &Registry, cards: u64, intent: &str) -> Result<Counts, Refusal> {
        let john = AccountId::new("John Doe").unwrap();
        let origin = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let server_now = EpochMs::new(1_000_000).unwrap();
        let intent = Json::parse(intent.as_bytes()).unwrap();
        let intent = shape::check(registry, &john, &origin, &intent, server_now).unwrap();

        let card = registry.type_decl("card").unwrap().id();
        let head =
            ScopeHead::product(john, ProductName::new("probe").unwrap()).with_counter(card, cards);
        let row = Json::parse(
            br#"{"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
                "born": "1000:0:r_aaaaaaaaaaaa", "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]},
                "seq": 1, "rc": 1000, "ru": 1000}"#,
        )
        .unwrap();
        let row = StoredRow::new(head.key().clone(), &Row::decode(registry, &row).unwrap());

        let working = Working::new(intent, server_now)
            .with_locked(vec![HeldScope::new(head, false)])
            .with_rows(vec![row])
            .unwrap();
        let identified = identity::apply(&working).unwrap();
        let working = JoinPass::new(working.with_identified(identified), None, MAX_RECORD_BYTES)
            .run()
            .unwrap();
        Counts::new(&working)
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
            grown,
            Err(Refusal::new(RefusalCode::Cap).with_detail(detail))
        );
    }

    fn probe() -> Registry {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        Registry::load(&Json::parse(document).unwrap()).unwrap()
    }
}
