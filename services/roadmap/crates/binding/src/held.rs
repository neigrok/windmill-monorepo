use std::collections::BTreeMap;

use domain::coach::Coach;
use domain::ids::TreeId;
use domain::records::{Kind, Meta, Pointer, Step, Tree};
use domain::roadmap::Roadmap;
use domain::rules::consequences::Held;
use sync_core::id::{RecordKey, ScopeKey, ScopePlace};
use sync_core::row::Row;
use sync_server::ports::product::Change;
use sync_server::ports::store::RowAddress;

use crate::codec::{Borns, RecordCodec, RoadmapType};
use crate::errors::CodecError;

// The rows an admission read of the owner's scopes, as they stood before the intent and as it joined them.
#[derive(Default)]
pub struct HeldRows {
    stored: BTreeMap<RowAddress, Row>,
    joined: BTreeMap<RowAddress, Row>,
    borns: Borns,
}

impl HeldRows {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_stored(mut self, scope: &ScopeKey, rows: Vec<Row>) -> Self {
        for row in rows {
            let key = RecordKey::new(row.record().type_decl().id(), row.id().clone());
            let address = RowAddress::new(scope.clone(), key);
            self.borns.keep(scope, &row);
            self.joined.entry(address.clone()).or_insert_with(|| row.clone());
            self.stored.entry(address).or_insert(row);
        }
        self
    }

    // The joined changes of the scopes read: what stood before each, and what stands after.
    pub fn with_changes(mut self, changes: &[Change]) -> Self {
        for change in changes {
            let after = change.after();
            let key = RecordKey::new(after.record().type_decl().id(), after.id().clone());
            let address = RowAddress::new(change.scope().clone(), key);
            match change.before() {
                Some(before) => {
                    self.borns.keep(change.scope(), before);
                    self.stored.insert(address.clone(), before.clone());
                }
                None => {
                    self.stored.remove(&address);
                }
            }
            self.borns.keep(change.scope(), after);
            self.joined.insert(address, after.clone());
        }
        self
    }

    pub fn borns(&self) -> &Borns {
        &self.borns
    }

    pub fn stored(&self, codec: &RecordCodec) -> Result<Held, CodecError> {
        HeldRecords::new(codec, &self.stored, &self.stored).map(HeldRecords::into_held)
    }

    // A record that died keeps only its life; the domain reads it as it stood before, dead.
    pub fn joined(&self, codec: &RecordCodec) -> Result<Held, CodecError> {
        HeldRecords::new(codec, &self.joined, &self.stored).map(HeldRecords::into_held)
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
            let lattices = match before.get(address) {
                Some(before) if dead => before.record().lattices(),
                Some(_) | None => row.record().lattices(),
            };
            let tree = match address.scope().place() {
                ScopePlace::Tree(_) | ScopePlace::Overlay { .. } => {
                    codec.place_tree(address.scope())
                }
                ScopePlace::Product { .. } => None,
            };
            let roadmap = tree.map(|tree| held.roadmaps.entry(tree).or_default());
            match (codec.roadmap_type(row.record().type_decl()), roadmap) {
                (RoadmapType::Tree, _) => {
                    held.trees.push(codec.tree(address, lattices)?.with_present(!dead))
                }
                (RoadmapType::CoachThread, _) => {
                    held.threads.push(codec.thread(address, lattices)?.with_present(!dead))
                }
                (RoadmapType::CoachMessage, _) => {
                    held.messages.push(codec.message(address, lattices)?.with_present(!dead));
                }
                (RoadmapType::CoachProposal, _) => {
                    held.proposals.push(codec.proposal(address, lattices)?.with_present(!dead));
                }
                (RoadmapType::CoachWriteFate, _) => {
                    held.write_fates.push(codec.write_fate(address, lattices)?.with_present(!dead));
                }
                (RoadmapType::Meta, Some(roadmap)) => {
                    roadmap.meta = Some(codec.meta(address, lattices)?);
                }
                (RoadmapType::Node, Some(roadmap)) => {
                    roadmap.steps.push(codec.step(address, lattices)?.with_present(!dead));
                }
                (RoadmapType::Kind, Some(roadmap)) => {
                    roadmap.kinds.push(codec.kind(address, lattices)?.with_present(!dead));
                }
                (RoadmapType::Pointer, Some(roadmap)) => {
                    let pointer = codec.pointer(address, lattices)?;
                    roadmap.pointers.extend(pointer.map(|pointer| pointer.with_present(!dead)));
                }
                (
                    RoadmapType::Meta
                    | RoadmapType::Node
                    | RoadmapType::Kind
                    | RoadmapType::Pointer,
                    None,
                )
                | (
                    RoadmapType::Folder
                    | RoadmapType::Edge
                    | RoadmapType::Progress
                    | RoadmapType::Subtask
                    | RoadmapType::StepLink
                    | RoadmapType::StepNote,
                    _,
                ) => {}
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
