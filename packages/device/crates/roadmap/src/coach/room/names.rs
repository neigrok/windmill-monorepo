use std::collections::{BTreeMap, BTreeSet};

use product_roadmap::coach::CoachThread;
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::{Life, Meta, Step, Tree};

use crate::errors::ReadingError;
use crate::reading::RoadmapReading;

// What a conversation is about, by the names of now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    EveryRoadmap,
    // None of a title where the roadmap is gone, or its name is not here yet.
    Roadmap {
        tree: TreeId,
        title: Option<String>,
    },
    Step {
        tree: TreeId,
        title: Option<String>,
        step: StepId,
        label: String,
    },
    // It was asked from the New step form, which an earlier version of the app asked Coach from.
    NewStep {
        tree: TreeId,
        title: Option<String>,
    },
}

// The names that Coach's room calls roadmaps and steps by, of those alone that it speaks of. One that is gone has none.
#[derive(Clone, Default)]
pub struct RoomNames {
    titles: BTreeMap<TreeId, String>,
    labels: BTreeMap<(TreeId, StepId), String>,
}

impl RoomNames {
    pub fn read(
        reading: &mut RoadmapReading<'_, '_, '_>,
        asked: &BTreeMap<TreeId, BTreeSet<StepId>>,
    ) -> Result<RoomNames, ReadingError> {
        let mut names = RoomNames::default();
        for (&tree, steps) in asked {
            let listed = reading.listed(tree)?;
            if listed.as_ref().is_some_and(|listed| !listed.present()) {
                continue;
            }

            let title = match listed.as_ref().and_then(Tree::parent) {
                Some(parent) => {
                    let owner = reading.named_steps(parent.tree(), &[parent.step().clone()])?;
                    owner.first().map(|step| step.label().to_owned())
                }
                None => reading.meta(tree)?.as_ref().map(Meta::title).map(str::to_owned),
            };
            names.titles.extend(title.map(|title| (tree, title)));

            let steps: Vec<StepId> = steps.iter().cloned().collect();
            let steps = reading.named_steps(tree, &steps)?;
            let shown = steps.iter().filter(|step| step.present());
            let labels =
                shown.map(|step: &Step| ((tree, step.id().clone()), step.label().to_owned()));
            names.labels.extend(labels);
        }

        Ok(names)
    }

    pub fn title(&self, tree: TreeId) -> Option<&str> {
        self.titles.get(&tree).map(String::as_str)
    }

    // None of a step that its roadmap shows no more.
    pub fn label(&self, tree: TreeId, step: &StepId) -> Option<&str> {
        self.labels.get(&(tree, step.clone())).map(String::as_str)
    }

    pub fn subject(&self, thread: &CoachThread, is_of_new_step: bool) -> Subject {
        let Some(tree) = thread.tree() else {
            return Subject::EveryRoadmap;
        };

        let title = self.title(tree).map(str::to_owned);
        let step = thread.step();
        if let Some((step, label)) = step.and_then(|step| Some((step, self.label(tree, step)?))) {
            return Subject::Step {
                tree,
                title,
                step: step.clone(),
                label: label.to_owned(),
            };
        }
        match is_of_new_step {
            true => Subject::NewStep { tree, title },
            false => Subject::Roadmap { tree, title },
        }
    }
}
