use sync_core::id::ScopeKey;

use crate::admission::working::{HeldRow, Working};
use crate::ports::inverse::{Evidence, SkipCode};
use crate::ports::store::{Epoch, RowAddress, ScopeHead, Stored};

// Step 8, §6.4: an inverse's evidence against the scopes and records it holds or has seen, as the caller reads
// them. A scope that is absent, dead or not the caller's to read holds nothing, and none tells which.
pub struct Proof<'w> {
    working: &'w Working,
    epoch: &'w Epoch,
}

impl<'w> Proof<'w> {
    pub fn new(working: &'w Working, epoch: &'w Epoch) -> Self {
        Self { working, epoch }
    }

    // The first condition the evidence breaks, its epoch first, then its fields, records and scopes.
    pub fn broken_condition(&self, evidence: &Evidence) -> Option<SkipCode> {
        if !evidence.expected_epoch().names(self.epoch) {
            return Some(SkipCode::EpochChanged);
        }

        let owns_every_field = evidence.owned_fields().iter().all(|(address, version)| {
            let stored = self.stored(address);
            stored.is_some_and(|stored| version.is_held(stored.record()))
        });
        if !owns_every_field {
            return Some(SkipCode::VersionChanged);
        }

        let keeps_every_record = evidence.created_records().iter().all(|(address, footprint)| {
            let stored = self.stored(address);
            stored.is_some_and(|stored| footprint.is_current(stored.record(), stored.seq()))
        });
        if !keeps_every_record {
            return Some(SkipCode::RecordChanged);
        }

        let keeps_every_scope = evidence
            .created_scopes()
            .iter()
            .all(|(scope, seq)| self.standing(scope).map(ScopeHead::seq) == Some(*seq));
        (!keeps_every_scope).then_some(SkipCode::ScopeChanged)
    }

    // The head of a scope that stands for the caller: its own product's, or one of a tree the caller
    // reads. An overlay died with its tree, though the tree was seen alive before the overlay was locked.
    pub fn standing(&self, scope: &ScopeKey) -> Option<&'w ScopeHead> {
        let scopes = self.working.scopes();
        let head = scopes.known_head(scope).filter(|head| head.is_alive())?;
        let place = scope.place();
        let Some(tree) = place.tree() else {
            return Some(head);
        };

        let tree = scopes.known_head(&ScopeKey::tree(tree))?;
        scopes.reader().reads(tree).then_some(head)
    }

    // A record as the scope that holds it stores it, none where that scope does not stand.
    pub fn stored(&self, address: &RowAddress) -> Option<&'w Stored> {
        self.standing(address.scope())?;
        self.working.row(address).map(HeldRow::stored)
    }
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::declarations::registry::Registry;
    use sync_core::id::{AccountId, ProductName, TreeId};
    use sync_core::json::Json;
    use sync_core::row::Row;
    use sync_core::seq::Seq;

    use super::*;
    use crate::admission::shape;
    use crate::ports::product::Origin;
    use crate::ports::store::{HeldScope, LockMode, StoredRow};

    #[test]
    fn evidence_names_the_first_condition_it_breaks_and_a_scope_its_caller_cannot_read_holds_none()
    {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let board = registry.type_decl("board").unwrap().id();
        let seq = Seq::new(3).unwrap();

        let product = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let tree = |id: &str, owner: &AccountId| {
            let tree = TreeId::new(id).unwrap();
            let governing = ScopeHead::product(owner.clone(), ProductName::new("probe").unwrap());
            let head = ScopeHead::tree(tree, owner.clone(), governing.key().clone(), board);
            head.unwrap().with_seq(seq)
        };
        let overlay =
            |id: &str| ScopeHead::overlay(john.clone(), TreeId::new(id).unwrap()).with_seq(seq);
        let dead_at = EpochMs::new(5_000).unwrap();
        let held = [
            product.clone(),
            tree("b_00000001", &john),
            tree("b_00000004", &john).killed(dead_at),
            overlay("b_00000002"),
            overlay("b_00000003"),
            overlay("b_00000006").killed(dead_at),
        ];
        let seen = [
            tree("b_00000002", &jane),
            tree("b_00000003", &jane).with_open(true),
            tree("b_00000006", &jane).with_open(true),
        ];
        let card = Json::parse(
            br#"{"t": "card", "id": "card0001", "life": ["alive", "1000:0:srv"], "born": "1000:0:srv",
                "f": {"title": ["Big task", "2000:0:srv"]}, "seq": 2, "rc": 1000, "ru": 2000}"#,
        )
        .unwrap();
        let card = StoredRow::new(
            product.key().clone(),
            &Row::decode(&registry, &card).unwrap(),
        );

        let server_now = EpochMs::new(1_000_000).unwrap();
        let intent = Json::parse(
            br#"{"scope": "self/probe", "cmd": {"name": "probe.capture", "args": {}}}"#,
        )
        .unwrap();
        let server = Origin::Server { request: None };
        let intent = shape::check(&registry, &john, &server, &intent, server_now).unwrap();
        let working = Working::new(&john, intent, server_now)
            .with_seen(&seen.clone().map(|head| head.key().clone()), seen.to_vec())
            .with_locked(
                held.map(|head| HeldScope::new(head, LockMode::NoKeyUpdate, false)).to_vec(),
            )
            .with_rows(vec![card])
            .unwrap();
        let epoch = Epoch::new("ep-1").unwrap();
        let proof = Proof::new(&working, &epoch);

        let broken = |epoch: &str, title: &str, life: &str, scope: &str, seq: u64| {
            let evidence = format!(
                r#"{{"expectedEpoch": "{epoch}",
                    "ownedFields": [{{"target": {{"scope": "self/probe", "t": "card", "id": "card0001", "slot": {{"kind": "field", "name": "title"}}}},
                        "version": {{"kind": "stamp", "stamp": "{title}"}}}}],
                    "unchangedCreatedRecords": [{{"record": {{"scope": "self/probe", "t": "card", "id": "card0001"}}, "rowSeq": 2,
                        "footprint": [
                            {{"slot": {{"kind": "born"}}, "version": {{"kind": "stamp", "stamp": "1000:0:srv"}}}},
                            {{"slot": {{"kind": "life"}}, "version": {{"kind": "stamp", "stamp": "{life}"}}}},
                            {{"slot": {{"kind": "field", "name": "title"}}, "version": {{"kind": "stamp", "stamp": "2000:0:srv"}}}}]}}],
                    "unchangedCreatedScopes": [{{"scope": "{scope}", "seq": {seq}}}]}}"#
            );
            let evidence = Json::parse(evidence.as_bytes()).unwrap();
            let evidence = Evidence::parse(&registry, &john, &evidence).unwrap();
            proof.broken_condition(&evidence).map(SkipCode::name)
        };

        let past_d18 = "Epoch one, written sixty-five bytes long: one past what D-18 lets";
        assert_eq!(
            [
                broken("ep-2", "900:0:srv", "900:0:srv", "tree/b_00000001", 2),
                broken(past_d18, "2000:0:srv", "1000:0:srv", "tree/b_00000001", 3),
                broken("ep-1", "900:0:srv", "900:0:srv", "tree/b_00000001", 2),
                broken("ep-1", "2000:0:srv", "900:0:srv", "tree/b_00000001", 2),
                broken("ep-1", "2000:0:srv", "1000:0:srv", "tree/b_00000001", 2),
                broken("ep-1", "2000:0:srv", "1000:0:srv", "tree/b_00000001", 3),
            ],
            [
                Some("epoch-changed"),
                Some("epoch-changed"),
                Some("version-changed"),
                Some("record-changed"),
                Some("scope-changed"),
                None
            ]
        );

        let scopes = [
            "tree/b_00000001",
            "tree/b_00000002",
            "tree/b_00000003",
            "tree/b_00000004",
            "tree/b_00000005",
            "self/overlay/b_00000002",
            "self/overlay/b_00000003",
            "self/overlay/b_00000006",
        ];
        let standing = scopes
            .into_iter()
            .filter(|scope| broken("ep-1", "2000:0:srv", "1000:0:srv", scope, 3).is_none());
        assert_eq!(
            standing.collect::<Vec<&str>>(),
            [
                "tree/b_00000001",
                "tree/b_00000003",
                "self/overlay/b_00000003"
            ]
        );
    }
}
