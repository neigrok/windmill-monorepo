use std::collections::{BTreeMap, BTreeSet};

use crate::batch::Batch;
use crate::deeds::{ActivityRow, Deeds};
use crate::gallery::{Fork, ForkChange};
use crate::ids::{AccountId, GestureId, TreeId, TreeSeq};
use crate::records::{Edge, Kind, Meta, Step, Touched, Tree};
use crate::refresh::Staleness;
use crate::time::EpochMillis;

// The records of one tree scope a commit touched, and the seq it left the scope at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TouchedRoadmap {
    tree: TreeId,
    seq: TreeSeq,
    meta: Option<Touched<Meta>>,
    steps: Vec<Touched<Step>>,
    kinds: Vec<Touched<Kind>>,
    edges: Vec<Touched<Edge>>,
}

impl TouchedRoadmap {
    pub fn new(tree: TreeId, seq: TreeSeq) -> TouchedRoadmap {
        TouchedRoadmap {
            tree,
            seq,
            meta: None,
            steps: Vec::new(),
            kinds: Vec::new(),
            edges: Vec::new(),
        }
    }

    pub fn add_meta(&mut self, meta: Touched<Meta>) {
        self.meta = Some(meta);
    }

    pub fn add_step(&mut self, step: Touched<Step>) {
        self.steps.push(step);
    }

    pub fn add_kind(&mut self, kind: Touched<Kind>) {
        self.kinds.push(kind);
    }

    pub fn add_edge(&mut self, edge: Touched<Edge>) {
        self.edges.push(edge);
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn seq(&self) -> TreeSeq {
        self.seq
    }

    pub fn meta(&self) -> Option<&Touched<Meta>> {
        self.meta.as_ref()
    }

    pub fn deeds(&self) -> Deeds {
        Deeds::derived(self.meta.as_ref(), &self.steps, &self.kinds, &self.edges)
    }
}

// One admission as the product's tables read it: who wrote, in which gesture and when, the tree records it touched,
// the roadmaps it touched, and the trees of the overlays it wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    actor: AccountId,
    gesture: Option<GestureId>,
    at: EpochMillis,
    trees: Vec<Touched<Tree>>,
    roadmaps: BTreeMap<TreeId, TouchedRoadmap>,
    overlays: BTreeSet<TreeId>,
}

impl Commit {
    pub fn new(actor: AccountId, gesture: Option<GestureId>, at: EpochMillis) -> Commit {
        Commit {
            actor,
            gesture,
            at,
            trees: Vec::new(),
            roadmaps: BTreeMap::new(),
            overlays: BTreeSet::new(),
        }
    }

    pub fn add_tree(&mut self, tree: Touched<Tree>) {
        self.trees.push(tree);
    }

    // The roadmap's records the commit touched, left at the latest seq any of them was written at.
    pub fn roadmap(&mut self, tree: TreeId, seq: TreeSeq) -> &mut TouchedRoadmap {
        let roadmap = self.roadmaps.entry(tree).or_insert_with(|| TouchedRoadmap::new(tree, seq));
        roadmap.seq = roadmap.seq.max(seq);
        roadmap
    }

    pub fn add_overlay(&mut self, tree: TreeId) {
        self.overlays.insert(tree);
    }

    pub fn gesture(&self) -> Option<&GestureId> {
        self.gesture.as_ref()
    }

    pub fn roadmap_trees(&self) -> Vec<TreeId> {
        self.roadmaps.keys().copied().collect()
    }

    // A row for each roadmap whose records tell a deed, at the seq the commit left it at.
    pub fn activity(&self) -> Vec<ActivityRow> {
        self.roadmaps
            .values()
            .filter_map(|roadmap| {
                let deeds = roadmap.deeds();
                if deeds.is_empty() {
                    return None;
                }

                Some(ActivityRow::new(
                    roadmap.tree(),
                    roadmap.seq(),
                    self.gesture.clone(),
                    self.actor.clone(),
                    deeds,
                    self.at,
                ))
            })
            .collect()
    }

    pub fn fork_changes(&self) -> Vec<ForkChange> {
        let came = self.roadmaps.values().filter_map(|roadmap| {
            let meta = roadmap.meta()?;
            ForkChange::came(&self.actor, roadmap.tree(), meta)
        });
        let went = self.trees.iter().filter_map(ForkChange::went);

        came.chain(went).collect()
    }

    // The forks whose rows the commit deletes, which the store is asked for their sources.
    pub fn went(&self) -> Vec<TreeId> {
        self.fork_changes()
            .into_iter()
            .filter_map(|change| match change {
                ForkChange::Went { fork } => Some(fork),
                ForkChange::Came(_) => None,
            })
            .collect()
    }

    // The writes the commit makes of the product's tables, given the activity rows and the forks the store held of
    // its trees. A later intent of a gesture folds into its row, which moves to the later seq; a fork's source and
    // every tree the commit touched go stale.
    pub fn batch(&self, stored_activity: Vec<ActivityRow>, stored_forks: Vec<Fork>) -> Batch {
        let mut batch = Batch::new();

        let mut gesture_rows: BTreeMap<TreeId, ActivityRow> = stored_activity
            .into_iter()
            .filter(|row| self.gesture.is_some() && row.gesture() == self.gesture.as_ref())
            .map(|row| (row.tree(), row))
            .collect();
        for row in self.activity() {
            let Some(stored) = gesture_rows.remove(&row.tree()) else {
                batch.put_activity(row);
                continue;
            };
            batch.remove_activity(stored.tree(), stored.seq());
            let Ok(folded) = stored.fold(row) else {
                unreachable!(
                    "a stored row of the commit's gesture and tree folds the commit's row"
                );
            };
            batch.put_activity(folded);
        }

        let sources: BTreeMap<TreeId, TreeId> =
            stored_forks.iter().map(|fork| (fork.fork(), fork.source())).collect();
        for change in self.fork_changes() {
            match change {
                ForkChange::Came(fork) => {
                    batch.mark_stale(fork.source(), Staleness::Shown);
                    batch.put_fork(fork);
                }
                ForkChange::Went { fork } => {
                    if let Some(&source) = sources.get(&fork) {
                        batch.mark_stale(source, Staleness::Shown);
                    }
                    batch.remove_fork(fork);
                }
            }
        }

        let changed_tree_records = self.trees.iter().filter_map(|tree| {
            let record = tree.after().or(tree.before())?;
            Some(record.id())
        });
        let touched_tree_scopes = self.roadmaps.keys().copied();
        let written_overlays = self.overlays.iter().copied();
        for tree in changed_tree_records.chain(touched_tree_scopes).chain(written_overlays) {
            batch.mark_stale(tree, Staleness::Counted);
        }

        batch
    }
}

#[cfg(test)]
mod tests {
    use crate::ids::{FracKey, StepId};
    use crate::records::Hue;
    use crate::time::RecordStamp;

    use super::*;

    fn id(number: u64) -> TreeId {
        TreeId::new(&format!("t_{number:016x}")).unwrap()
    }

    fn step(id: &str) -> Step {
        Step::new(StepId::new(id).unwrap(), RecordStamp::Unstamped)
            .with_ord(FracKey::new("a0"))
            .with_label(id.to_owned())
            .with_color(Hue::Sky)
    }

    #[test]
    fn a_commit_folds_its_gesture_s_row_writes_its_forks_and_marks_every_tree_it_touched_stale() {
        let edited = id(1);
        let forked = id(2);
        let forked_from = id(3);
        let gone = id(4);
        let gone_from = id(5);
        let marked = id(6);
        let john = AccountId::new("John Doe");
        let drag = GestureId::new("drag-1");

        let mut commit = Commit::new(john.clone(), Some(drag.clone()), EpochMillis::new(2000));
        commit.roadmap(edited, TreeSeq::new(8)).add_step(Touched::new(
            Some(step("Big task")),
            Some(step("Big task").with_label("Bigger task".to_owned())),
        ));
        let fork_meta =
            Meta::new("Fork of big plan".to_owned()).with_forked_from(Some(forked_from));
        let copy = commit.roadmap(forked, TreeSeq::new(1));
        copy.add_meta(Touched::new(None, Some(fork_meta)));
        copy.add_step(Touched::new(None, Some(step("Small task"))));
        let alive = Tree::new(gone, None);
        commit.add_tree(Touched::new(
            Some(alive.clone()),
            Some(alive.with_present(false)),
        ));
        commit.add_overlay(marked);

        let added = Deeds::derived(
            None,
            &[Touched::new(None, Some(step("Big task")))],
            &[],
            &[],
        );
        let stored_row = ActivityRow::new(
            edited,
            TreeSeq::new(7),
            Some(drag.clone()),
            john.clone(),
            added,
            EpochMillis::new(1000),
        );
        let stored_fork = Fork::new(gone, gone_from, john.clone());

        let batch = commit.batch(vec![stored_row.clone()], vec![stored_fork]);

        let rows = commit.activity();
        let mut expected = Batch::new();
        expected.remove_activity(edited, TreeSeq::new(7));
        expected.put_activity(stored_row.fold(rows[0].clone()).unwrap());
        expected.put_activity(rows[1].clone());
        expected.put_fork(Fork::new(forked, forked_from, john));
        expected.remove_fork(gone);
        for tree in [forked_from, gone_from] {
            expected.mark_stale(tree, Staleness::Shown);
        }
        for tree in [edited, forked, gone, marked] {
            expected.mark_stale(tree, Staleness::Counted);
        }
        assert_eq!(commit.went(), [gone]);
        assert_eq!(
            rows.iter().map(|row| (row.tree(), row.seq())).collect::<Vec<_>>(),
            [(edited, TreeSeq::new(8)), (forked, TreeSeq::new(1))]
        );
        assert_eq!(batch, expected);
    }
}
