use std::collections::BTreeSet;
use std::future::Future;
use std::slice;
use std::sync::Arc;

use domain::branches::Branches;
use domain::ids::TreeId;
use domain::records::{Parent, Tree};
use domain::roadmap::Roadmap;
use domain::rules::roadmap_death::RoadmapDeath;
use sync_core::id::{AccountId, RecordId, ScopeKey};
use sync_core::row::Row;
use sync_server::access::Reader;
use sync_server::errors::{RuleError, StoreFault};
use sync_server::ports::store::{
    RowAddress, RowRepository, ScopeRepository, ScopeState, WriteTransaction,
};

use crate::codec::{RecordCodec, RoadmapType};

// What discovery reads before any lock: of the caller's own scopes, his account's tree records, his overlays' pointers
// and his trees' steps, each written only under his gate, which the admission holds, so what it reads stands until the
// admission commits; and whether the trees an intent names stand, which the engine judges again as it locks them.
pub trait OwnerReads<T>: Send + Sync {
    fn find_alive_rows(
        &self,
        storage: &mut T,
        owner: &AccountId,
        scope: &ScopeKey,
    ) -> impl Future<Output = Result<Vec<Row>, StoreFault>> + Send;

    // The rows at these addresses of the owner's scopes, alive or dead; a spent one is none.
    fn find_rows(
        &self,
        storage: &mut T,
        owner: &AccountId,
        addresses: &[RowAddress],
    ) -> impl Future<Output = Result<Vec<Row>, StoreFault>> + Send;

    // Those of these scopes that stand alive, whoever owns them.
    fn find_alive_scopes(
        &self,
        storage: &mut T,
        scopes: &[ScopeKey],
    ) -> impl Future<Output = Result<Vec<ScopeKey>, StoreFault>> + Send;
}

// The owner's scopes read through the store itself, one statement a scope: what serves until roadmap's own tables
// index pointers by the tree they open.
pub struct StoredOwnerReads;

impl<T: WriteTransaction> OwnerReads<T> for StoredOwnerReads {
    async fn find_alive_rows(
        &self,
        storage: &mut T,
        owner: &AccountId,
        scope: &ScopeKey,
    ) -> Result<Vec<Row>, StoreFault> {
        let found = storage.rows().find_alive(scope).await?;
        let stored = found.read_by(Reader::new(Some(owner)));

        let mut rows = Vec::new();
        for row in &stored {
            if let Some(row) = row.row()? {
                rows.push(row);
            }
        }
        Ok(rows)
    }

    async fn find_rows(
        &self,
        storage: &mut T,
        owner: &AccountId,
        addresses: &[RowAddress],
    ) -> Result<Vec<Row>, StoreFault> {
        let found = storage.rows().find(addresses).await?;
        let stored = found.read_by(Reader::new(Some(owner)));

        let mut rows = Vec::new();
        for row in &stored {
            if let Some(row) = row.row()? {
                rows.push(row);
            }
        }
        Ok(rows)
    }

    async fn find_alive_scopes(
        &self,
        storage: &mut T,
        scopes: &[ScopeKey],
    ) -> Result<Vec<ScopeKey>, StoreFault> {
        let heads = storage.scopes().find(scopes).await?;
        let alive = heads.into_iter().filter(|head| match head.state() {
            ScopeState::Alive => true,
            ScopeState::Dead { .. } | ScopeState::Purged { .. } => false,
        });
        Ok(alive.map(|head| head.key().clone()).collect())
    }
}

// The scopes an intent's consequences reach, as the corpus README's discovery names them.
pub struct Discovery<O> {
    codec: Arc<RecordCodec>,
    reads: O,
}

impl<O> Discovery<O> {
    pub fn new(codec: Arc<RecordCodec>, reads: O) -> Self {
        Self { codec, reads }
    }

    // The account's alive tree rows as stored, whatever the intent is about to write.
    pub async fn find_tree_rows<T>(
        &self,
        storage: &mut T,
        owner: &AccountId,
    ) -> Result<Vec<Row>, RuleError>
    where
        O: OwnerReads<T>,
    {
        let account = self.codec.account_scope(owner);
        let rows = self.reads.find_alive_rows(storage, owner, &account).await?;

        let tree_type = self.codec.type_decl(RoadmapType::Tree).id();
        let trees = rows.into_iter().filter(|row| row.record().type_decl().id() == tree_type);
        Ok(trees.collect())
    }

    // The scopes of these trees that stand alive, whoever owns them, so access judges the caller there.
    pub async fn find_standing<T>(
        &self,
        storage: &mut T,
        trees: &[TreeId],
    ) -> Result<BTreeSet<ScopeKey>, RuleError>
    where
        O: OwnerReads<T>,
    {
        let scopes: Vec<ScopeKey> = trees.iter().map(|&tree| self.codec.tree_scope(tree)).collect();
        let standing = self.reads.find_alive_scopes(storage, &scopes).await?;
        Ok(standing.into_iter().collect())
    }

    // The account's alive tree records as stored, whatever the intent is about to write.
    pub async fn find_trees<T>(
        &self,
        storage: &mut T,
        owner: &AccountId,
    ) -> Result<Vec<Tree>, RuleError>
    where
        O: OwnerReads<T>,
    {
        let account = self.codec.account_scope(owner);
        let rows = self.find_tree_rows(storage, owner).await?;

        let mut trees = Vec::new();
        for row in &rows {
            let address = self.codec.address(&account, RoadmapType::Tree, row.id());
            trees.push(self.codec.tree(&address, row.record())?);
        }
        Ok(trees)
    }

    // A step of one of the owner's trees as stored, alive or dead, read before any lock reaches its tree.
    pub async fn find_step<T>(
        &self,
        storage: &mut T,
        owner: &AccountId,
        place: &Parent,
    ) -> Result<Vec<Row>, RuleError>
    where
        O: OwnerReads<T>,
    {
        let scope = self.codec.tree_scope(place.tree());
        let step = RecordId::named(place.step().as_str());
        let address = self.codec.address(&scope, RoadmapType::Node, &step);
        Ok(self.reads.find_rows(storage, owner, slice::from_ref(&address)).await?)
    }

    // The scopes of the alive subtrees a step owns, and of those under them.
    pub fn branch(&self, branches: &Branches, place: &Parent) -> BTreeSet<ScopeKey> {
        let hanging = branches.hanging_from(place).into_iter();
        hanging.map(|tree| self.codec.tree_scope(tree)).collect()
    }

    // For the roadmaps an intent kills and the subtrees under them: the overlays and trees of the owner's steps
    // whose pointers open one of them, and the branches of those steps.
    pub async fn find_openers<T>(
        &self,
        storage: &mut T,
        owner: &AccountId,
        trees: &[Tree],
        dying: &[TreeId],
        uprooted: Option<&Parent>,
    ) -> Result<Vec<Parent>, RuleError>
    where
        O: OwnerReads<T>,
    {
        let branches = Branches::new(trees.iter().collect());
        let alive_dying: Vec<TreeId> = dying
            .iter()
            .copied()
            .filter(|&tree| branches.tree(tree).is_some_and(domain::records::Life::present))
            .collect();
        if alive_dying.is_empty() {
            return Ok(Vec::new());
        }

        let empty = RoadmapDeath::new(&branches, Vec::new());
        let ended = empty.ended(&alive_dying);

        let mut roadmaps = Vec::new();
        for tree in branches.trees() {
            if !domain::records::Life::present(tree) || ended.contains(&tree.id()) {
                continue;
            }
            let overlay = self.codec.overlay_scope(owner, tree.id());
            let rows = self.reads.find_alive_rows(storage, owner, &overlay).await?;
            let mut pointers = Vec::new();
            for row in &rows {
                if self.codec.roadmap_type(row.record().type_decl()) != RoadmapType::Pointer {
                    continue;
                }
                let address = self.codec.address(&overlay, RoadmapType::Pointer, row.id());
                let pointer = self.codec.pointer(&address, row.record())?;
                let opens_ended =
                    pointer.as_ref().is_some_and(|pointer| ended.contains(&pointer.opens()));
                if let Some(pointer) = pointer.filter(|_| opens_ended) {
                    pointers.push(pointer);
                }
            }
            if pointers.is_empty() {
                continue;
            }

            let scope = self.codec.tree_scope(tree.id());
            let rows = self.reads.find_alive_rows(storage, owner, &scope).await?;
            let mut steps = Vec::new();
            for row in &rows {
                if self.codec.roadmap_type(row.record().type_decl()) != RoadmapType::Node {
                    continue;
                }
                let address = self.codec.address(&scope, RoadmapType::Node, row.id());
                steps.push(self.codec.step(&address, row.record())?);
            }
            let roadmap = Roadmap::new(
                tree.id(),
                None,
                steps,
                Vec::new(),
                Vec::new(),
                Vec::new(),
                pointers,
            );
            let Ok(roadmap) = roadmap else {
                unreachable!("a scope holds each record once");
            };
            roadmaps.push(roadmap);
        }

        let death = RoadmapDeath::new(&branches, roadmaps.iter().collect());
        Ok(death.openers(&ended, uprooted))
    }

    // The scopes `find_openers` names: each opener's overlay and tree, and its step's branch.
    pub fn opener_scopes(
        &self,
        owner: &AccountId,
        trees: &[Tree],
        openers: &[Parent],
    ) -> BTreeSet<ScopeKey> {
        let branches = Branches::new(trees.iter().collect());
        let mut scopes = BTreeSet::new();
        for opener in openers {
            scopes.insert(self.codec.overlay_scope(owner, opener.tree()));
            scopes.insert(self.codec.tree_scope(opener.tree()));
            scopes.extend(self.branch(&branches, opener));
        }
        scopes
    }
}
