use std::collections::BTreeMap;

use sync_core::id::ScopeKey;

use crate::admission::scopes::KnownScopes;
use crate::ports::store::{FoundRows, ScopeHead};

// The first head read of each scope another may move, alone or beside a product's rows or evidence's, to read again.
#[derive(Default)]
pub struct Moment {
    heads: BTreeMap<ScopeKey, Option<ScopeHead>>,
    kept: BTreeMap<ScopeKey, Option<ScopeHead>>,
}

impl Moment {
    pub fn new() -> Self {
        Self::default()
    }

    // The heads the working set's rows were read beside, which a product's later read of their scope stands on.
    pub fn keep_beside(&mut self, found: &FoundRows, scopes: &KnownScopes) {
        for (scope, head) in found.heads() {
            if scopes.another_may_move(scope) {
                self.kept.entry(scope.clone()).or_insert_with(|| head.clone());
            }
        }
    }

    // The heads a product's read found beside its rows, of the scopes another may move, unless one was kept.
    pub fn stand_beside(&mut self, found: &FoundRows, scopes: &KnownScopes) {
        for (scope, head) in found.heads() {
            if scopes.another_may_move(scope) {
                let kept = self.kept.get(scope).unwrap_or(head);
                self.heads.entry(scope.clone()).or_insert_with(|| kept.clone());
            }
        }
    }

    // A head read alone: as known where no other may move it, else as the admission's reads stood on it, standing too.
    pub fn stand_head<'m>(
        &'m mut self,
        scope: &ScopeKey,
        scopes: &'m KnownScopes,
    ) -> Option<&'m ScopeHead> {
        if !scopes.another_may_move(scope) {
            return scopes.known_head(scope);
        }

        let stood = self.heads.entry(scope.clone()).or_insert_with(|| match self.kept.get(scope) {
            Some(kept) => kept.clone(),
            None => scopes.known_head(scope).cloned(),
        });
        stood.as_ref()
    }

    // A tree found absent, which its owner may make meanwhile; one hidden from the caller stays hidden (INV-7(e)).
    pub fn stand_absent(&mut self, tree: &ScopeKey, scopes: &KnownScopes) {
        if scopes.finds_absent(tree) {
            self.heads.entry(tree.clone()).or_insert(None);
        }
    }

    pub fn scopes(&self) -> Vec<ScopeKey> {
        self.heads.keys().cloned().collect()
    }

    // The scopes the closing read finds moved: come or gone, written since, or dead since.
    pub fn moved(&self, closing: &[ScopeHead]) -> Vec<ScopeKey> {
        let closing: BTreeMap<&ScopeKey, &ScopeHead> =
            closing.iter().map(|head| (head.key(), head)).collect();

        let moved = self.heads.iter().filter(|(scope, read)| match (read, closing.get(scope)) {
            (Some(read), Some(now)) => !read.stands_in(now),
            (None, None) => false,
            (Some(_), None) | (None, Some(_)) => true,
        });
        moved.map(|(scope, _)| scope.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use sync_core::clock::EpochMs;
    use sync_core::declarations::registry::Registry;
    use sync_core::id::{AccountId, TreeId};
    use sync_core::json::Json;
    use sync_core::seq::Seq;

    use super::*;
    use crate::ports::store::{HeldScope, LockMode, ScopeState};

    #[test]
    fn a_head_stands_until_a_write_bumps_its_seq_a_death_marks_it_or_it_goes_or_comes() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let governor = registry.governor().unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let janes_product = ScopeKey::parse("acct:Jane Doe/probe").unwrap();
        let johns_product = ScopeKey::parse("acct:John Doe/probe").unwrap();
        let tree = |id: &str, owner: &AccountId, product: &ScopeKey| {
            let id = TreeId::new(id).unwrap();
            let head = ScopeHead::tree(id, owner.clone(), product.clone(), governor).unwrap();
            head.with_open(true).with_seq(Seq::new(5).unwrap())
        };
        let written = tree("b_00000001", &jane, &janes_product);
        let killed = tree("b_00000002", &jane, &janes_product);
        let gone = tree("b_00000003", &jane, &janes_product);
        let still = tree("b_00000004", &jane, &janes_product);
        let held = tree("b_00000005", &john, &johns_product);
        let come = tree("b_00000006", &jane, &janes_product);
        let private = tree("b_00000007", &jane, &janes_product).with_open(false);

        let seen = [&written, &killed, &gone, &still, &held, &come, &private]
            .map(|head| head.key().clone());
        let found = vec![
            written.clone(),
            killed.clone(),
            gone.clone(),
            still.clone(),
            private.clone(),
        ];
        let scopes =
            KnownScopes::new(&john).with_seen(&seen, found).with_held(vec![HeldScope::new(
                held.clone(),
                LockMode::NoKeyUpdate,
                false,
            )]);
        let asked: BTreeSet<&ScopeKey> = seen.iter().collect();
        let found = FoundRows::new(
            &asked,
            vec![
                written.clone(),
                killed.clone(),
                gone,
                still.clone(),
                held.clone(),
            ],
            Vec::new(),
        );
        let mut moment = Moment::new();
        moment.stand_beside(&found, &scopes);
        moment.stand_absent(come.key(), &scopes);
        moment.stand_absent(private.key(), &scopes);

        let closing = [
            written.with_seq(Seq::new(6).unwrap()),
            killed.killed(EpochMs::new(9_000).unwrap()),
            still,
            held.with_seq(Seq::new(6).unwrap()),
            come,
            private.with_open(true),
        ];

        assert_eq!(
            moment.scopes().iter().map(ScopeKey::as_str).collect::<Vec<_>>(),
            [
                "tree:b_00000001",
                "tree:b_00000002",
                "tree:b_00000003",
                "tree:b_00000004",
                "tree:b_00000006"
            ]
        );
        assert_eq!(
            moment.moved(&closing).iter().map(ScopeKey::as_str).collect::<Vec<_>>(),
            [
                "tree:b_00000001",
                "tree:b_00000002",
                "tree:b_00000003",
                "tree:b_00000006"
            ]
        );
    }

    #[test]
    fn a_head_read_alone_stands_where_the_reads_beside_it_stood_and_alone_or_beside_rows_where_another_may_move_it()
     {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let governor = registry.governor().unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let janes_product = ScopeKey::parse("acct:Jane Doe/probe").unwrap();
        let johns_product = ScopeKey::parse("acct:John Doe/probe").unwrap();

        let tree = |id: &str, owner: &AccountId, product: &ScopeKey| {
            let id = TreeId::new(id).unwrap();
            let head = ScopeHead::tree(id, owner.clone(), product.clone(), governor).unwrap();
            head.with_open(true).with_seq(Seq::new(5).unwrap())
        };
        let alone = tree("b_00000001", &jane, &janes_product);
        let beside = tree("b_00000002", &jane, &janes_product);
        let kept = tree("b_00000003", &jane, &janes_product);
        let held = tree("b_00000004", &john, &johns_product);
        let absent = tree("b_00000005", &jane, &janes_product);
        let private = tree("b_00000006", &jane, &janes_product).with_open(false);
        let his = tree("b_00000007", &john, &johns_product);
        let his_dead =
            tree("b_00000008", &john, &johns_product).killed(EpochMs::new(5_000).unwrap());
        let written = |head: &ScopeHead| head.clone().with_seq(Seq::new(6).unwrap());

        let asked = [
            &alone, &beside, &kept, &held, &absent, &private, &his, &his_dead,
        ]
        .map(|head| head.key().clone());
        let seen = vec![
            alone.clone(),
            beside.clone(),
            kept.clone(),
            private.clone(),
            his.clone(),
            his_dead.clone(),
        ];
        let scopes =
            KnownScopes::new(&john).with_seen(&asked, seen).with_held(vec![HeldScope::new(
                held.clone(),
                LockMode::NoKeyUpdate,
                false,
            )]);

        let found = |head: ScopeHead| {
            let key = head.key().clone();
            FoundRows::new(&BTreeSet::from([&key]), vec![head], Vec::new())
        };
        let mut moment = Moment::new();
        moment.keep_beside(&found(written(&kept)), &scopes);
        moment.stand_beside(&found(written(&beside)), &scopes);
        moment.stand_beside(&found(his.clone()), &scopes);
        moment.stand_beside(&found(his_dead.clone()), &scopes);

        let read: Vec<Option<u64>> = asked
            .iter()
            .map(|scope| moment.stand_head(scope, &scopes).map(|head| head.seq().get()))
            .collect();

        let closing = [
            written(&alone),
            written(&beside),
            written(&kept),
            written(&held),
            absent,
            private,
            written(&his),
            his_dead.with_state(ScopeState::Purged {
                at: EpochMs::new(9_000).unwrap(),
            }),
        ];

        assert_eq!(
            read,
            [
                Some(5),
                Some(6),
                Some(6),
                Some(5),
                None,
                None,
                Some(5),
                Some(5)
            ]
        );
        assert_eq!(
            moment.scopes().iter().map(ScopeKey::as_str).collect::<Vec<_>>(),
            [
                "tree:b_00000001",
                "tree:b_00000002",
                "tree:b_00000003",
                "tree:b_00000005",
                "tree:b_00000008"
            ]
        );
        assert_eq!(
            moment.moved(&closing).iter().map(ScopeKey::as_str).collect::<Vec<_>>(),
            ["tree:b_00000001", "tree:b_00000005", "tree:b_00000008"]
        );
    }
}
