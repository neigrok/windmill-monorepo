use std::sync::Arc;

use domain::ids::TreeId;
use domain::roadmap::Roadmap;
use domain::time::EpochMillis;
use sync_core::id::{AccountId, RecordKey, ScopeKey};
use sync_core::row::Row;
use sync_server::ports::store::{OwnedRows, ReadTransaction, RowAddress};

use crate::codec::{RecordCodec, RoadmapType};
use crate::errors::StoredAccountError;

// One roadmap's rows as a read found them: its own scope's of each type, and its owner's overlay's.
pub struct RoadmapRows<'a> {
    metas: &'a [Row],
    nodes: &'a [Row],
    edges: &'a [Row],
    kinds: &'a [Row],
    progress: &'a [Row],
    pointers: &'a [Row],
}

impl<'a> RoadmapRows<'a> {
    // The roadmap's rows among the owner's whole account, as `find_owned_rows` read them.
    pub fn owned(
        codec: &RecordCodec,
        owned: &'a OwnedRows,
        owner: &AccountId,
        tree: TreeId,
    ) -> RoadmapRows<'a> {
        let type_id = |roadmap_type: RoadmapType| codec.type_decl(roadmap_type).id();
        let scope = codec.tree_scope(tree);
        let overlay = codec.overlay_scope(owner, tree);

        RoadmapRows {
            metas: owned.rows(&scope, type_id(RoadmapType::Meta)),
            nodes: owned.rows(&scope, type_id(RoadmapType::Node)),
            edges: owned.rows(&scope, type_id(RoadmapType::Edge)),
            kinds: owned.rows(&scope, type_id(RoadmapType::Kind)),
            progress: owned.rows(&overlay, type_id(RoadmapType::Progress)),
            pointers: owned.rows(&overlay, type_id(RoadmapType::Pointer)),
        }
    }
}

// One roadmap of its owner's, decoded from its rows, with when the store last wrote its scope and his marks on it.
pub struct StoredRoadmap {
    roadmap: Roadmap,
    scope_edited_at: EpochMillis,
    marked_at: EpochMillis,
}

impl StoredRoadmap {
    pub fn new(
        codec: &RecordCodec,
        owner: &AccountId,
        tree: TreeId,
        rows: &RoadmapRows<'_>,
    ) -> Result<StoredRoadmap, StoredAccountError> {
        let scope = codec.tree_scope(tree);
        let overlay = codec.overlay_scope(owner, tree);
        let address = |scope: &ScopeKey, row: &Row| {
            let key = RecordKey::new(row.record().type_decl().id(), row.id().clone());
            RowAddress::new(scope.clone(), key)
        };
        let latest = |rows: &[&[Row]]| {
            let written = rows.iter().flat_map(|rows| rows.iter());
            EpochMillis::new(written.map(|row| row.ru().get()).max().unwrap_or_default())
        };

        let alive = |row: &&Row| row.record().is_alive();
        let mut meta = None;
        for row in rows.metas.iter().filter(alive) {
            meta = Some(codec.meta(&address(&scope, row), row.record())?);
        }
        let mut steps = Vec::new();
        for row in rows.nodes.iter().filter(alive) {
            steps.push(codec.step(&address(&scope, row), row.record())?);
        }
        let mut links = Vec::new();
        for row in rows.edges.iter().filter(alive) {
            links.push(codec.edge(&address(&scope, row), row.record())?);
        }
        let mut kinds = Vec::new();
        for row in rows.kinds.iter().filter(alive) {
            kinds.push(codec.kind(&address(&scope, row), row.record())?);
        }
        let mut marks = Vec::new();
        for row in rows.progress.iter().filter(alive) {
            let mark = codec.mark(&address(&overlay, row), row.record())?;
            marks.push(mark.with_recorded_at(EpochMillis::new(row.ru().get())));
        }
        let mut opened = Vec::new();
        for row in rows.pointers.iter().filter(alive) {
            opened.extend(codec.pointer(&address(&overlay, row), row.record())?);
        }

        Ok(StoredRoadmap {
            roadmap: Roadmap::new(tree, meta, steps, links, kinds, marks, opened)?,
            scope_edited_at: latest(&[rows.metas, rows.nodes, rows.edges, rows.kinds]),
            marked_at: latest(&[rows.progress]),
        })
    }

    // One roadmap read by its keys, its scope and its owner's overlay, in six statements whatever else he holds.
    pub async fn find<R: ReadTransaction>(
        codec: &Arc<RecordCodec>,
        read: &mut R,
        owner: &AccountId,
        tree: TreeId,
    ) -> Result<StoredRoadmap, StoredAccountError> {
        let type_id = |roadmap_type: RoadmapType| codec.type_decl(roadmap_type).id();
        let scope = codec.tree_scope(tree);
        let overlay = codec.overlay_scope(owner, tree);

        let metas = read.find_rows(&scope, type_id(RoadmapType::Meta)).await?;
        let nodes = read.find_rows(&scope, type_id(RoadmapType::Node)).await?;
        let edges = read.find_rows(&scope, type_id(RoadmapType::Edge)).await?;
        let kinds = read.find_rows(&scope, type_id(RoadmapType::Kind)).await?;
        let progress = read.find_rows(&overlay, type_id(RoadmapType::Progress)).await?;
        let pointers = read.find_rows(&overlay, type_id(RoadmapType::Pointer)).await?;

        let rows = RoadmapRows {
            metas: &metas,
            nodes: &nodes,
            edges: &edges,
            kinds: &kinds,
            progress: &progress,
            pointers: &pointers,
        };
        StoredRoadmap::new(codec, owner, tree, &rows)
    }

    pub fn roadmap(&self) -> &Roadmap {
        &self.roadmap
    }

    pub fn into_roadmap(self) -> Roadmap {
        self.roadmap
    }

    // The newest `ru` of the roadmap's own scope, dead rows included.
    pub fn scope_edited_at(&self) -> EpochMillis {
        self.scope_edited_at
    }

    // The newest `ru` of its owner's marks on it, a cleared one included.
    pub fn marked_at(&self) -> EpochMillis {
        self.marked_at
    }
}
