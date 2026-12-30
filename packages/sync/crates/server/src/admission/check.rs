use std::collections::BTreeSet;

use sync_core::codes::RefusalCode;
use sync_core::id::{RecordId, RecordKey};

use crate::admission::identity::Op;
use crate::admission::working::Working;
use crate::ports::store::RowAddress;
use crate::refusal::Refusal;

// Step 10's engine rule: the parent each created or updated record names in its scope, alive.
pub struct Parents {
    named: BTreeSet<RowAddress>,
}

impl Parents {
    // A record that names no parent, or a value that is no id, is `parent-dead` before any read.
    pub fn new(working: &Working) -> Result<Self, Refusal> {
        let mut named = BTreeSet::new();
        for record in working.records().in_order() {
            let ops = record.ops();
            if !ops.contains(&Op::Create) && !ops.contains(&Op::Update) {
                continue;
            }
            let Some(field) = record.after().type_decl().parent() else {
                continue;
            };
            let Some(target) = field.target() else {
                unreachable!("the registry marks a ref field alone as a parent");
            };

            let id = record.parent().and_then(|value| RecordId::new(value).ok());
            let Some(id) = id else {
                return Err(Refusal::new(RefusalCode::ParentDead));
            };
            let scope = record.address().scope().clone();
            named.insert(RowAddress::new(scope, RecordKey::new(target, id)));
        }

        Ok(Self { named })
    }

    // The parents neither joined nor locked yet, which step 10 locks in one call.
    pub fn unloaded(&self, working: &Working) -> Vec<RowAddress> {
        let unloaded = self.named.iter().filter(|address| {
            working.records().get(address).is_none() && working.row(address).is_none()
        });
        unloaded.cloned().collect()
    }

    // `parent-dead` unless each named parent is alive as joined, else as stored.
    pub fn refuse_dead(&self, working: &Working) -> Result<(), Refusal> {
        for address in &self.named {
            let alive = match working.records().get(address) {
                Some(joined) => joined.after().record().is_alive(),
                None => working.row(address).is_some_and(|held| held.record().is_alive()),
            };
            if !alive {
                return Err(Refusal::new(RefusalCode::ParentDead));
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::declarations::registry::Registry;
    use sync_core::id::{AccountId, ProductName, ReplicaId};
    use sync_core::json::Json;
    use sync_core::limits::MAX_RECORD_BYTES;
    use sync_core::row::Row;
    use sync_core::seq::IntentNumber;

    use super::*;
    use crate::admission::join::JoinPass;
    use crate::admission::{identity, shape};
    use crate::ports::product::Origin;
    use crate::ports::store::{HeldScope, LockMode, ScopeHead, StoredRow};

    fn stored(registry: &Registry, rows: &[&str]) -> Vec<StoredRow> {
        let john = AccountId::new("John Doe").unwrap();
        let scope = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        rows.iter()
            .map(|row| {
                let row = Row::decode(registry, &Json::parse(row.as_bytes()).unwrap()).unwrap();
                StoredRow::new(scope.key().clone(), &row)
            })
            .collect()
    }

    fn joined(registry: &Registry, held: &[&str], intent: &str) -> Working {
        let john = AccountId::new("John Doe").unwrap();
        let origin = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let server_now = EpochMs::new(1_000_000).unwrap();
        let intent = Json::parse(intent.as_bytes()).unwrap();
        let intent = shape::check(registry, &john, &origin, &intent, server_now).unwrap();
        let head = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());

        let working = Working::new(&john, intent, server_now)
            .with_locked(vec![HeldScope::new(head, LockMode::NoKeyUpdate, false)])
            .with_rows(stored(registry, held))
            .unwrap();
        let identified = identity::apply(&working).unwrap();
        JoinPass::new(working.with_identified(identified), None, MAX_RECORD_BYTES).run().unwrap()
    }

    #[test]
    fn a_created_or_updated_record_needs_its_parent_alive_as_joined_or_as_stored_and_a_delete_names_none()
     {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let run = r#"{"t": "run", "id": "run00001", "life": ["alive", "1000:0:srv"], "born": "1000:0:srv",
            "f": {"startedAt": [1000, "1000:0:srv"]}, "seq": 1, "rc": 1000, "ru": 1000}"#;
        let lap = r#"{"t": "lap", "id": "lap00004", "life": ["alive", "2000:0:r_aaaaaaaaaaaa"],
            "born": "2000:0:r_aaaaaaaaaaaa", "f": {"runId": ["run00001", "2000:0:r_aaaaaaaaaaaa"],
            "at": [2000, "2000:0:r_aaaaaaaaaaaa"]}, "v": {"no": 1}, "seq": 2, "rc": 2000, "ru": 2000}"#;

        let under_stored_and_created = joined(
            &registry,
            &[],
            r#"{"scope": "self/probe", "d": [
                {"t": "run", "id": "run00009", "born": "5000:0:r_aaaaaaaaaaaa", "life": ["alive", "5000:0:r_aaaaaaaaaaaa"],
                 "f": {"startedAt": [5000, "5000:0:r_aaaaaaaaaaaa"]}},
                {"t": "lap", "id": "lap00001", "born": "5000:0:r_aaaaaaaaaaaa", "life": ["alive", "5000:0:r_aaaaaaaaaaaa"],
                 "f": {"runId": ["run00001", "5000:0:r_aaaaaaaaaaaa"], "at": [5000, "5000:0:r_aaaaaaaaaaaa"]}},
                {"t": "lap", "id": "lap00002", "born": "5000:0:r_aaaaaaaaaaaa", "life": ["alive", "5000:0:r_aaaaaaaaaaaa"],
                 "f": {"runId": ["run00009", "5000:0:r_aaaaaaaaaaaa"], "at": [5000, "5000:0:r_aaaaaaaaaaaa"]}}]}"#,
        );
        let under_absent = joined(
            &registry,
            &[],
            r#"{"scope": "self/probe", "d": [
                {"t": "lap", "id": "lap00003", "born": "5000:0:r_aaaaaaaaaaaa", "life": ["alive", "5000:0:r_aaaaaaaaaaaa"],
                 "f": {"runId": ["run00002", "5000:0:r_aaaaaaaaaaaa"], "at": [5000, "5000:0:r_aaaaaaaaaaaa"]}}]}"#,
        );
        let updated_under_dying = joined(
            &registry,
            &[run, lap],
            r#"{"scope": "self/probe", "d": [
                {"t": "run", "id": "run00001", "born": "1000:0:srv", "life": ["dead", "5000:0:r_aaaaaaaaaaaa"]},
                {"t": "lap", "id": "lap00004", "born": "2000:0:r_aaaaaaaaaaaa", "f": {"weight": [12, "5000:0:r_aaaaaaaaaaaa"]}}]}"#,
        );
        let deleted_under_dying = joined(
            &registry,
            &[run, lap],
            r#"{"scope": "self/probe", "d": [
                {"t": "run", "id": "run00001", "born": "1000:0:srv", "life": ["dead", "5000:0:r_aaaaaaaaaaaa"]},
                {"t": "lap", "id": "lap00004", "born": "2000:0:r_aaaaaaaaaaaa", "life": ["dead", "5000:0:r_aaaaaaaaaaaa"]}]}"#,
        );
        let unnamed = joined(
            &registry,
            &[],
            r#"{"scope": "self/probe", "d": [
                {"t": "lap", "id": "lap00005", "born": "5000:0:r_aaaaaaaaaaaa", "life": ["alive", "5000:0:r_aaaaaaaaaaaa"],
                 "f": {"at": [5000, "5000:0:r_aaaaaaaaaaaa"]}}]}"#,
        );

        let answers = [
            under_stored_and_created,
            under_absent,
            updated_under_dying,
            deleted_under_dying,
        ]
        .map(|working| {
            let parents = Parents::new(&working).unwrap();
            let unloaded = parents.unloaded(&working);
            let found = stored(&registry, &[run]);
            let found = found.into_iter().filter(|row| unloaded.contains(row.address()));
            let working = working.with_rows(found.collect()).unwrap();
            let unloaded: Vec<String> = unloaded
                .iter()
                .map(|address| address.key().id().canonical().as_str().into())
                .collect();
            (unloaded, parents.refuse_dead(&working))
        });
        let parent_dead = Refusal::new(RefusalCode::ParentDead);

        assert_eq!(
            answers,
            [
                (vec![r#""run00001""#.to_string()], Ok(())),
                (vec![r#""run00002""#.to_string()], Err(parent_dead.clone())),
                (vec![], Err(parent_dead.clone())),
                (vec![], Ok(())),
            ]
        );
        assert_eq!(Parents::new(&unnamed).map(|_| ()), Err(parent_dead));
    }
}
