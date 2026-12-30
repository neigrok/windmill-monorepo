use std::collections::{BTreeMap, BTreeSet};

use crate::batch::Batch;
use crate::deeds::{ActivityRow, Deeds};
use crate::gallery::{Fork, ForkChange};
use crate::ids::{AccountId, GestureId, TreeId, TreeSeq};
use crate::records::{Edge, Kind, Meta, Step, Touched, Tree};
use crate::refresh::Staleness;
use crate::time::EpochMillis;
use crate::values::AgentName;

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
    pub fn new(
        tree: TreeId,
        seq: TreeSeq,
        meta: Option<Touched<Meta>>,
        steps: Vec<Touched<Step>>,
        kinds: Vec<Touched<Kind>>,
        edges: Vec<Touched<Edge>>,
    ) -> TouchedRoadmap {
        TouchedRoadmap {
            tree,
            seq,
            meta,
            steps,
            kinds,
            edges,
        }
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

// One admission as the product's tables read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    actor: AccountId,
    agent: Option<AgentName>,
    gesture: Option<GestureId>,
    at: EpochMillis,
    trees: Vec<Touched<Tree>>,
    roadmaps: BTreeMap<TreeId, TouchedRoadmap>,
    overlays: BTreeSet<TreeId>,
}

impl Commit {
    pub fn new(
        actor: AccountId,
        gesture: Option<GestureId>,
        at: EpochMillis,
        trees: Vec<Touched<Tree>>,
        roadmaps: Vec<TouchedRoadmap>,
        overlays: BTreeSet<TreeId>,
    ) -> Commit {
        let roadmaps = roadmaps.into_iter().map(|roadmap| (roadmap.tree(), roadmap)).collect();

        Commit {
            actor,
            agent: None,
            gesture,
            at,
            trees,
            roadmaps,
            overlays,
        }
    }

    pub fn with_agent(self, agent: Option<AgentName>) -> Commit {
        Commit { agent, ..self }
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

                let row = ActivityRow::new(
                    roadmap.tree(),
                    roadmap.seq(),
                    self.gesture.clone(),
                    self.actor.clone(),
                    deeds,
                    self.at,
                );
                Some(row.with_agent(self.agent.clone()))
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

    // The commit's writes: a gesture's row folded to the later seq, forks put or deleted, every tree it touched stale.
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
            // A gesture has one row in a tree, so what another hand did under the same id stands in a row without it.
            if stored.agent() != row.agent() {
                batch.put_activity(row.without_gesture());
                continue;
            }

            batch.remove_activity(stored.tree(), stored.seq());
            let Ok(folded) = stored.fold(row) else {
                unreachable!(
                    "a stored row of the commit's gesture, tree and agent folds the commit's row"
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
    use crate::deeds::Deed;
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
    fn what_another_hand_did_under_a_stored_gesture_stands_in_a_row_of_its_own() {
        let tree = id(1);
        let john = AccountId::new("John Doe");
        let laptop = Some(AgentName::new("Big laptop"));
        let phone = Some(AgentName::new("Small phone"));
        let row = |seq: u64, gesture: Option<GestureId>, agent: &Option<AgentName>| {
            let added = Deed::StepAdded {
                step: StepId::new("Big task").unwrap(),
                label: "Big task".to_owned(),
            };
            let deeds = Deeds::new(vec![added]);
            ActivityRow::new(
                tree,
                TreeSeq::new(seq),
                gesture,
                john.clone(),
                deeds,
                EpochMillis::new(1000),
            )
            .with_agent(agent.clone())
        };
        let request = Some(GestureId::new("request-1"));

        let hands = [(&laptop, &phone), (&laptop, &None), (&None, &laptop)];
        let batches = hands.map(|(earlier, later)| {
            let added = Touched::new(None, Some(step("Big task")));
            let roadmap =
                TouchedRoadmap::new(tree, TreeSeq::new(8), None, vec![added], vec![], vec![]);
            let commit = Commit::new(
                john.clone(),
                request.clone(),
                EpochMillis::new(1000),
                vec![],
                vec![roadmap],
                BTreeSet::new(),
            )
            .with_agent(later.clone());
            commit.batch(vec![row(7, request.clone(), earlier)], vec![])
        });

        let expected = hands.map(|(_, later)| {
            let mut batch = Batch::new();
            batch.put_activity(row(8, None, later));
            batch.mark_stale(tree, Staleness::Counted);
            batch
        });
        assert_eq!(batches, expected);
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
        let big_task = StepId::new("Big task").unwrap();

        let renamed = Touched::new(
            Some(step("Big task")),
            Some(step("Big task").with_label("Bigger task".to_owned())),
        );
        let edited_roadmap =
            TouchedRoadmap::new(edited, TreeSeq::new(8), None, vec![renamed], vec![], vec![]);

        let fork_meta =
            Meta::new("Fork of big plan".to_owned()).with_forked_from(Some(forked_from));
        let copied_step = Touched::new(None, Some(step("Small task")));
        let copy = TouchedRoadmap::new(
            forked,
            TreeSeq::new(1),
            Some(Touched::new(None, Some(fork_meta))),
            vec![copied_step],
            vec![],
            vec![],
        );

        let alive = Tree::new(gone, None);
        let death = Touched::new(Some(alive.clone()), Some(alive.with_present(false)));

        let commit = Commit::new(
            john.clone(),
            Some(drag.clone()),
            EpochMillis::new(2000),
            vec![death],
            vec![edited_roadmap, copy],
            BTreeSet::from([marked]),
        )
        .with_agent(Some(AgentName::new("Big laptop")));

        let added = Deed::StepAdded {
            step: big_task.clone(),
            label: "Big task".to_owned(),
        };
        let stored_row = ActivityRow::new(
            edited,
            TreeSeq::new(7),
            Some(drag.clone()),
            john.clone(),
            Deeds::new(vec![added.clone()]),
            EpochMillis::new(1000),
        )
        .with_agent(Some(AgentName::new("Big laptop")));
        let stored_fork = Fork::new(gone, gone_from, john.clone());

        let batch = commit.batch(vec![stored_row], vec![stored_fork]);

        let renamed_deed = Deed::StepRenamed {
            step: big_task,
            label: "Bigger task".to_owned(),
        };
        let folded = ActivityRow::new(
            edited,
            TreeSeq::new(8),
            Some(drag.clone()),
            john.clone(),
            Deeds::new(vec![added, renamed_deed]),
            EpochMillis::new(1000),
        )
        .with_agent(Some(AgentName::new("Big laptop")));
        let copied = ActivityRow::new(
            forked,
            TreeSeq::new(1),
            Some(drag),
            john.clone(),
            Deeds::new(vec![Deed::StepAdded {
                step: StepId::new("Small task").unwrap(),
                label: "Small task".to_owned(),
            }]),
            EpochMillis::new(2000),
        )
        .with_agent(Some(AgentName::new("Big laptop")));
        let mut expected = Batch::new();
        expected.remove_activity(edited, TreeSeq::new(7));
        expected.put_activity(folded);
        expected.put_activity(copied);
        expected.put_fork(Fork::new(forked, forked_from, john));
        expected.remove_fork(gone);
        for tree in [forked_from, gone_from] {
            expected.mark_stale(tree, Staleness::Shown);
        }
        for tree in [edited, forked, gone, marked] {
            expected.mark_stale(tree, Staleness::Counted);
        }

        assert_eq!(commit.went(), [gone]);
        assert_eq!(batch, expected);
    }
}
