use std::collections::{BTreeMap, BTreeSet};

use crate::agents::agent::Agent;
use crate::agents::assignments::Assignment;
use crate::deeds::ActivityRow;
use crate::gallery::{Fork, Listing};
use crate::ids::{AccountId, AgentId, TreeId, TreeSeq};
use crate::records::Parent;
use crate::refresh::{ListingRefresh, Staleness};

// Every blind write one transaction makes of the read models' tables, keyed by row so a later write stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Batch {
    activity: BTreeMap<(TreeId, TreeSeq), Option<ActivityRow>>,
    forks: BTreeMap<TreeId, Option<Fork>>,
    listings: BTreeMap<TreeId, Option<Listing>>,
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

    pub fn mark_stale(&mut self, tree: TreeId, staleness: Staleness) {
        let marked = self.stale.entry(tree).or_insert(staleness);
        *marked = staleness.max(*marked);
    }

    // Every row the tables keep of these trees, gone with their scopes.
    pub fn purge(&mut self, trees: &[TreeId]) {
        self.purged.extend(trees.iter().copied());
    }

    // What an erasure takes: the account's listings, agents, their steps, and forks, whose sources count one fewer.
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

// A batch with the rows it saves or deletes at their loaded versions, refused whole when one has moved since.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VersionedBatch {
    refreshes: BTreeMap<TreeId, ListingRefresh>,
    forgotten_refreshes: BTreeMap<TreeId, ListingRefresh>,
    agents: BTreeMap<(AccountId, AgentId), Agent>,
    forgotten_agents: BTreeMap<(AccountId, AgentId), Agent>,
    assignments: BTreeMap<Parent, Assignment>,
    forgotten_assignments: BTreeMap<Parent, Assignment>,
    batch: Batch,
}

impl VersionedBatch {
    pub fn new(batch: Batch) -> VersionedBatch {
        VersionedBatch {
            batch,
            ..VersionedBatch::default()
        }
    }

    pub fn save_refresh(&mut self, refresh: ListingRefresh) {
        self.refreshes.insert(refresh.tree(), refresh);
    }

    pub fn refreshes(&self) -> &BTreeMap<TreeId, ListingRefresh> {
        &self.refreshes
    }

    pub fn forget_refresh(&mut self, refresh: ListingRefresh) {
        self.forgotten_refreshes.insert(refresh.tree(), refresh);
    }

    pub fn forgotten_refreshes(&self) -> &BTreeMap<TreeId, ListingRefresh> {
        &self.forgotten_refreshes
    }

    pub fn save_agent(&mut self, agent: Agent) {
        self.agents.insert((agent.owner().clone(), agent.id().clone()), agent);
    }

    pub fn agents(&self) -> &BTreeMap<(AccountId, AgentId), Agent> {
        &self.agents
    }

    pub fn forget_agent(&mut self, agent: Agent) {
        self.forgotten_agents.insert((agent.owner().clone(), agent.id().clone()), agent);
    }

    pub fn forgotten_agents(&self) -> &BTreeMap<(AccountId, AgentId), Agent> {
        &self.forgotten_agents
    }

    // One forgotten and one saved of the same step hand it from an agent to another.
    pub fn save_assignment(&mut self, assignment: Assignment) {
        self.assignments.insert(assignment.place().clone(), assignment);
    }

    pub fn assignments(&self) -> &BTreeMap<Parent, Assignment> {
        &self.assignments
    }

    pub fn forget_assignment(&mut self, assignment: Assignment) {
        self.forgotten_assignments.insert(assignment.place().clone(), assignment);
    }

    pub fn forgotten_assignments(&self) -> &BTreeMap<Parent, Assignment> {
        &self.forgotten_assignments
    }

    pub fn batch(&self) -> &Batch {
        &self.batch
    }
}
