use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::registry::Registry;
use sync_core::id::{RecordKey, ScopeKey, ScopePlace, TreeId};

use crate::access::Writable;
use crate::admission::access::ScopePasses;
use crate::admission::scopes::KnownScopes;
use crate::admission::working::Working;
use crate::ports::inverse::Evidence;
use crate::ports::product::Declared;
use crate::refusal::{Refusal, RefusalCode};

// How step 8 reaches a scope declared to it: as a target, or as a tree that is one only where it stands.
enum Reach {
    Target,
    WhereItStands,
}

// Step 8 before its locks: the scopes beyond its own that an intent's rules and command declare, each by its reach,
// those an inverse's evidence names beside them, and the trees it names as created, which the inverse may kill.
pub struct Declarations {
    reach: BTreeMap<ScopeKey, Reach>,
    evidence: BTreeSet<ScopeKey>,
    created_trees: BTreeSet<ScopeKey>,
}

impl Declarations {
    // What the rules and the command declared, and what the evidence names, less the intent's own scope: step 3
    // holds it. A tree declared both ways is a target.
    pub fn new(origin: &ScopeKey, declared: &[Declared], evidence: Option<&Evidence>) -> Self {
        let targets = declared.iter().flat_map(Declared::scopes);
        let mut reach: BTreeMap<ScopeKey, Reach> =
            targets.map(|scope| (scope.clone(), Reach::Target)).collect();
        for tree in declared.iter().flat_map(Declared::standing_trees) {
            reach.entry(ScopeKey::tree(tree)).or_insert(Reach::WhereItStands);
        }
        reach.remove(origin);

        let named = evidence.map(Evidence::scopes).unwrap_or_default();
        Self {
            reach,
            evidence: named.into_iter().filter(|scope| scope != origin).collect(),
            created_trees: evidence.map(Evidence::created_trees).unwrap_or_default(),
        }
    }

    // Every tree access to them hangs on that the admission knows nothing of yet, or has seen and does not hold still,
    // whatever its reach: read before any is locked.
    pub fn trees_to_read(&self, scopes: &KnownScopes) -> Vec<ScopeKey> {
        let named = self.reach.keys().chain(&self.evidence);
        let trees = named.filter_map(|scope| scope.place().tree().map(ScopeKey::tree));
        let trees: BTreeSet<ScopeKey> =
            trees.filter(|tree| !scopes.knows(tree) || scopes.only_sees(tree)).collect();
        trees.into_iter().collect()
    }

    // The declared trees no scope has, whatever their reach. Each is created by the intent, or stays absent to its
    // commit.
    pub fn absent_trees(&self, scopes: &KnownScopes) -> Vec<ScopeKey> {
        let absent = self.reach.keys().filter(|scope| match scope.place() {
            ScopePlace::Tree(_) => scopes.known_head(scope).is_none() && !scopes.hides(scope),
            ScopePlace::Product { .. } | ScopePlace::Overlay { .. } => false,
        });
        absent.cloned().collect()
    }

    // The governing ids of those trees, locked before the trees are read again: no other account's create of one is
    // under way from then on, and one that came first is seen.
    pub fn governing_ids(&self, registry: &Registry, scopes: &KnownScopes) -> Vec<RecordKey> {
        let Some(governor) = registry.governor() else {
            return Vec::new();
        };

        let trees = self.absent_trees(scopes);
        let governing = trees
            .iter()
            .filter_map(|tree| RecordKey::governing(governor, tree.place().tree()?).ok());
        governing.collect()
    }

    // The declared scopes that are targets as the admission knows them, in key order: each declared as one, and each
    // tree declared where it stands while its caller reads it.
    pub fn targets(&self, scopes: &KnownScopes) -> Vec<&ScopeKey> {
        let targets = self.reach.iter().filter(|(scope, reach)| match reach {
            Reach::Target => true,
            Reach::WhereItStands => scopes.reads(scope),
        });
        targets.map(|(scope, _)| scope).collect()
    }

    // A created tree its caller may write dies as the inverse may kill it. A target answers as an intent in it would
    // (§6.4), the first in key order, and one cleared is all the step may lock to write. An absent tree waits for
    // step 14, as does one hidden from an inverse's caller. Of the evidence only what the caller may write is held
    // still; the rest is read.
    pub fn clear(&self, working: &Working) -> Result<ScopePasses, Refusal> {
        let scopes = working.scopes();
        let absent: BTreeSet<ScopeKey> = self.absent_trees(scopes).into_iter().collect();
        let is_inverse = working.intent().evidence().is_some();

        let dying = self.created_trees.iter().filter_map(|tree| scopes.writable(tree).ok());
        let dying: Vec<Writable> = dying.collect();

        let mut written = Vec::new();
        for target in self.targets(scopes) {
            if absent.contains(target) || (is_inverse && scopes.hides(target)) {
                continue;
            }
            written.push(scopes.writable(target)?);
        }

        let kept = self.evidence.iter().filter_map(|scope| scopes.writable(scope).ok());
        let kept: Vec<Writable> = kept.collect();
        Ok(ScopePasses::new(&dying, &written, &kept))
    }

    // Once the lock pass is over, the targets as the locks, the governing ids and the hidden rule hold them to the
    // commit: a tree declared where it stands is one while its caller reads it, and no target at all otherwise, so
    // neither a receipt nor `not-found` names it.
    pub fn settled(self, scopes: &KnownScopes) -> Targets {
        let targets = self.targets(scopes).into_iter().cloned().collect();
        Targets {
            scopes: targets,
            evidence: self.evidence,
        }
    }
}

// Step 8 under its locks: its targets, its effects' only reach, and the scopes an inverse's evidence names beside
// them. None before it.
#[derive(Default)]
pub struct Targets {
    scopes: BTreeSet<ScopeKey>,
    evidence: BTreeSet<ScopeKey>,
}

impl Targets {
    pub fn scopes(&self) -> &BTreeSet<ScopeKey> {
        &self.scopes
    }

    // Whether step 8 declared it: a target, or a scope the inverse's evidence names.
    pub fn declares(&self, scope: &ScopeKey) -> bool {
        self.scopes.contains(scope) || self.evidence.contains(scope)
    }

    // Whether a target is the tree or an overlay of it, whose tree is held with it.
    pub fn names(&self, tree: &TreeId) -> bool {
        self.scopes.iter().any(|target| target.place().tree() == Some(tree))
    }

    // After step 14: a target no scope holds and no governing create here made is `not-found`, but
    // for one a scoped command's admission wrote nothing into (§6.4).
    pub fn refuse_absent(&self, working: &Working) -> Result<(), Refusal> {
        let written: BTreeSet<&ScopeKey> =
            working.records().in_order().map(|record| record.address().scope()).collect();
        let mut absent = self.scopes.iter().filter(|target| working.head(target).is_none());
        let scoped = working.intent().scoped_effects();
        if absent.any(|target| !scoped || written.contains(target)) {
            return Err(Refusal::new(RefusalCode::NotFound));
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::id::{AccountId, ProductName};
    use sync_core::json::Json;

    use super::*;
    use crate::admission::shape;
    use crate::ports::product::Origin;
    use crate::ports::store::{HeldScope, LockMode, ScopeHead};

    fn pass_names(passes: &ScopePasses) -> Vec<String> {
        let locks = passes.in_order().into_iter().flat_map(|pass| pass.locks());
        locks.map(|(scope, lock)| format!("{scope} {:?}", lock.mode())).collect()
    }

    #[test]
    fn a_target_answers_as_an_intent_in_it_so_a_tree_the_caller_cannot_read_is_not_found_as_an_absent_one_is()
     {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let board = registry.type_decl("board").unwrap().id();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let dead_at = EpochMs::new(5_000).unwrap();
        let johns_product = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let janes_product = ScopeHead::product(jane.clone(), ProductName::new("probe").unwrap());
        let tree = |id: &str, owner: &AccountId, governing: &ScopeHead| {
            let id = TreeId::new(id).unwrap();
            ScopeHead::tree(id, owner.clone(), governing.key().clone(), board).unwrap()
        };
        let johns_tree = tree("b_00000001", &john, &johns_product);
        let johns_dead_tree = tree("b_00000002", &john, &johns_product).killed(dead_at);
        let janes_private_tree = tree("b_00000003", &jane, &janes_product);
        let janes_open_tree = tree("b_00000004", &jane, &janes_product).with_open(true);
        let janes_dead_tree = tree("b_00000005", &jane, &janes_product).with_open(true);
        let janes_dead_tree = janes_dead_tree.killed(dead_at);
        let absent_tree = tree("b_00000006", &john, &johns_product);
        let overlay_of_private =
            ScopeHead::overlay(john.clone(), TreeId::new("b_00000003").unwrap());
        let overlay_of_open = ScopeHead::overlay(john.clone(), TreeId::new("b_00000004").unwrap());
        let janes_overlay_of_open =
            ScopeHead::overlay(jane.clone(), TreeId::new("b_00000004").unwrap());

        let intent = Json::parse(
            br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": null,
                "life": ["alive", null], "f": {"title": ["Big task", null]}}]}"#,
        )
        .unwrap();
        let server_now = EpochMs::new(1_000_000).unwrap();
        let server = Origin::Server { request: None };
        let intent = shape::check(&registry, &john, &server, &intent, server_now).unwrap();
        let locked = [
            &johns_product,
            &janes_product,
            &johns_tree,
            &johns_dead_tree,
            &janes_private_tree,
            &janes_open_tree,
            &janes_dead_tree,
        ];
        let locked =
            locked.map(|head| HeldScope::new(head.clone(), LockMode::NoKeyUpdate, false)).to_vec();
        let working = Working::new(&john, intent, server_now).with_locked(locked);

        let targets = [
            johns_tree.key(),
            johns_dead_tree.key(),
            janes_private_tree.key(),
            janes_open_tree.key(),
            janes_dead_tree.key(),
            overlay_of_private.key(),
            overlay_of_open.key(),
            janes_overlay_of_open.key(),
            janes_product.key(),
            absent_tree.key(),
        ];
        let answers = targets.map(|target| {
            let declared = Declared::new(BTreeSet::from([target.clone()]));
            let declarations = Declarations::new(working.intent().scope(), &[declared], None);
            declarations.clear(&working).map(|_| ())
        });
        let absent = Declared::new(BTreeSet::from([absent_tree.key().clone()]));
        let absent = Declarations::new(working.intent().scope(), &[absent], None);
        let absent = absent.settled(working.scopes());
        let before_created = absent.refuse_absent(&working);
        let working = working.with_created_tree(absent_tree.clone());
        let after_created = absent.refuse_absent(&working);

        let captured = Json::parse(
            br#"{"scope": "self/probe", "cmd": {"name": "probe.capture", "args": {}}}"#,
        )
        .unwrap();
        let captured = shape::check(&registry, &john, &server, &captured, server_now).unwrap();
        let captured = absent.refuse_absent(&Working::new(&john, captured, server_now));

        let not_found = Err(Refusal::new(RefusalCode::NotFound));
        let forbidden = Err(Refusal::new(RefusalCode::Forbidden));
        assert_eq!(
            answers,
            [
                Ok(()),
                Err(Refusal::new(RefusalCode::ScopeDead)),
                not_found.clone(),
                forbidden.clone(),
                not_found.clone(),
                not_found.clone(),
                Ok(()),
                forbidden.clone(),
                forbidden,
                Ok(()),
            ]
        );
        assert_eq!(
            [before_created, after_created, captured],
            [not_found, Ok(()), Ok(())]
        );
    }

    #[test]
    fn a_tree_declared_where_it_stands_is_read_before_any_lock_and_a_target_only_while_its_caller_reads_it()
     {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let board = registry.type_decl("board").unwrap().id();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let dead_at = EpochMs::new(5_000).unwrap();
        let johns_product = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let janes_product = ScopeHead::product(jane.clone(), ProductName::new("probe").unwrap());
        let tree = |id: &str, owner: &AccountId, governing: &ScopeHead| {
            let id = TreeId::new(id).unwrap();
            ScopeHead::tree(id, owner.clone(), governing.key().clone(), board).unwrap()
        };
        let johns_tree = tree("b_00000001", &john, &johns_product);
        let johns_dead_tree = tree("b_00000002", &john, &johns_product).killed(dead_at);
        let janes_private_tree = tree("b_00000003", &jane, &janes_product);
        let janes_open_tree = tree("b_00000004", &jane, &janes_product).with_open(true);
        let janes_dead_tree = tree("b_00000005", &jane, &janes_product).with_open(true);
        let janes_dead_tree = janes_dead_tree.killed(dead_at);
        let stored = [
            johns_tree,
            johns_dead_tree,
            janes_private_tree,
            janes_open_tree,
            janes_dead_tree,
        ];

        let capture = Json::parse(
            br#"{"scope": "self/probe", "cmd": {"name": "probe.capture", "args": {}}}"#,
        )
        .unwrap();
        let server_now = EpochMs::new(1_000_000).unwrap();
        let server = Origin::Server { request: None };
        let standing = [
            "b_00000001",
            "b_00000002",
            "b_00000003",
            "b_00000004",
            "b_00000005",
            "b_00000006",
        ];
        let answers = standing.map(|tree| {
            let tree = TreeId::new(tree).unwrap();
            let intent = shape::check(&registry, &john, &server, &capture, server_now).unwrap();
            let held = HeldScope::new(johns_product.clone(), LockMode::NoKeyUpdate, false);
            let working = Working::new(&john, intent, server_now).with_locked(vec![held]);
            let declared = Declared::default().with_standing_trees(BTreeSet::from([tree]));
            let declarations = Declarations::new(working.intent().scope(), &[declared], None);

            let read = declarations.trees_to_read(working.scopes());
            let found = stored.iter().filter(|head| read.contains(head.key())).cloned().collect();
            let working = working.with_seen(&read, found);
            let governing = declarations.governing_ids(&registry, working.scopes());
            let cleared = declarations.clear(&working);
            let settled = declarations.settled(working.scopes());

            let read: Vec<String> = read.iter().map(ScopeKey::to_string).collect();
            let governing: Vec<String> =
                governing.iter().map(|key| key.id().canonical().as_str().to_string()).collect();
            let cleared = cleared.map(|passes| pass_names(&passes));
            let settled: Vec<String> = settled.scopes().iter().map(ScopeKey::to_string).collect();
            (read, governing, cleared, settled)
        });

        let dropped = |tree: &str| {
            (
                vec![tree.to_string()],
                Vec::new(),
                Ok(Vec::new()),
                Vec::new(),
            )
        };
        assert_eq!(
            answers,
            [
                (
                    vec!["tree:b_00000001".to_string()],
                    Vec::new(),
                    Ok(vec!["tree:b_00000001 NoKeyUpdate".to_string()]),
                    vec!["tree:b_00000001".to_string()]
                ),
                dropped("tree:b_00000002"),
                dropped("tree:b_00000003"),
                (
                    vec!["tree:b_00000004".to_string()],
                    Vec::new(),
                    Err(Refusal::new(RefusalCode::Forbidden)),
                    vec!["tree:b_00000004".to_string()]
                ),
                dropped("tree:b_00000005"),
                (
                    vec!["tree:b_00000006".to_string()],
                    vec![r#""b_00000006""#.to_string()],
                    Ok(Vec::new()),
                    Vec::new()
                ),
            ]
        );
    }

    #[test]
    fn a_tree_declared_where_it_stands_and_a_target_are_judged_together_in_key_order() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let board = registry.type_decl("board").unwrap().id();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let johns_product = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let janes_product = ScopeHead::product(jane.clone(), ProductName::new("probe").unwrap());
        let janes_open_tree = TreeId::new("b_00000004").unwrap();
        let janes_open_tree =
            ScopeHead::tree(janes_open_tree, jane, janes_product.key().clone(), board);
        let janes_open_tree = janes_open_tree.unwrap().with_open(true);
        let johns_dead_tree = TreeId::new("b_00000007").unwrap();
        let johns_dead_tree = ScopeHead::tree(
            johns_dead_tree,
            john.clone(),
            johns_product.key().clone(),
            board,
        );
        let johns_dead_tree = johns_dead_tree.unwrap().killed(EpochMs::new(5_000).unwrap());

        let capture = Json::parse(
            br#"{"scope": "self/probe", "cmd": {"name": "probe.capture", "args": {}}}"#,
        )
        .unwrap();
        let server_now = EpochMs::new(1_000_000).unwrap();
        let server = Origin::Server { request: None };
        let intent = shape::check(&registry, &john, &server, &capture, server_now).unwrap();
        let held = HeldScope::new(johns_product, LockMode::NoKeyUpdate, false);
        let working = Working::new(&john, intent, server_now).with_locked(vec![held]);

        let declared = Declared::new(BTreeSet::from([johns_dead_tree.key().clone()]))
            .with_standing_trees(BTreeSet::from([TreeId::new("b_00000004").unwrap()]));
        let declarations = Declarations::new(working.intent().scope(), &[declared], None);
        let read = declarations.trees_to_read(working.scopes());
        let working = working.with_seen(&read, vec![janes_open_tree, johns_dead_tree]);
        let cleared = declarations.clear(&working);

        assert_eq!(cleared, Err(Refusal::new(RefusalCode::Forbidden)));
    }

    #[test]
    fn a_tree_declared_both_by_id_and_where_it_stands_is_a_target_so_absent_it_is_not_found() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let johns_product = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let absent_tree = TreeId::new("b_00000006").unwrap();

        let added = Json::parse(
            br#"{"scope": "self/probe", "d": [{"t": "card", "id": "card0001", "born": null,
                "life": ["alive", null], "f": {"title": ["Big task", null]}}]}"#,
        )
        .unwrap();
        let server_now = EpochMs::new(1_000_000).unwrap();
        let server = Origin::Server { request: None };
        let intent = shape::check(&registry, &john, &server, &added, server_now).unwrap();
        let held = HeldScope::new(johns_product, LockMode::NoKeyUpdate, false);
        let working = Working::new(&john, intent, server_now).with_locked(vec![held]);

        let declared = Declared::new(BTreeSet::from([ScopeKey::tree(&absent_tree)]))
            .with_standing_trees(BTreeSet::from([absent_tree]));
        let declarations = Declarations::new(working.intent().scope(), &[declared], None);

        let read = declarations.trees_to_read(working.scopes());
        let working = working.with_seen(&read, Vec::new());
        let governing = declarations.governing_ids(&registry, working.scopes());

        let targets = declarations.settled(working.scopes());
        let refused = targets.refuse_absent(&working);

        let governing: Vec<&str> =
            governing.iter().map(|key| key.id().canonical().as_str()).collect();
        let targets: Vec<&str> = targets.scopes().iter().map(ScopeKey::as_str).collect();
        assert_eq!(governing, [r#""b_00000006""#]);
        assert_eq!(targets, ["tree:b_00000006"]);
        assert_eq!(refused, Err(Refusal::new(RefusalCode::NotFound)));
    }

    #[test]
    fn a_target_is_locked_once_its_tree_is_read_and_an_absent_ones_governing_id_before_it_is_read_again()
     {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let board = registry.type_decl("board").unwrap().id();
        let john = AccountId::new("John Doe").unwrap();
        let origin = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let tree = |id: &str| {
            let id = TreeId::new(id).unwrap();
            ScopeHead::tree(id, john.clone(), origin.key().clone(), board).unwrap()
        };
        let [marked_tree, absent_tree, held_tree] =
            ["b_00000001", "b_00000002", "b_00000003"].map(tree);
        let overlay = ScopeHead::overlay(john.clone(), TreeId::new("b_00000001").unwrap());
        let declared = [&origin, &marked_tree, &overlay, &absent_tree, &held_tree];
        let declared = Declared::new(declared.map(|head| head.key().clone()).into());

        let capture = Json::parse(
            br#"{"scope": "self/probe", "cmd": {"name": "probe.capture", "args": {}}}"#,
        )
        .unwrap();
        let server_now = EpochMs::new(1_000_000).unwrap();
        let server = Origin::Server { request: None };
        let intent = shape::check(&registry, &john, &server, &capture, server_now).unwrap();
        let held =
            [origin, held_tree].map(|head| HeldScope::new(head, LockMode::NoKeyUpdate, false));
        let working = Working::new(&john, intent, server_now).with_locked(held.to_vec());
        let declarations = Declarations::new(working.intent().scope(), &[declared], None);

        let trees = declarations.trees_to_read(working.scopes());
        let working = working.with_seen(&trees, vec![marked_tree]);
        let governing = declarations.governing_ids(&registry, working.scopes());
        let cleared = declarations.clear(&working).unwrap();

        let governing: Vec<&str> =
            governing.iter().map(|key| key.id().canonical().as_str()).collect();
        assert_eq!(
            trees.iter().map(ScopeKey::as_str).collect::<Vec<_>>(),
            ["tree:b_00000001", "tree:b_00000002"]
        );
        assert_eq!(governing, [r#""b_00000002""#]);
        assert_eq!(
            pass_names(&cleared),
            [
                "tree:b_00000001 NoKeyUpdate",
                "tree:b_00000003 NoKeyUpdate",
                "acct:John Doe/overlay/b_00000001 NoKeyUpdate"
            ]
        );
    }

    #[test]
    fn an_inverse_locks_every_tree_first_each_in_its_strongest_use_and_only_the_evidence_its_caller_may_write()
     {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let board = registry.type_decl("board").unwrap().id();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let origin = ScopeHead::product(john.clone(), ProductName::new("probe").unwrap());
        let tree = |id: &str, owner: &AccountId| {
            let governing = ScopeHead::product(owner.clone(), ProductName::new("probe").unwrap());
            let id = TreeId::new(id).unwrap();
            ScopeHead::tree(id, owner.clone(), governing.key().clone(), board).unwrap()
        };
        let johns_target = tree("b_00000001", &john);
        let absent_target = tree("b_00000002", &john);
        let janes_private_target = tree("b_00000003", &jane);
        let johns_tree = tree("b_00000004", &john);
        let janes_open_tree = tree("b_00000005", &jane).with_open(true);
        let janes_private_tree = tree("b_00000006", &jane);
        let johns_unnamed_tree = tree("b_00000007", &john);
        let johns_unnamed_target = tree("b_00000008", &john);

        let unbranch = Json::parse(
            br#"{"scope": "self/probe", "cmd": {"name": "probe.unbranch", "args": {
                "input": {"parent": "b_00000001", "child": "b_00000002", "title": "Plan"},
                "evidence": {"expectedEpoch": "ep-1",
                "ownedFields": [
                    {"target": {"scope": "tree/b_00000004", "t": "meta", "id": "meta", "slot": {"kind": "field", "name": "title"}},
                     "version": {"kind": "stamp", "stamp": "1000:0:srv"}},
                    {"target": {"scope": "self/probe", "t": "card", "id": "card0001", "slot": {"kind": "field", "name": "title"}},
                     "version": {"kind": "stamp", "stamp": "1000:0:srv"}}],
                "unchangedCreatedRecords": [],
                "unchangedCreatedScopes": [{"scope": "tree/b_00000001", "seq": 1}, {"scope": "tree/b_00000005", "seq": 1},
                    {"scope": "tree/b_00000006", "seq": 1}, {"scope": "tree/b_00000007", "seq": 1},
                    {"scope": "self/overlay/b_00000004", "seq": 1}, {"scope": "self/overlay/b_00000005", "seq": 1},
                    {"scope": "self/overlay/b_00000006", "seq": 1}, {"scope": "self/overlay/b_00000007", "seq": 1},
                    {"scope": "self/overlay/b_00000008", "seq": 1}]}}}}"#,
        )
        .unwrap();
        let server_now = EpochMs::new(1_000_000).unwrap();
        let server = Origin::Server { request: None };
        let intent = shape::check(&registry, &john, &server, &unbranch, server_now).unwrap();
        let declared = Declared::new(BTreeSet::from([
            johns_target.key().clone(),
            absent_target.key().clone(),
            janes_private_target.key().clone(),
            johns_unnamed_target.key().clone(),
            ScopeKey::parse("acct:John Doe/overlay/b_00000005").unwrap(),
            ScopeKey::parse("acct:John Doe/overlay/b_00000008").unwrap(),
        ]));
        let declarations = Declarations::new(intent.scope(), &[declared], intent.evidence());

        let working = Working::new(&john, intent, server_now)
            .with_locked(vec![HeldScope::new(origin, LockMode::NoKeyUpdate, false)])
            .with_seen(&[], vec![janes_open_tree.clone()]);
        let trees = declarations.trees_to_read(working.scopes());
        let seen = vec![
            johns_target,
            janes_private_target,
            johns_tree,
            janes_open_tree,
            janes_private_tree,
            johns_unnamed_tree,
            johns_unnamed_target,
        ];
        let working = working.with_seen(&trees, seen);
        let governing = declarations.governing_ids(&registry, working.scopes());
        let cleared = declarations.clear(&working).unwrap();

        let governing: Vec<&str> =
            governing.iter().map(|key| key.id().canonical().as_str()).collect();
        assert_eq!(
            trees.iter().map(ScopeKey::as_str).collect::<Vec<_>>(),
            [
                "tree:b_00000001",
                "tree:b_00000002",
                "tree:b_00000003",
                "tree:b_00000004",
                "tree:b_00000005",
                "tree:b_00000006",
                "tree:b_00000007",
                "tree:b_00000008"
            ]
        );
        assert_eq!(governing, [r#""b_00000002""#]);
        assert_eq!(
            pass_names(&cleared),
            [
                "tree:b_00000001 Update",
                "tree:b_00000004 Share",
                "tree:b_00000005 KeyShare",
                "tree:b_00000007 Update",
                "tree:b_00000008 NoKeyUpdate",
                "acct:John Doe/overlay/b_00000001 Share",
                "acct:John Doe/overlay/b_00000004 Share",
                "acct:John Doe/overlay/b_00000005 NoKeyUpdate",
                "acct:John Doe/overlay/b_00000007 Share",
                "acct:John Doe/overlay/b_00000008 NoKeyUpdate"
            ]
        );
    }
}
