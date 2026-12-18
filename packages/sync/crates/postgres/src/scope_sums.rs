use std::collections::BTreeMap;

use sync_core::declarations::registry::Registry;
use sync_core::digest::{Digest, RowHash};
use sync_core::id::TypeId;
use sync_core::record::Record;
use sync_core::stamp::ServerStamp;
use sync_server::ports::store::{ScopeHead, ScopeState};

use crate::errors::HeadDifference;

// What a scope's rows come to, of all that its head keeps beside them. An import checks what it is told by
// it, an audit what is stored, and an exporter writes the head it tells.
pub struct ScopeSums<'r> {
    registry: &'r Registry,
    digest: Digest,
    alive: BTreeMap<TypeId, u64>,
    open: bool,
    latest_server_stamp: Option<ServerStamp>,
    has_unread: bool,
}

impl<'r> ScopeSums<'r> {
    pub fn new(registry: &'r Registry) -> Self {
        Self {
            registry,
            digest: Digest::ZERO,
            alive: BTreeMap::new(),
            open: false,
            latest_server_stamp: None,
            has_unread: false,
        }
    }

    // The next record, dead and spent ones too, and the hash its row is kept by, which a present one has.
    pub fn add(&mut self, record: &Record, hash: Option<RowHash>) {
        self.digest = self.digest.apply(None, hash);
        self.open = record.opens(self.registry).unwrap_or(self.open);
        self.latest_server_stamp = self.latest_server_stamp.max(record.latest_server_stamp());
        if record.is_alive() && record.type_decl().cap().is_some() {
            *self.alive.entry(record.type_decl().id()).or_default() += 1;
        }
    }

    // A row whose record cannot be read: it still has its hash, and what else it comes to is not known.
    pub fn add_unread(&mut self, hash: Option<RowHash>) {
        self.digest = self.digest.apply(None, hash);
        self.has_unread = true;
    }

    // The head with what its rows come to: their digest, the alive count of each capped type it holds rows of,
    // `open` and a clock at their latest server stamp.
    pub fn summed_head(&self, head: ScopeHead) -> ScopeHead {
        let mut summed = head.with_digest(self.digest).with_open(self.open);
        for type_decl in self.registry.types().iter().filter(|declared| declared.cap().is_some()) {
            let alive = self.alive.get(&type_decl.id()).copied().unwrap_or(0);
            if alive == 0 {
                continue;
            }
            summed = summed.with_counter(type_decl.id(), alive);
        }

        match &self.latest_server_stamp {
            Some(stamp) => summed.with_server_stamp(stamp),
            None => summed,
        }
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
        let clock_ms = self.latest_server_stamp.map_or(0, |stamp| stamp.stamp().ms());
        if head.clock_ms() < clock_ms {
            differences.push(HeadDifference::Clock {
                told: head.clock_ms(),
                stamp: clock_ms,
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
