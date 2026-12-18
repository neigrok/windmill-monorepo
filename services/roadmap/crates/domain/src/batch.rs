use std::collections::{BTreeMap, BTreeSet};

use crate::deeds::ActivityRow;
use crate::gallery::{Fork, Listing};
use crate::ids::{AccountId, TreeId, TreeSeq};
use crate::refresh::{ListingRefresh, Staleness};

// Everything one transaction writes of the product's own tables, keyed as each table is, so a later write of a key
// stands and two batches merge. A refresh is saved at the version it was loaded at, and its write is refused where
// the store holds another; every other write is blind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Batch {
    activity: BTreeMap<(TreeId, TreeSeq), Option<ActivityRow>>,
    forks: BTreeMap<TreeId, Option<Fork>>,
    listings: BTreeMap<TreeId, Option<Listing>>,
    refreshes: BTreeMap<TreeId, ListingRefresh>,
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

    pub fn save_refresh(&mut self, refresh: ListingRefresh) {
        self.refreshes.insert(refresh.tree(), refresh);
    }

    pub fn mark_stale(&mut self, tree: TreeId, staleness: Staleness) {
        let marked = self.stale.entry(tree).or_insert(staleness);
        *marked = staleness.max(*marked);
    }

    // Every row the tables keep of these trees, gone with their scopes.
    pub fn purge(&mut self, trees: &[TreeId]) {
        self.purged.extend(trees.iter().copied());
    }

    // Every row the tables keep by this account alone: its listings and its forks.
    pub fn erase(&mut self, owner: AccountId) {
        self.erased.insert(owner);
    }

    pub fn merge(mut self, later: Batch) -> Batch {
        self.activity.extend(later.activity);
        self.forks.extend(later.forks);
        self.listings.extend(later.listings);
        self.refreshes.extend(later.refreshes);
        for (tree, staleness) in later.stale {
            self.mark_stale(tree, staleness);
        }
        self.purged.extend(later.purged);
        self.erased.extend(later.erased);

        self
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

    pub fn refreshes(&self) -> &BTreeMap<TreeId, ListingRefresh> {
        &self.refreshes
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
