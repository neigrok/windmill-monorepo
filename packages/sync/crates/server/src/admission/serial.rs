use std::collections::BTreeMap;

use sync_core::declarations::fields::FieldKind;
use sync_core::seq::Serial;

use crate::admission::working::{Numbered, Records};
use crate::ports::store::SerialGroup;

// Step 11's groups: one per unset serial field of each record it numbers, for the stored maximums.
pub fn groups(records: &Records) -> Vec<SerialGroup> {
    let mut groups = Vec::new();
    for record in records.in_order().filter(|record| record.is_numbered()) {
        let after = record.after();
        for field in after.type_decl().fields() {
            let FieldKind::Serial(_) = field.kind() else {
                continue;
            };
            if after.serial(field).is_none() {
                groups.push(SerialGroup::new(
                    record.address().scope().clone(),
                    after,
                    field,
                ));
            }
        }
    }
    groups
}

// Step 11: an unset serial is one past its group's greatest, stored or numbered earlier in this admission.
pub fn assign(records: &Records, stored: &BTreeMap<SerialGroup, Serial>) -> Vec<Numbered> {
    let mut greatest = stored.clone();
    let mut assigned = Vec::new();

    for record in records.in_order().filter(|record| record.is_numbered()) {
        let after = record.after();
        for field in after.type_decl().fields() {
            let FieldKind::Serial(_) = field.kind() else {
                continue;
            };
            let group = SerialGroup::new(record.address().scope().clone(), after, field);
            if let Some(carried) = after.serial(field) {
                let max = greatest.entry(group).or_insert(carried);
                *max = carried.max(*max);
                continue;
            }

            let next = greatest.get(&group).map_or(1, |max| max.get() + 1);
            let Some(serial) = Serial::new(next) else {
                unreachable!("one past a stored serial is a serial");
            };
            greatest.insert(group, serial);
            assigned.push(Numbered::new(record.address().clone(), field.id(), serial));
        }
    }

    assigned
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::declarations::registry::Registry;
    use sync_core::id::{AccountId, ProductName, ReplicaId};
    use sync_core::json::Json;
    use sync_core::limits::MAX_RECORD_BYTES;
    use sync_core::seq::IntentNumber;

    use super::*;
    use crate::admission::join::JoinPass;
    use crate::admission::working::Working;
    use crate::admission::{identity, shape};
    use crate::ports::product::Origin;
    use crate::ports::store::{HeldScope, ScopeHead};

    #[test]
    fn new_laps_number_past_their_groups_stored_greatest_and_each_other_in_join_order() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let origin = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let server_now = EpochMs::new(1_000_000).unwrap();
        let intent = Json::parse(
            br#"{"scope": "self/probe", "d": [
                {"t": "lap", "id": "lap00009", "born": "5000:0:r_aaaaaaaaaaaa", "life": ["alive", "5000:0:r_aaaaaaaaaaaa"],
                 "f": {"runId": ["run00001", "5000:0:r_aaaaaaaaaaaa"], "at": [5000, "5000:0:r_aaaaaaaaaaaa"]}},
                {"t": "lap", "id": "lap00008", "born": "5000:0:r_aaaaaaaaaaaa", "life": ["alive", "5000:0:r_aaaaaaaaaaaa"],
                 "f": {"runId": ["run00001", "5000:0:r_aaaaaaaaaaaa"], "at": [5000, "5000:0:r_aaaaaaaaaaaa"]}},
                {"t": "lap", "id": "lap00007", "born": "5000:0:r_aaaaaaaaaaaa", "life": ["alive", "5000:0:r_aaaaaaaaaaaa"],
                 "f": {"runId": ["run00002", "5000:0:r_aaaaaaaaaaaa"], "at": [5000, "5000:0:r_aaaaaaaaaaaa"]}}]}"#,
        )
        .unwrap();
        let intent = shape::check(&registry, &john, &origin, &intent, server_now).unwrap();
        let head = ScopeHead::product(john, ProductName::new("probe").unwrap());

        let working =
            Working::new(intent, server_now).with_locked(vec![HeldScope::new(head, false)]);
        let identified = identity::apply(&working).unwrap();
        let working = JoinPass::new(working.with_identified(identified), None, MAX_RECORD_BYTES)
            .run()
            .unwrap();

        let groups = groups(working.records());
        let first_run = groups[0].clone();
        let stored = BTreeMap::from([(first_run, Serial::new(2).unwrap())]);

        let numbered = assign(working.records(), &stored);

        let numbered: Vec<(Json, u64)> = numbered
            .iter()
            .map(|numbered| {
                (
                    numbered.address().key().id().to_json(),
                    numbered.serial().get(),
                )
            })
            .collect();
        let lap_id = |id: &str| Json::String(id.into());
        assert_eq!(
            numbered,
            [
                (lap_id("lap00009"), 3),
                (lap_id("lap00008"), 4),
                (lap_id("lap00007"), 1)
            ]
        );
    }
}
