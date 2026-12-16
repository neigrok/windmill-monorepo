use std::collections::BTreeMap;

use sync_core::declarations::registry::Registry;
use sync_core::digest::{Digest, RowHash};
use sync_core::id::TypeId;
use sync_core::record::Record;
use sync_server::ports::store::{ScopeHead, ScopeState};

use crate::errors::HeadDifference;

// What a scope's rows come to, of all that its head keeps beside them. An import checks what it is told by
// it, and an audit what is stored.
pub struct ScopeSums<'r> {
    registry: &'r Registry,
    digest: Digest,
    alive: BTreeMap<TypeId, u64>,
    open: bool,
    clock_ms: u64,
    has_unread: bool,
}

impl<'r> ScopeSums<'r> {
    pub fn new(registry: &'r Registry) -> Self {
        Self {
            registry,
            digest: Digest::ZERO,
            alive: BTreeMap::new(),
            open: false,
            clock_ms: 0,
            has_unread: false,
        }
    }

    // The next record, dead and spent ones too, and the hash its row is kept by, which a present one has.
    pub fn add(&mut self, record: &Record, hash: Option<RowHash>) {
        self.digest = self.digest.apply(None, hash);
        self.open = record.opens(self.registry).unwrap_or(self.open);
        if let Some(stamp) = record.latest_server_stamp() {
            self.clock_ms = self.clock_ms.max(stamp.stamp().ms());
        }
        if record.is_alive() && record.type_decl().cap().is_some() {
            *self.alive.entry(record.type_decl().id()).or_default() += 1;
        }
    }

    // A row whose record cannot be read: it still has its hash, and what else it comes to is not known.
    pub fn add_unread(&mut self, hash: Option<RowHash>) {
        self.digest = self.digest.apply(None, hash);
        self.has_unread = true;
    }

    // Where the head says otherwise: of its digest alone, where a row could not be read.
    pub fn find_differences(&self, head: &ScopeHead) -> Vec<HeadDifference> {
        let mut differences = Vec::new();
        if head.digest() != self.digest {
            differences.push(HeadDifference::Digest {
                told: head.digest(),
                summed: self.digest,
            });
        }
        if self.has_unread {
            return differences;
        }

        for type_decl in self.registry.types().iter().filter(|declared| declared.cap().is_some()) {
            let told = head.counter(type_decl.id());
            let alive = self.alive.get(&type_decl.id()).copied().unwrap_or(0);
            if told != alive {
                differences.push(HeadDifference::Counter {
                    type_name: type_decl.name().into(),
                    told,
                    alive,
                });
            }
        }
        if head.clock_ms() < self.clock_ms {
            differences.push(HeadDifference::Clock {
                told: head.clock_ms(),
                stamp: self.clock_ms,
            });
        }
        // A purged scope has lost the field that opened it, and keeps what it said.
        let keeps_opener = match head.state() {
            ScopeState::Alive | ScopeState::Dead { .. } => true,
            ScopeState::Purged { .. } => false,
        };
        if keeps_opener && head.open() != self.open {
            differences.push(HeadDifference::Open { told: head.open() });
        }
        differences
    }
}
