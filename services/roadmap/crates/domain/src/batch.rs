use std::collections::{BTreeMap, BTreeSet};

use crate::blocks::Block;
use crate::closed_roadmaps::ClosedRoadmap;
use crate::deeds::ActivityRow;
use crate::gallery::{Fork, Listing};
use crate::ids::{AccountId, TreeId, TreeSeq};
use crate::refresh::{ListingRefresh, Staleness};

// Every blind write one transaction makes of the read models' tables, keyed by row so a later write stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Batch {
    activity: BTreeMap<(TreeId, TreeSeq), Option<ActivityRow>>,
    forks: BTreeMap<TreeId, Option<Fork>>,
    listings: BTreeMap<TreeId, Option<Listing>>,
    blocks: Vec<Block>,
    unblocked: Vec<Block>,
    closed: Vec<ClosedRoadmap>,
    reopened: BTreeSet<TreeId>,
    stale: BTreeMap<TreeId, Staleness>,
    purged: BTreeSet<TreeId>,
    erased: BTreeSet<AccountId>,
}

impl Batch {
    pub fn new() -> Batch {
        Batch::default()
    }

    pub fn put_activity(&mut self, row: ActivityRow) {
        self.activity.insert((row.tree(), row.seq()), Some(row));
    }

    pub fn remove_activity(&mut self, tree: TreeId, seq: TreeSeq) {
        self.activity.insert((tree, seq), None);
    }

    pub fn put_fork(&mut self, fork: Fork) {
        self.forks.insert(fork.fork(), Some(fork));
    }

    pub fn remove_fork(&mut self, fork: TreeId) {
        self.forks.insert(fork, None);
    }

    pub fn put_listing(&mut self, listing: Listing) {
        self.listings.insert(listing.tree(), Some(listing));
    }

    pub fn remove_listing(&mut self, tree: TreeId) {
        self.listings.insert(tree, None);
    }

    pub fn put_block(&mut self, block: Block) {
        self.blocks.push(block);
    }

    pub fn remove_block(&mut self, block: Block) {
        self.unblocked.push(block);
    }

    pub fn close_roadmap(&mut self, closed: ClosedRoadmap) {
        self.closed.push(closed);
    }

    pub fn reopen_roadmap(&mut self, root: TreeId) {
        self.reopened.insert(root);
    }

    pub fn mark_stale(&mut self, tree: TreeId, staleness: Staleness) {
        let marked = self.stale.entry(tree).or_insert(staleness);
        *marked = staleness.max(*marked);
    }

    // Every row the tables keep of these trees, gone with their scopes.
    pub fn purge(&mut self, trees: &[TreeId]) {
        self.purged.extend(trees.iter().copied());
    }

    // What an erasure takes: the account's listings, closings and forks, and the blocks it holds and those on it.
    pub fn erase(&mut self, owner: AccountId, forks: &[Fork]) {
        for fork in forks {
            self.remove_fork(fork.fork());
            self.mark_stale(fork.source(), Staleness::Shown);
        }
        self.erased.insert(owner);
    }

    pub fn activity(&self) -> &BTreeMap<(TreeId, TreeSeq), Option<ActivityRow>> {
        &self.activity
    }

    pub fn forks(&self) -> &BTreeMap<TreeId, Option<Fork>> {
        &self.forks
    }

    pub fn listings(&self) -> &BTreeMap<TreeId, Option<Listing>> {
        &self.listings
    }

    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    pub fn unblocked(&self) -> &[Block] {
        &self.unblocked
    }

    pub fn closed(&self) -> &[ClosedRoadmap] {
        &self.closed
    }

    pub fn reopened(&self) -> &BTreeSet<TreeId> {
        &self.reopened
    }

    pub fn stale(&self) -> &BTreeMap<TreeId, Staleness> {
        &self.stale
    }

    pub fn purged(&self) -> &BTreeSet<TreeId> {
        &self.purged
    }

    pub fn erased(&self) -> &BTreeSet<AccountId> {
        &self.erased
    }
}

// A batch with the refreshes it saves or deletes at their loaded versions, refused whole when one has moved since.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VersionedBatch {
    refreshes: BTreeMap<TreeId, ListingRefresh>,
    forgotten: BTreeMap<TreeId, ListingRefresh>,
    batch: Batch,
}

impl VersionedBatch {
    pub fn new(batch: Batch) -> VersionedBatch {
        VersionedBatch {
            refreshes: BTreeMap::new(),
            forgotten: BTreeMap::new(),
            batch,
        }
    }

    pub fn save_refresh(&mut self, refresh: ListingRefresh) {
        self.refreshes.insert(refresh.tree(), refresh);
    }

    pub fn refreshes(&self) -> &BTreeMap<TreeId, ListingRefresh> {
        &self.refreshes
    }

    pub fn forget_refresh(&mut self, refresh: ListingRefresh) {
        self.forgotten.insert(refresh.tree(), refresh);
    }

    pub fn forgotten(&self) -> &BTreeMap<TreeId, ListingRefresh> {
        &self.forgotten
    }

    pub fn batch(&self) -> &Batch {
        &self.batch
    }
}
