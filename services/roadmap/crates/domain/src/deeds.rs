use std::collections::BTreeSet;

use crate::errors::ActivityError;
use crate::ids::{AccountId, GestureId, KindId, StepId, TreeId, TreeSeq};
use crate::records::{Edge, Hue, Kind, LifeChange, Meta, Step, Touched};
use crate::time::EpochMillis;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Deed {
    StepAdded { step: StepId, label: String },
    StepRemoved { step: StepId },
    KindAdded { kind: KindId, hue: Hue },
    KindRemoved { kind: KindId },
    KindRecolored { kind: KindId, hue: Hue },
    KindRenamed { kind: KindId, label: String },
    KindDescribed { kind: KindId },
    StepRenamed { step: StepId, label: String },
    StepRecolored { step: StepId, hue: Hue },
    Linked { from: StepId, to: StepId },
    Unlinked { from: StepId, to: StepId },
}

impl Deed {
    pub fn feed_rank(&self) -> usize {
        match self {
            Deed::StepAdded { .. } => 0,
            Deed::StepRemoved { .. } => 1,
            Deed::KindAdded { .. } => 2,
            Deed::KindRemoved { .. } => 3,
            Deed::KindRecolored { .. } => 4,
            Deed::KindRenamed { .. } => 5,
            Deed::KindDescribed { .. } => 6,
            Deed::StepRenamed { .. } => 7,
            Deed::StepRecolored { .. } => 8,
            Deed::Linked { .. } => 9,
            Deed::Unlinked { .. } => 10,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Deeds {
    deeds: Vec<Deed>,
}

impl Deeds {
    pub fn new(deeds: Vec<Deed>) -> Deeds {
        Deeds { deeds }
    }

    // What one commit's records tell, in the feed's order: a new roadmap tells no genesis kind, and a step or an edge
    // that comes with a step tells only the step.
    pub fn derived(
        meta: Option<&Touched<Meta>>,
        steps: &[Touched<Step>],
        kinds: &[Touched<Kind>],
        edges: &[Touched<Edge>],
    ) -> Deeds {
        let born = meta.is_some_and(|meta| meta.before().is_none() && meta.after().is_some());
        let mut deeds = Vec::new();

        let mut recolored_hues = BTreeSet::new();
        for touched in kinds {
            match touched.life_change() {
                LifeChange::Came(_) if born => {}
                LifeChange::Came(after) => deeds.push(Deed::KindAdded {
                    kind: after.id().clone(),
                    hue: after.hue(),
                }),
                LifeChange::Went(before) => deeds.push(Deed::KindRemoved {
                    kind: before.id().clone(),
                }),
                LifeChange::Stayed { before, after } => {
                    if before.hue() != after.hue() {
                        recolored_hues.insert(after.hue());
                        deeds.push(Deed::KindRecolored {
                            kind: after.id().clone(),
                            hue: after.hue(),
                        });
                    }
                    if before.label() != after.label() {
                        deeds.push(Deed::KindRenamed {
                            kind: after.id().clone(),
                            label: after.label().to_owned(),
                        });
                    }
                    if before.description() != after.description() {
                        deeds.push(Deed::KindDescribed {
                            kind: after.id().clone(),
                        });
                    }
                }
                LifeChange::Absent => {}
            }
        }

        let mut arrived = BTreeSet::new();
        for touched in steps {
            match touched.life_change() {
                LifeChange::Came(after) => {
                    arrived.insert(after.id());
                    deeds.push(Deed::StepAdded {
                        step: after.id().clone(),
                        label: after.label().to_owned(),
                    });
                }
                LifeChange::Went(before) => deeds.push(Deed::StepRemoved {
                    step: before.id().clone(),
                }),
                LifeChange::Stayed { before, after } => {
                    if before.label() != after.label() {
                        deeds.push(Deed::StepRenamed {
                            step: after.id().clone(),
                            label: after.label().to_owned(),
                        });
                    }
                    let recolored_by_its_kind = recolored_hues.contains(&after.color());
                    if before.color() != after.color() && !recolored_by_its_kind {
                        deeds.push(Deed::StepRecolored {
                            step: after.id().clone(),
                            hue: after.color(),
                        });
                    }
                }
                LifeChange::Absent => {}
            }
        }

        for touched in edges {
            match touched.life_change() {
                LifeChange::Came(edge) | LifeChange::Went(edge)
                    if arrived.contains(edge.from()) || arrived.contains(edge.to()) => {}
                LifeChange::Came(after) => deeds.push(Deed::Linked {
                    from: after.from().clone(),
                    to: after.to().clone(),
                }),
                LifeChange::Went(before) => deeds.push(Deed::Unlinked {
                    from: before.from().clone(),
                    to: before.to().clone(),
                }),
                LifeChange::Stayed { .. } | LifeChange::Absent => {}
            }
        }

        deeds.sort_by_key(Deed::feed_rank);

        Deeds { deeds }
    }

    pub fn merge(self, later: Deeds) -> Deeds {
        let deeds = self.deeds.into_iter().chain(later.deeds).collect();

        Deeds { deeds }
    }

    pub fn deeds(&self) -> &[Deed] {
        &self.deeds
    }

    pub fn is_empty(&self) -> bool {
        self.deeds.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityRow {
    tree: TreeId,
    seq: TreeSeq,
    gesture: Option<GestureId>,
    actor: AccountId,
    deeds: Deeds,
    at: EpochMillis,
}

impl ActivityRow {
    pub fn new(
        tree: TreeId,
        seq: TreeSeq,
        gesture: Option<GestureId>,
        actor: AccountId,
        deeds: Deeds,
        at: EpochMillis,
    ) -> ActivityRow {
        ActivityRow {
            tree,
            seq,
            gesture,
            actor,
            deeds,
            at,
        }
    }

    pub fn fold(self, later: ActivityRow) -> Result<ActivityRow, ActivityError> {
        if later.tree != self.tree {
            return Err(ActivityError::OtherTree {
                tree: self.tree,
                later: later.tree,
            });
        }

        let same_gesture = self.gesture.is_some() && later.gesture == self.gesture;
        if !same_gesture {
            return Err(ActivityError::OtherGesture {
                gesture: self.gesture,
                later: later.gesture,
            });
        }

        Ok(ActivityRow {
            seq: later.seq,
            deeds: self.deeds.merge(later.deeds),
            ..self
        })
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn seq(&self) -> TreeSeq {
        self.seq
    }

    pub fn gesture(&self) -> Option<&GestureId> {
        self.gesture.as_ref()
    }

    pub fn actor(&self) -> &AccountId {
        &self.actor
    }

    pub fn deeds(&self) -> &Deeds {
        &self.deeds
    }

    pub fn at(&self) -> EpochMillis {
        self.at
    }
}

#[cfg(test)]
mod tests {
    use crate::ids::FracKey;
    use crate::time::RecordStamp;

    use super::*;

    fn step(id: &str, hue: Hue) -> Step {
        Step::new(StepId::new(id).unwrap(), RecordStamp::Unstamped)
            .with_ord(FracKey::new("a0"))
            .with_label(id.to_owned())
            .with_color(hue)
    }

    fn kind(id: &str, hue: Hue) -> Kind {
        Kind::new(KindId::new(id).unwrap(), RecordStamp::Unstamped)
            .with_ord(FracKey::new("a0"))
            .with_hue(hue)
    }

    fn edge(from: &str, to: &str) -> Edge {
        Edge::new(StepId::new(from).unwrap(), StepId::new(to).unwrap())
    }

    #[test]
    fn a_commit_tells_its_deeds_in_the_feeds_order() {
        let steps = [
            Touched::new(None, Some(step("New task", Hue::Plum))),
            Touched::new(
                Some(step("Old task", Hue::Plum)),
                Some(step("Old task", Hue::Plum).with_present(false)),
            ),
            Touched::new(
                Some(step("Big task", Hue::Terracotta)),
                Some(step("Big task", Hue::Sky).with_label("Bigger task".to_owned())),
            ),
            Touched::new(
                Some(step("Small task", Hue::Olive)),
                Some(step("Small task", Hue::Gold)),
            ),
        ];
        let kinds = [
            Touched::new(None, Some(kind("learn", Hue::Brick))),
            Touched::new(
                Some(kind("milestone", Hue::Plum)),
                Some(kind("milestone", Hue::Plum).with_present(false)),
            ),
            Touched::new(
                Some(kind("build", Hue::Olive).with_label("Build".to_owned())),
                Some(
                    kind("build", Hue::Gold)
                        .with_label("Make".to_owned())
                        .with_description("Things you make".to_owned()),
                ),
            ),
        ];
        let edges = [
            Touched::new(None, Some(edge("Big task", "Small task"))),
            Touched::new(None, Some(edge("New task", "Big task"))),
            Touched::new(Some(edge("Small task", "Old task")), None),
        ];

        let deeds = Deeds::derived(None, &steps, &kinds, &edges);

        let step_id = |id: &str| StepId::new(id).unwrap();
        let kind_id = |id: &str| KindId::new(id).unwrap();
        assert_eq!(
            deeds.deeds(),
            [
                Deed::StepAdded {
                    step: step_id("New task"),
                    label: "New task".to_owned(),
                },
                Deed::StepRemoved {
                    step: step_id("Old task"),
                },
                Deed::KindAdded {
                    kind: kind_id("learn"),
                    hue: Hue::Brick,
                },
                Deed::KindRemoved {
                    kind: kind_id("milestone"),
                },
                Deed::KindRecolored {
                    kind: kind_id("build"),
                    hue: Hue::Gold,
                },
                Deed::KindRenamed {
                    kind: kind_id("build"),
                    label: "Make".to_owned(),
                },
                Deed::KindDescribed {
                    kind: kind_id("build"),
                },
                Deed::StepRenamed {
                    step: step_id("Big task"),
                    label: "Bigger task".to_owned(),
                },
                Deed::StepRecolored {
                    step: step_id("Big task"),
                    hue: Hue::Sky,
                },
                Deed::Linked {
                    from: step_id("Big task"),
                    to: step_id("Small task"),
                },
                Deed::Unlinked {
                    from: step_id("Small task"),
                    to: step_id("Old task"),
                },
            ]
        );
    }

    #[test]
    fn a_new_roadmap_does_not_tell_its_genesis_kinds() {
        let meta = Touched::new(None, Some(Meta::new("Original".to_owned())));
        let steps = [Touched::new(None, Some(step("Big task", Hue::Terracotta)))];
        let kinds = [
            Touched::new(None, Some(kind("build", Hue::Terracotta))),
            Touched::new(None, Some(kind("learn", Hue::Olive))),
            Touched::new(None, Some(kind("milestone", Hue::Gold))),
        ];

        let deeds = Deeds::derived(Some(&meta), &steps, &kinds, &[]);

        assert_eq!(
            deeds.deeds(),
            [Deed::StepAdded {
                step: StepId::new("Big task").unwrap(),
                label: "Big task".to_owned(),
            }]
        );
    }

    #[test]
    fn a_later_intent_of_a_gesture_folds_into_its_row_which_moves_to_the_later_seq() {
        let tree = TreeId::new("t_0000000000000001").unwrap();
        let gesture = GestureId::new("drag-1");
        let added = Deeds::derived(
            None,
            &[Touched::new(None, Some(step("Big task", Hue::Sky)))],
            &[],
            &[],
        );
        let renamed = Deeds::derived(
            None,
            &[Touched::new(
                Some(step("Big task", Hue::Sky)),
                Some(step("Big task", Hue::Sky).with_label("Bigger task".to_owned())),
            )],
            &[],
            &[],
        );
        let row = |tree: TreeId, seq: u64, gesture: Option<GestureId>, deeds: Deeds, at: u64| {
            ActivityRow::new(
                tree,
                TreeSeq::new(seq),
                gesture,
                AccountId::new("John Doe"),
                deeds,
                EpochMillis::new(at),
            )
        };
        let first = row(tree, 5, Some(gesture.clone()), added.clone(), 1000);

        let folded = first.clone().fold(row(tree, 6, Some(gesture.clone()), renamed.clone(), 2000));
        let other_gesture = first.clone().fold(row(
            tree,
            6,
            Some(GestureId::new("drag-2")),
            renamed.clone(),
            2000,
        ));
        let other_tree = first.fold(row(
            TreeId::new("t_0000000000000002").unwrap(),
            6,
            Some(gesture.clone()),
            renamed.clone(),
            2000,
        ));
        let ungestured =
            row(tree, 5, None, added.clone(), 1000).fold(row(tree, 6, None, renamed.clone(), 2000));

        assert_eq!(
            folded,
            Ok(row(tree, 6, Some(gesture), added.merge(renamed), 1000))
        );
        assert_eq!(
            [other_gesture, ungestured, other_tree]
                .map(|refused| refused.map_err(|error| error.to_string())),
            [
                Err(r#"an activity row folds only later intents of its own gesture, and it holds the gesture "drag-1" where the later intent holds the gesture "drag-2""#.to_owned()),
                Err("an activity row folds only later intents of its own gesture, and it holds no gesture where the later intent holds no gesture".to_owned()),
                Err("an activity row of t_0000000000000001 folds no intent of t_0000000000000002".to_owned()),
            ]
        );
    }
}
