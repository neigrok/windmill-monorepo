use std::collections::BTreeSet;

use sync_core::declarations::leaves::Role;
use sync_core::declarations::registry::Registry;
use sync_core::id::{ScopeRef, TreeId};
use sync_core::record::Born;
use sync_core::stamp::Stamp;

use crate::model::intent::RecordDelta;
use crate::model::outbox_entry::{EntryPart, OutboxEntry};
use crate::model::references::{RecordName, Reference};
use crate::store::key::Handle;
use crate::store::selection::KeySet;

// What becomes of the entries a silent fold starts from. Taken back, as an undo and a retire take them, each later entry loses its dependent part. Replaced, as a supersede replaces them, it loses with that part its guards on the records they and their dependents created: the replacement is numbered after that entry, so no stamp of such a record can stand when the entry arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold {
    TakenBack,
    Replaced,
}

// What later entries of a replica's queue are held to once entries of it go, as the law's dependents have it: each record those created, in the scope it lives in, each scope such a record governs, and each life they wrote. What is asked of the queue is made from the same names an entry is judged by.
#[derive(Clone, Debug)]
pub struct Dependents {
    handle: Handle,
    created: BTreeSet<(ScopeRef, RecordName)>,
    governed: BTreeSet<ScopeRef>,
    lives: BTreeSet<(ScopeRef, RecordName, bool, Stamp)>,
}

impl Dependents {
    pub fn new(handle: Handle) -> Self {
        Self {
            handle,
            created: BTreeSet::new(),
            governed: BTreeSet::new(),
            lives: BTreeSet::new(),
        }
    }

    // One delta of a scope that goes, written at `stamp`. A life stamped no earlier is one it wrote, which a later put of a keyed record may carry unchanged. A record made alive at its born is one it creates, and where its type governs a tree, that tree and the overlay of it go with the record.
    pub fn absorb(
        &mut self,
        registry: &Registry,
        scope: &ScopeRef,
        delta: &RecordDelta,
        stamp: Stamp,
    ) {
        let Some(life) = delta.life() else {
            return;
        };
        let name = delta.name();
        if life.stamp() >= stamp {
            let written = (scope.clone(), name.clone(), life.is_alive(), life.stamp());
            self.lives.insert(written);
        }

        let born_now = delta.born().map(Born::stamp) == Some(life.stamp());
        if !life.is_alive() || !born_now {
            return;
        }
        self.created.insert((scope.clone(), name.clone()));

        let governs =
            registry.type_decl(name.type_name()).is_some_and(|declared| declared.governs());
        let tree = name.id().text().and_then(|id| TreeId::new(&id).ok());
        if let (true, Some(tree)) = (governs, tree) {
            self.governed.extend([ScopeRef::Tree(tree.clone()), ScopeRef::Overlay(tree)]);
        }
    }

    // Everything an entry that goes wrote and predicted.
    pub fn absorb_entry(&mut self, registry: &Registry, entry: &OutboxEntry) {
        for (scope, delta) in entry.effects() {
            self.absorb(registry, scope, delta, entry.stamp());
        }
    }

    // The part of a later entry that goes with them, so that dependency passes on through the records that part creates.
    pub fn absorb_part(&mut self, registry: &Registry, entry: &OutboxEntry, part: &EntryPart) {
        let scope = entry.intent().scope();
        let written = entry.intent().written().iter().enumerate();
        for (_, delta) in written.filter(|(place, _)| part.deltas().contains(place)) {
            self.absorb(registry, scope, delta, entry.stamp());
        }

        if part.cmd() {
            for (scope, delta) in entry.predicted() {
                self.absorb(registry, scope, delta, entry.stamp());
            }
        }
    }

    // The part of an entry these reach as they stand. A delta is reached where its scope is governed by a record that goes, where it writes or refers to such a record, or where it carries a life one wrote. A command is reached where its scope is governed, where it refers to such a record, or where what it predicted is reached. A guard is reached only where what goes is replaced, and there where it guards a record that goes.
    pub fn reached(&self, entry: &OutboxEntry, fold: Fold) -> EntryPart {
        let created = |scope: &ScopeRef, name: &RecordName| {
            self.created.contains(&(scope.clone(), name.clone()))
        };
        let governed = |scope: &ScopeRef| self.governed.contains(scope);
        let names = |references: &[Reference]| {
            references.iter().any(|reference| match reference.role() {
                Role::Identity | Role::Ordinary => created(reference.scope(), reference.name()),
                Role::Creation => false,
            })
        };
        let carries = |scope: &ScopeRef, delta: &RecordDelta| {
            delta.life().is_some_and(|life| {
                let written = (
                    scope.clone(),
                    delta.name().clone(),
                    life.is_alive(),
                    life.stamp(),
                );
                self.lives.contains(&written)
            })
        };

        let scope = entry.intent().scope();
        let written = entry.intent().written().iter().enumerate();
        let deltas = written.filter(|(_, delta)| {
            governed(scope) || names(delta.touched()) || carries(scope, delta)
        });
        let deltas: BTreeSet<usize> = deltas.map(|(place, _)| place).collect();

        let scoped = entry.predictions().iter().any(|prediction| {
            let scope = prediction.scope();
            let mut predicted = prediction.deltas().iter();
            governed(scope)
                || predicted.any(|delta| names(delta.touched()) || carries(scope, delta))
        });
        let predicted = entry.predict().iter().any(|delta| carries(scope, delta));
        let cmd = entry
            .intent()
            .cmd()
            .is_some_and(|cmd| governed(scope) || names(cmd.touched()) || scoped || predicted);

        let guarded = entry.intent().guards().iter().enumerate();
        let guards = guarded.filter(|(_, guard)| match fold {
            Fold::TakenBack => false,
            Fold::Replaced => created(scope, guard.name()),
        });
        let guards: BTreeSet<usize> = guards.map(|(place, _)| place).collect();

        EntryPart::new(deltas, cmd, guards)
    }

    // The part of a later entry that depends on what goes. The rest of the entry may depend on that part in turn, where it refers to a record the part creates or carries a life it wrote, so the part grows until it stands.
    pub fn part(&self, registry: &Registry, entry: &OutboxEntry, fold: Fold) -> EntryPart {
        // Most entries depend on nothing that goes, and are judged without a copy of all of it.
        let mut part = self.reached(entry, fold);
        if part.is_none() {
            return part;
        }

        let mut within = self.clone();
        loop {
            within.absorb_part(registry, entry, &part);
            let grown = within.reached(entry, fold);
            if grown == part {
                return part;
            }

            part = grown;
        }
    }

    // Where a queue holds what may depend on what goes: the entries that touch a record created, those that draw a record whose life was written, and those that write a scope governed.
    pub fn ranges(&self) -> BTreeSet<KeySet> {
        let created = self.created.iter().flat_map(|(scope, name)| {
            KeySet::touching_in(&self.handle, name.type_name(), name.id(), scope)
        });
        let governed =
            self.governed.iter().map(|scope| KeySet::touching_scope(&self.handle, scope));
        let lives = self.lives.iter().map(|(scope, name, _, _)| {
            KeySet::drawing_in(&self.handle, name.type_name(), name.id(), scope)
        });

        created.chain(governed).chain(lives).collect()
    }
}
