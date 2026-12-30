use std::collections::BTreeSet;

use crate::errors::ActivityError;
use crate::ids::{AccountId, GestureId, KindId, StepId, TreeId, TreeSeq};
use crate::records::{Edge, Hue, Kind, LifeChange, Meta, Step, Touched};
use crate::time::EpochMillis;
use crate::values::AgentName;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Deed {
    RoadmapRenamed { title: String },
    GuideChanged,
    StepDescribed { step: StepId },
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
    // A row is told by its first deed, so a changed title, guide or description comes before what could hide it.
    pub fn feed_rank(&self) -> usize {
        match self {
            Deed::RoadmapRenamed { .. } => 0,
            Deed::GuideChanged => 1,
            Deed::StepDescribed { .. } => 2,
            Deed::StepAdded { .. } => 3,
            Deed::StepRemoved { .. } => 4,
            Deed::KindAdded { .. } => 5,
            Deed::KindRemoved { .. } => 6,
            Deed::KindRecolored { .. } => 7,
            Deed::KindRenamed { .. } => 8,
            Deed::KindDescribed { .. } => 9,
            Deed::StepRenamed { .. } => 10,
            Deed::StepRecolored { .. } => 11,
            Deed::Linked { .. } => 12,
            Deed::Unlinked { .. } => 13,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Deeds {
    deeds: Vec<Deed>,
}

impl Deeds {
    // In feed order whoever tells them, a row stored in another one too; a deed told again is told once.
    pub fn new(mut deeds: Vec<Deed>) -> Deeds {
        deeds.sort_by_key(Deed::feed_rank);
        deeds.dedup();

        Deeds { deeds }
    }

    // What one commit's records tell, in feed order: of a new roadmap its steps alone, of a new step that it was added.
    pub fn derived(
        meta: Option<&Touched<Meta>>,
        steps: &[Touched<Step>],
        kinds: &[Touched<Kind>],
        edges: &[Touched<Edge>],
    ) -> Deeds {
        let born = meta.is_some_and(|meta| meta.before().is_none() && meta.after().is_some());
        let mut deeds = Vec::new();

        if let Some((before, after)) = meta.and_then(|meta| meta.before().zip(meta.after())) {
            if before.title() != after.title() {
                deeds.push(Deed::RoadmapRenamed {
                    title: after.title().to_owned(),
                });
            }
            if before.guide() != after.guide() {
                deeds.push(Deed::GuideChanged);
            }
        }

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
                    if before.description() != after.description() {
                        deeds.push(Deed::StepDescribed {
                            step: after.id().clone(),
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

        Deeds::new(deeds)
    }

    pub fn merge(self, later: Deeds) -> Deeds {
        Deeds::new(self.deeds.into_iter().chain(later.deeds).collect())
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
    agent: Option<AgentName>,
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
            agent: None,
            deeds,
            at,
        }
    }

    pub fn with_agent(self, agent: Option<AgentName>) -> ActivityRow {
        ActivityRow { agent, ..self }
    }

    pub fn without_gesture(self) -> ActivityRow {
        ActivityRow {
            gesture: None,
            ..self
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

        if later.agent != self.agent {
            return Err(ActivityError::OtherAgent { tree: self.tree });
        }

        Ok(ActivityRow {
            seq: later.seq,
            at: later.at,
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

    // The agent that did it in the actor's account, none where they did it themselves.
    pub fn agent(&self) -> Option<&AgentName> {
        self.agent.as_ref()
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
        let meta = Touched::new(
            Some(Meta::new("Original".to_owned())),
            Some(Meta::new("Big plan".to_owned()).with_guide("Slowly.".to_owned())),
        );
        let steps = [
            Touched::new(None, Some(step("New task", Hue::Plum))),
            Touched::new(
                Some(step("Old task", Hue::Plum)),
                Some(step("Old task", Hue::Plum).with_present(false)),
            ),
            Touched::new(
                Some(step("Big task", Hue::Terracotta)),
                Some(
                    step("Big task", Hue::Sky)
                        .with_label("Bigger task".to_owned())
                        .with_description("Do it slowly".to_owned()),
                ),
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

        let deeds = Deeds::derived(Some(&meta), &steps, &kinds, &edges);

        let step_id = |id: &str| StepId::new(id).unwrap();
        let kind_id = |id: &str| KindId::new(id).unwrap();
        assert_eq!(
            deeds.deeds(),
            [
                Deed::RoadmapRenamed {
                    title: "Big plan".to_owned(),
                },
                Deed::GuideChanged,
                Deed::StepDescribed {
                    step: step_id("Big task"),
                },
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
    fn a_new_roadmap_tells_its_steps_alone() {
        let guided = Meta::new("Original".to_owned()).with_guide("Slowly.".to_owned());
        let meta = Touched::new(None, Some(guided));
        let described = step("Big task", Hue::Terracotta).with_description("Do it".to_owned());
        let steps = [Touched::new(None, Some(described))];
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
    fn a_later_intent_of_a_gesture_folds_into_its_row_in_feed_order_which_moves_to_the_later_seq_and_time()
     {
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
                Some(
                    step("Big task", Hue::Sky)
                        .with_label("Bigger task".to_owned())
                        .with_description("Do it slowly".to_owned()),
                ),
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
        let other_tree = first.clone().fold(row(
            TreeId::new("t_0000000000000002").unwrap(),
            6,
            Some(gesture.clone()),
            renamed.clone(),
            2000,
        ));
        let agents = row(tree, 6, Some(gesture.clone()), renamed.clone(), 2000)
            .with_agent(Some(AgentName::new("Big laptop")));
        let other_agent = first.fold(agents);
        let ungestured = row(tree, 5, None, added, 1000).fold(row(tree, 6, None, renamed, 2000));

        let big_task = StepId::new("Big task").unwrap();
        let told = Deeds::new(vec![
            Deed::StepDescribed {
                step: big_task.clone(),
            },
            Deed::StepAdded {
                step: big_task.clone(),
                label: "Big task".to_owned(),
            },
            Deed::StepRenamed {
                step: big_task,
                label: "Bigger task".to_owned(),
            },
        ]);
        assert_eq!(folded, Ok(row(tree, 6, Some(gesture), told, 2000)));
        assert_eq!(
            [other_gesture, ungestured, other_tree, other_agent]
                .map(|refused| refused.map_err(|error| error.to_string())),
            [
                Err(r#"an activity row folds only later intents of its own gesture, and it holds the gesture "drag-1" where the later intent holds the gesture "drag-2""#.to_owned()),
                Err("an activity row folds only later intents of its own gesture, and it holds no gesture where the later intent holds no gesture".to_owned()),
                Err("an activity row of t_0000000000000001 folds no intent of t_0000000000000002".to_owned()),
                Err("an activity row of t_0000000000000001 folds only what the same agent did, or the person as they did themselves".to_owned()),
            ]
        );
    }
}
