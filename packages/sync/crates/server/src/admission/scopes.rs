use std::collections::{BTreeMap, BTreeSet};

use sync_core::id::{AccountId, ScopeKey, ScopePlace, TreeId};

use crate::access::{Readable, Reader, Writable};
use crate::ports::product::HiddenOwners;
use crate::ports::store::{FoundRows, HeldScope, ScopeHead, ScopeLocks, ScopeState};
use crate::refusal::Refusal;

// What an admission knows of the scopes it asked for, as its caller may know it: all his access is judged by.
#[derive(Debug)]
pub struct KnownScopes {
    caller: AccountId,
    hidden: HiddenOwners,
    scopes: BTreeMap<ScopeKey, KnownScope>,
    created: BTreeSet<ScopeKey>,
}

// A guarded tree is seen and may change; an unreadable one is hidden, answering as absent for the whole admission.
#[derive(Debug)]
enum KnownScope {
    Absent,
    Hidden,
    Seen(ScopeHead),
    Held(ScopeHead),
}

impl KnownScopes {
    pub fn new(caller: &AccountId) -> Self {
        Self {
            caller: caller.clone(),
            hidden: HiddenOwners::default(),
            scopes: BTreeMap::new(),
            created: BTreeSet::new(),
        }
    }

    // Learned before the heads they own, which are judged as they are seen.
    pub fn with_hidden(self, hidden: HiddenOwners) -> Self {
        Self {
            hidden: self.hidden.with(hidden),
            ..self
        }
    }

    // The scopes a read asked for, and those it found.
    pub fn with_seen(mut self, asked: &[ScopeKey], seen: Vec<ScopeHead>) -> Self {
        for scope in asked {
            self.forget(scope);
        }
        for head in seen {
            self.learn(head, false);
        }
        self
    }

    // The heads a read of rows found beside them, of the scopes it only sees: a proof judges by them.
    pub fn with_found(self, found: &FoundRows) -> Self {
        let only_seen = found.heads().iter().filter(|(scope, _)| self.only_sees(scope));
        let (asked, heads): (Vec<ScopeKey>, Vec<Option<ScopeHead>>) =
            only_seen.map(|(scope, head)| (scope.clone(), head.clone())).unzip();
        let seen = heads.into_iter().flatten().collect();
        self.with_seen(&asked, seen)
    }

    // What a lock pass asks for is known by its locks alone: a scope seen before it and not found by it is absent.
    pub fn with_asked(mut self, locks: &ScopeLocks) -> Self {
        for scope in locks.locks().keys() {
            self.forget(scope);
        }
        self
    }

    // Scopes as their locks found them; those the pass inserted are created by this admission.
    pub fn with_held(mut self, held: Vec<HeldScope>) -> Self {
        for scope in held {
            if scope.inserted() {
                self.created.insert(scope.head().key().clone());
            }
            let holds_still = scope.mode().holds_still();
            self.learn(scope.into_head(), holds_still);
        }
        self
    }

    // Step 14: a governing create's tree.
    pub fn with_created(mut self, tree: ScopeHead) -> Self {
        self.created.insert(tree.key().clone());
        self.scopes.insert(tree.key().clone(), KnownScope::Held(tree));
        self
    }

    fn forget(&mut self, scope: &ScopeKey) {
        match self.scopes.get(scope) {
            Some(KnownScope::Hidden | KnownScope::Held(_)) => {}
            Some(KnownScope::Absent | KnownScope::Seen(_)) | None => {
                self.scopes.insert(scope.clone(), KnownScope::Absent);
            }
        }
    }

    // What a lock holds still stays held, however it is asked for after.
    fn learn(&mut self, head: ScopeHead, holds_still: bool) {
        let scope = head.key().clone();
        let is_held = holds_still || self.head(&scope).is_some();
        let hides = match scope.place() {
            ScopePlace::Tree(_) => self.hides(&scope) || self.reader().hides(&head),
            ScopePlace::Product { .. } | ScopePlace::Overlay { .. } => false,
        };
        let known = match (hides, is_held) {
            (true, _) => KnownScope::Hidden,
            (false, true) => KnownScope::Held(head),
            (false, false) => KnownScope::Seen(head),
        };
        self.scopes.insert(scope, known);
    }

    pub fn caller(&self) -> &AccountId {
        &self.caller
    }

    pub fn reader(&self) -> Reader<'_> {
        Reader::new(Some(&self.caller)).with_hidden(&self.hidden)
    }

    // Whether the admission asked for it: found, hidden or absent.
    pub fn knows(&self, scope: &ScopeKey) -> bool {
        self.scopes.contains_key(scope)
    }

    // A scope as its lock holds it still, or as it was last read where none does.
    pub fn known_head(&self, scope: &ScopeKey) -> Option<&ScopeHead> {
        match self.scopes.get(scope)? {
            KnownScope::Seen(head) | KnownScope::Held(head) => Some(head),
            KnownScope::Absent | KnownScope::Hidden => None,
        }
    }

    // A scope as its lock holds it still.
    pub fn head(&self, scope: &ScopeKey) -> Option<&ScopeHead> {
        match self.scopes.get(scope)? {
            KnownScope::Held(head) => Some(head),
            KnownScope::Absent | KnownScope::Hidden | KnownScope::Seen(_) => None,
        }
    }

    pub fn hides(&self, tree: &ScopeKey) -> bool {
        match self.scopes.get(tree) {
            Some(KnownScope::Hidden) => true,
            Some(KnownScope::Absent | KnownScope::Seen(_) | KnownScope::Held(_)) | None => false,
        }
    }

    pub fn created(&self) -> &BTreeSet<ScopeKey> {
        &self.created
    }

    // Whether its caller reads it, as it is known.
    pub fn reads(&self, scope: &ScopeKey) -> bool {
        self.known_head(scope).is_some_and(|head| self.reader().reads(head))
    }

    // Whether a lock holds it still and it is its caller's own, so he may lock its rows.
    pub fn holds_own(&self, scope: &ScopeKey) -> bool {
        self.head(scope).is_some_and(|head| self.reader().owns(head))
    }

    // Whether it was read and no lock holds it still, so its owner may have changed it since.
    pub fn only_sees(&self, scope: &ScopeKey) -> bool {
        match self.scopes.get(scope) {
            Some(KnownScope::Seen(_)) => true,
            Some(KnownScope::Absent | KnownScope::Hidden | KnownScope::Held(_)) | None => false,
        }
    }

    // Whether it was read and not found, and another may make it meanwhile.
    pub fn finds_absent(&self, scope: &ScopeKey) -> bool {
        match self.scopes.get(scope) {
            Some(KnownScope::Absent) => self.another_may_move(scope),
            Some(KnownScope::Hidden | KnownScope::Seen(_) | KnownScope::Held(_)) | None => false,
        }
    }

    // Whether no lock holds it and another may move it: only his lock moves his alive product, trees and their overlays.
    pub fn another_may_move(&self, scope: &ScopeKey) -> bool {
        let his = |owner: &AccountId| owner == &self.caller;
        let place = scope.place();
        match self.scopes.get(scope) {
            Some(KnownScope::Absent) => !place.account().is_some_and(his),
            Some(KnownScope::Seen(head)) => match head.state() {
                // The sweep purges a dead scope, his too, under no account's lock.
                ScopeState::Dead { .. } => true,
                ScopeState::Alive | ScopeState::Purged { .. } => match place {
                    ScopePlace::Product { .. } | ScopePlace::Tree(_) => !his(head.owner()),
                    // His overlay of a tree not known to be his dies with that tree, which its owner kills.
                    ScopePlace::Overlay { tree, .. } => {
                        let tree = self.known_head(&ScopeKey::tree(&tree));
                        !his(head.owner()) || !tree.is_some_and(|tree| his(tree.owner()))
                    }
                },
            },
            Some(KnownScope::Hidden | KnownScope::Held(_)) | None => false,
        }
    }

    pub fn readable(&self, tree: &TreeId) -> Option<Readable> {
        let tree = self.known_head(&ScopeKey::tree(tree))?;
        self.reader().readable(tree)
    }

    pub fn writable(&self, scope: &ScopeKey) -> Result<Writable, Refusal> {
        let place = scope.place();
        let tree = place.tree().and_then(|tree| self.known_head(&ScopeKey::tree(tree)));
        self.reader().writable(scope, tree)
    }
}

#[cfg(test)]
mod tests {
    use sync_core::clock::EpochMs;
    use sync_core::declarations::registry::Registry;
    use sync_core::id::ProductName;
    use sync_core::json::Json;

    use super::*;
    use crate::ports::store::LockMode;

    #[test]
    fn a_tree_once_hidden_from_its_caller_stays_hidden_and_one_a_lock_holds_still_stays_held() {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let janes_product = ScopeKey::parse("acct:Jane Doe/probe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();

        let tree = TreeId::new("b_00000001").unwrap();
        let governor = registry.governor().unwrap();
        let private = ScopeHead::tree(tree, jane, janes_product, governor).unwrap();
        let open = private.clone().with_open(true);
        let dead = open.clone().killed(EpochMs::new(5_000).unwrap());
        let asked = [private.key().clone()];

        let read =
            |scopes: KnownScopes, head: &ScopeHead| scopes.with_seen(&asked, vec![head.clone()]);
        let held = |scopes: KnownScopes, head: &ScopeHead| {
            scopes.with_held(vec![HeldScope::new(head.clone(), LockMode::Share, false)])
        };
        let guarded = |scopes: KnownScopes, head: &ScopeHead| {
            scopes.with_held(vec![HeldScope::new(
                head.clone(),
                LockMode::KeyShare,
                false,
            )])
        };
        let name = |scopes: KnownScopes| match scopes.scopes.get(&asked[0]) {
            Some(KnownScope::Absent) => "absent",
            Some(KnownScope::Hidden) => "hidden",
            Some(KnownScope::Seen(_)) => "seen",
            Some(KnownScope::Held(_)) => "held",
            None => "unknown",
        };
        let unknown = || KnownScopes::new(&john);

        assert_eq!(
            [
                name(unknown()),
                name(unknown().with_seen(&asked, Vec::new())),
                name(read(unknown(), &open)),
                name(read(unknown(), &open).with_seen(&asked, Vec::new())),
                name(guarded(read(unknown(), &open), &open)),
                name(held(guarded(unknown(), &open), &open)),
                name(guarded(held(unknown(), &open), &open)),
                name(read(held(unknown(), &open), &open)),
                name(read(unknown(), &private)),
                name(read(read(unknown(), &private), &open)),
                name(read(unknown(), &private).with_seen(&asked, Vec::new())),
                name(held(read(unknown(), &private), &open)),
                name(held(read(unknown(), &open), &private)),
                name(guarded(read(unknown(), &open), &private)),
                name(held(read(unknown(), &open), &dead)),
            ],
            [
                "unknown", "absent", "seen", "absent", "seen", "held", "held", "held", "hidden",
                "hidden", "hidden", "hidden", "hidden", "hidden", "hidden"
            ]
        );
    }

    #[test]
    fn another_may_move_hers_his_overlay_of_her_tree_an_absent_tree_and_a_dead_scope_but_none_alive_of_his_own()
     {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        let registry = Registry::load(&Json::parse(document).unwrap()).unwrap();
        let governor = registry.governor().unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let probe = ProductName::new("probe").unwrap();

        let johns_product = ScopeHead::product(john.clone(), probe.clone());
        let janes_product = ScopeHead::product(jane.clone(), probe);
        let his_tree = TreeId::new("b_00000001").unwrap();
        let her_tree = TreeId::new("b_00000002").unwrap();
        let his = ScopeHead::tree(
            his_tree.clone(),
            john.clone(),
            johns_product.key().clone(),
            governor,
        );
        let hers = ScopeHead::tree(
            her_tree.clone(),
            jane.clone(),
            janes_product.key().clone(),
            governor,
        );
        let his = his.unwrap().with_open(true);
        let hers = hers.unwrap().with_open(true);
        let his_overlay_of_his = ScopeHead::overlay(john.clone(), his_tree);
        let his_overlay_of_hers = ScopeHead::overlay(john.clone(), her_tree.clone());
        let her_overlay = ScopeHead::overlay(jane, her_tree);

        let seen = [
            &johns_product,
            &janes_product,
            &his,
            &hers,
            &his_overlay_of_his,
            &his_overlay_of_hers,
            &her_overlay,
        ];
        let asked: Vec<ScopeKey> = seen.iter().map(|head| head.key().clone()).collect();
        let found = KnownScopes::new(&john).with_seen(&asked, seen.map(ScopeHead::clone).to_vec());
        let absent = KnownScopes::new(&john).with_seen(&asked, Vec::new());
        let killed = seen.map(|head| head.clone().killed(EpochMs::new(5_000).unwrap()));
        let dead = KnownScopes::new(&john).with_seen(&asked, killed.to_vec());
        let at = EpochMs::new(9_000).unwrap();
        let purged = seen.map(|head| head.clone().with_state(ScopeState::Purged { at }));
        let purged = KnownScopes::new(&john).with_seen(&asked, purged.to_vec());
        let held = KnownScopes::new(&john).with_held(
            seen.iter()
                .map(|head| HeldScope::new((*head).clone(), LockMode::NoKeyUpdate, false))
                .collect(),
        );

        let moving = |scopes: &KnownScopes| {
            let moving = asked.iter().filter(|scope| scopes.another_may_move(scope));
            moving.map(ScopeKey::as_str).collect::<Vec<_>>()
        };

        assert_eq!(
            moving(&found),
            [
                "acct:Jane Doe/probe",
                "tree:b_00000002",
                "acct:John Doe/overlay/b_00000002",
                "acct:Jane Doe/overlay/b_00000002",
            ]
        );
        assert_eq!(
            moving(&absent),
            [
                "acct:Jane Doe/probe",
                "tree:b_00000001",
                "tree:b_00000002",
                "acct:Jane Doe/overlay/b_00000002",
            ]
        );
        assert_eq!(
            moving(&dead),
            [
                "acct:John Doe/probe",
                "acct:Jane Doe/probe",
                "tree:b_00000001",
                "acct:John Doe/overlay/b_00000001",
                "acct:John Doe/overlay/b_00000002",
                "acct:Jane Doe/overlay/b_00000002",
            ]
        );
        assert_eq!(
            moving(&purged),
            [
                "acct:Jane Doe/probe",
                "acct:John Doe/overlay/b_00000002",
                "acct:Jane Doe/overlay/b_00000002",
            ]
        );
        assert_eq!(moving(&held), Vec::<&str>::new());
    }
}
