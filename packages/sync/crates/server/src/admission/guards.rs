use std::collections::BTreeMap;

use sync_core::codes::RefusalCode;
use sync_core::declarations::registry::Registry;
use sync_core::json::{Json, Object};

use crate::admission::working::{HeldRow, Working};
use crate::ports::product::WriteStamp;
use crate::ports::store::RowAddress;
use crate::refusal::Refusal;

// Step 7: each guard holds on the stored stamp or the stamp this intent writes; else `stale`.
pub fn hold(registry: &Registry, working: &Working) -> Result<(), Refusal> {
    let intent = working.intent();

    for guard in intent.guards() {
        let Some(type_decl) = registry.types().get(guard.key().type_id().index()) else {
            unreachable!("a guard's type is one step 2 found in the registry");
        };
        let Some(field) = type_decl.field_by_id(guard.field()) else {
            unreachable!("a guard's field is one step 2 found on its type");
        };

        let address = RowAddress::new(intent.scope().clone(), guard.key().clone());
        let stored = working.row(&address).map(HeldRow::record);
        let current = stored.and_then(|stored| stored.lattices().register(field));
        let current_stamp = current.map(|register| register.stamp());
        if current_stamp.as_ref() == guard.stamp() {
            continue;
        }

        let written = intent.deltas().iter().find(|delta| {
            delta.type_decl().id() == guard.key().type_id() && delta.id() == guard.key().id()
        });
        let written_stamp = written.and_then(|delta| delta.register_stamp(field));
        let carried = match (written_stamp, current_stamp) {
            (Some(WriteStamp::Carried(written)), Some(current)) => written == current,
            (Some(WriteStamp::Carried(_) | WriteStamp::Minted) | None, Some(_) | None) => false,
        };
        if carried {
            continue;
        }

        let current = current_stamp.map_or(Json::Null, |stamp| stamp.to_json());
        let detail = BTreeMap::from([
            (Box::from("t"), Json::String(type_decl.name().into())),
            (Box::from("id"), guard.key().id().to_json()),
            (Box::from("field"), Json::String(field.name().into())),
            (Box::from("current"), current),
        ]);
        let refusal =
            Refusal::new(RefusalCode::Stale).with_detail(Json::Object(Object::new(detail)));
        return Err(refusal);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::id::{AccountId, ProductName};
    use sync_core::row::Row;

    use super::*;
    use crate::admission::shape;
    use crate::ports::product::Origin;
    use crate::ports::store::{HeldScope, LockMode, ScopeHead, StoredRow};

    fn probe() -> Registry {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        Registry::load(&Json::parse(document).unwrap()).unwrap()
    }

    fn guarded(registry: &Registry, intent: &str) -> Result<(), Refusal> {
        let john = AccountId::new("John Doe").unwrap();
        let origin = Origin::Server { request: None };
        let server_now = EpochMs::new(1_000_000).unwrap();
        let intent = Json::parse(intent.as_bytes()).unwrap();
        let intent = shape::check(registry, &john, &origin, &intent, server_now).unwrap();

        let head = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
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

        hold(registry, &working)
    }

    #[test]
    fn a_guard_holds_on_the_stored_stamp_or_on_the_one_the_intent_writes_and_else_is_stale() {
        let registry = probe();

        let on_the_stored_stamp = guarded(
            &registry,
            r#"{"scope": "self/probe",
                "d": [{"t": "card", "id": "card0001", "born": "1000:0:r_aaaaaaaaaaaa", "f": {"body": ["Small task", null]}}],
                "guard": [{"t": "card", "id": "card0001", "field": "title", "stamp": "1000:0:r_aaaaaaaaaaaa"}]}"#,
        );
        let on_the_written_stamp = guarded(
            &registry,
            r#"{"scope": "self/probe",
                "d": [{"t": "card", "id": "card0001", "born": "1000:0:r_aaaaaaaaaaaa",
                       "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}}],
                "guard": [{"t": "card", "id": "card0001", "field": "title", "stamp": "900:0:r_aaaaaaaaaaaa"}]}"#,
        );
        let on_the_stamp_written_after_another_card = guarded(
            &registry,
            r#"{"scope": "self/probe",
                "d": [{"t": "card", "id": "card0002", "born": "1000:0:r_aaaaaaaaaaaa", "f": {"body": ["Small task", null]}},
                      {"t": "card", "id": "card0001", "born": "1000:0:r_aaaaaaaaaaaa",
                       "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}}],
                "guard": [{"t": "card", "id": "card0001", "field": "title", "stamp": "900:0:r_aaaaaaaaaaaa"}]}"#,
        );
        let on_an_older_stamp = guarded(
            &registry,
            r#"{"scope": "self/probe",
                "d": [{"t": "card", "id": "card0001", "born": "1000:0:r_aaaaaaaaaaaa", "f": {"body": ["Small task", null]}}],
                "guard": [{"t": "card", "id": "card0001", "field": "title", "stamp": "900:0:r_aaaaaaaaaaaa"}]}"#,
        );

        let detail = Json::parse(
            br#"{"current": "1000:0:r_aaaaaaaaaaaa", "field": "title", "id": "card0001", "t": "card"}"#,
        )
        .unwrap();
        let stale = Refusal::new(RefusalCode::Stale).with_detail(detail);
        assert_eq!(
            [
                on_the_stored_stamp,
                on_the_written_stamp,
                on_the_stamp_written_after_another_card,
                on_an_older_stamp
            ],
            [Ok(()), Ok(()), Ok(()), Err(stale)]
        );
    }
}
