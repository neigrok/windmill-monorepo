use std::collections::BTreeMap;

use domain::closed_roadmaps::ClosedRoots;
use domain::coach::Coach;
use domain::ids::TreeId;
use domain::records::{Kind, Meta, Pointer, Step, Tree};
use domain::roadmap::Roadmap;
use domain::rules::consequences::Held;
use sync_core::id::ScopeKey;
use sync_core::row::Row;
use sync_server::ports::product::Change;
use sync_server::ports::store::{RowAddress, Stored};

use crate::codec::{RecordCodec, RoadmapType, StoredStamps};
use crate::errors::CodecError;

// The rows an admission read of the owner's scopes, as they stood before the intent and as it joined them, and which roots are closed.
#[derive(Default)]
pub struct HeldRows {
    stored: BTreeMap<RowAddress, Row>,
    joined: BTreeMap<RowAddress, Row>,
    stamps: StoredStamps,
    closed: ClosedRoots,
}

impl HeldRows {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_stored(self, scope: &ScopeKey, rows: Vec<Row>) -> Self {
        let addressed =
            rows.into_iter().map(|row| (RowAddress::new(scope.clone(), row.key()), row));
        self.with_addressed(addressed.collect())
    }

    // Rows each read with its address, as discovery and a parent's children answer them.
    pub fn with_addressed(mut self, rows: BTreeMap<RowAddress, Row>) -> Self {
        for (address, row) in rows {
            self.stamps.keep(address.scope(), &row);
            self.joined.entry(address.clone()).or_insert_with(|| row.clone());
            self.stored.entry(address).or_insert(row);
        }
        self
    }

    // Records read by id: a spent one ended before this intent and holds nothing the domain reads.
    pub fn with_found(self, scope: &ScopeKey, found: Vec<Stored>) -> Self {
        let mut rows = Vec::new();
        for stored in found {
            match stored {
                Stored::Row(row) => rows.push(row),
                Stored::Spent(_) => {}
            }
        }
        self.with_stored(scope, rows)
    }

    // The joined changes of the scopes read: what stood before each, and what stands after.
    pub fn with_changes(mut self, changes: &[Change]) -> Self {
        for change in changes {
            let after = change.after();
            let address = RowAddress::new(change.scope().clone(), after.key());
            match change.before() {
                Some(before) => {
                    self.stored.insert(address.clone(), before.clone());
                }
                None => {
                    self.stored.remove(&address);
                }
            }
            self.stamps.keep(change.scope(), after);
            self.joined.insert(address, after.clone());
        }
        self
    }

    // Which roots are closed, by the product's own table: no intent writes it, so it reads the same before and after.
    pub fn with_closed(self, closed: ClosedRoots) -> Self {
        Self { closed, ..self }
    }

    pub fn stamps(&self) -> &StoredStamps {
        &self.stamps
    }

    pub fn stored(&self, codec: &RecordCodec) -> Result<Held, CodecError> {
        let held = HeldRecords::new(codec, &self.stored, &self.stored)?.into_held();
        Ok(held.with_closed(self.closed.clone()))
    }

    // A record that died here is read as it stood before, dead: one that cannot revive kept only its life and born.
    pub fn joined(&self, codec: &RecordCodec) -> Result<Held, CodecError> {
        let held = HeldRecords::new(codec, &self.joined, &self.stored)?.into_held();
        Ok(held.with_closed(self.closed.clone()))
    }
}

// The domain's records of one moment, gathered by the scope each sits in.
#[derive(Default)]
struct HeldRecords {
    trees: Vec<Tree>,
    roadmaps: BTreeMap<TreeId, RoadmapRecords>,
    threads: Vec<domain::coach::CoachThread>,
    messages: Vec<domain::coach::CoachMessage>,
    proposals: Vec<domain::coach::CoachProposal>,
    write_fates: Vec<domain::coach::CoachWriteFate>,
}

#[derive(Default)]
struct RoadmapRecords {
    meta: Option<Meta>,
    steps: Vec<Step>,
    kinds: Vec<Kind>,
    pointers: Vec<Pointer>,
}

impl HeldRecords {
    fn new(
        codec: &RecordCodec,
        rows: &BTreeMap<RowAddress, Row>,
        before: &BTreeMap<RowAddress, Row>,
    ) -> Result<Self, CodecError> {
        let mut held = Self::default();
        for (address, row) in rows {
            let dead = !row.record().is_alive();
            let returns = row.record().type_decl().may_return();
            let died_here = before.get(address).filter(|before| before.record().is_alive());
            if dead && died_here.is_none() && !returns {
                continue;
            }

            let record = match (dead, died_here) {
                (true, Some(before)) => before.record(),
                (true, None) | (false, _) => row.record(),
            };

            match codec.roadmap_type(row.record().type_decl()) {
                RoadmapType::Tree => {
                    held.trees.push(codec.tree(address, record)?.with_present(!dead))
                }
                RoadmapType::CoachThread => {
                    held.threads.push(codec.thread(address, record)?.with_present(!dead))
                }
                RoadmapType::CoachMessage => {
                    held.messages.push(codec.message(address, record)?.with_present(!dead));
                }
                RoadmapType::CoachProposal => {
                    held.proposals.push(codec.proposal(address, record)?.with_present(!dead));
                }
                RoadmapType::CoachWriteFate => {
                    held.write_fates.push(codec.write_fate(address, record)?.with_present(!dead));
                }
                RoadmapType::Meta => {
                    let roadmap =
                        held.roadmaps.entry(codec.held_tree(address.scope())).or_default();
                    roadmap.meta = Some(codec.meta(address, record)?);
                }
                RoadmapType::Node => {
                    let roadmap =
                        held.roadmaps.entry(codec.held_tree(address.scope())).or_default();
                    roadmap.steps.push(codec.step(address, record)?.with_present(!dead));
                }
                RoadmapType::Kind => {
                    let roadmap =
                        held.roadmaps.entry(codec.held_tree(address.scope())).or_default();
                    roadmap.kinds.push(codec.kind(address, record)?.with_present(!dead));
                }
                RoadmapType::Pointer => {
                    let roadmap =
                        held.roadmaps.entry(codec.held_tree(address.scope())).or_default();
                    let pointer = codec.pointer(address, record)?;
                    roadmap.pointers.extend(pointer.map(|pointer| pointer.with_present(!dead)));
                }
                RoadmapType::Folder
                | RoadmapType::Edge
                | RoadmapType::Progress
                | RoadmapType::Subtask
                | RoadmapType::StepLink
                | RoadmapType::StepNote => {}
            }
        }
        Ok(held)
    }

    fn into_held(self) -> Held {
        let mut roadmaps = Vec::new();
        for (tree, records) in self.roadmaps {
            let roadmap = Roadmap::new(
                tree,
                records.meta,
                records.steps,
                Vec::new(),
                records.kinds,
                Vec::new(),
                records.pointers,
            );
            let Ok(roadmap) = roadmap else {
                unreachable!("a scope holds each record once");
            };
            roadmaps.push(roadmap);
        }

        let coach = Coach::new(
            self.threads,
            self.messages,
            self.proposals,
            self.write_fates,
        );
        let Ok(coach) = coach else {
            unreachable!("a scope holds each record once");
        };
        Held::new(self.trees, roadmaps, coach)
    }
}
