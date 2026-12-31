use std::collections::BTreeSet;

use product_roadmap::account::{Account, Standing};
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::{Life, Step};

use crate::set_aside::changes::Reason;
use crate::step::draft::{StepDraft, StepDrafts};

// What was typed on the page of a step and not saved, when the step or its roadmap was deleted elsewhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LostDraft {
    tree: TreeId,
    step: StepId,
    draft: StepDraft,
    reason: Reason,
}

impl LostDraft {
    // Of all that is unsaved, once the person's whole list is here. Until then a roadmap that is on its way looks like one that went.
    pub fn all(
        account: &Account,
        listed: &BTreeSet<TreeId>,
        unsaved: &[(TreeId, StepDrafts)],
    ) -> Vec<LostDraft> {
        let drafts = unsaved.iter().flat_map(|(tree, drafts)| {
            let of_steps = drafts.all().iter();
            of_steps.map(|(step, draft)| (*tree, step, draft))
        });

        let lost = drafts.filter_map(|(tree, step, draft)| {
            LostDraft::new(account, listed, tree, step, draft.clone())
        });
        lost.collect()
    }

    // None where the step stands, or may. One that is still to be made waits for as long as its roadmap stands.
    pub fn new(
        account: &Account,
        listed: &BTreeSet<TreeId>,
        tree: TreeId,
        step: &StepId,
        draft: StepDraft,
    ) -> Option<LostDraft> {
        let reason = match account.standing(tree) {
            Standing::Unknown if listed.contains(&tree) => return None,
            Standing::Unknown | Standing::Hidden => Reason::RoadmapDeleted,
            Standing::Stands { .. } if draft.new_step().is_some() => return None,
            Standing::Stands { .. } => {
                let stood = account.roadmap(tree)?.step(step);
                if stood.is_some_and(Step::present) {
                    return None;
                }
                Reason::StepDeleted
            }
        };

        Some(LostDraft {
            tree,
            step: step.clone(),
            draft,
            reason,
        })
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn draft(&self) -> &StepDraft {
        &self.draft
    }

    pub fn reason(&self) -> Reason {
        self.reason
    }
}

#[cfg(test)]
mod tests {
    use product_vectors::roadmap::records::{Names, RoadmapRecord};
    use serde_json::json;

    use super::*;
    use crate::step::draft::Typed;

    // A roadmap that is on its way looks like one that went, and so do its steps. What was typed there stays where it is.
    #[test]
    fn a_draft_is_lost_where_its_step_or_its_roadmap_is_known_to_be_gone() {
        let records = json!([
            { "id": "Home", "own": true, "meta": { "title": "Original roadmap" }, "nodes": [
                { "id": "big-task", "label": "Big task", "ord": "a0" },
                { "id": "old-task", "label": "Old task", "ord": "a1", "present": false },
            ] },
            { "id": "Gone", "own": true, "present": false },
            { "id": "Below", "own": true, "parent": { "tree": "Gone", "step": "big-task" },
                "nodes": [{ "id": "big-task", "label": "Big task", "ord": "a0" }] },
            { "id": "Coming", "own": true, "read": "unread" },
        ]);
        let records: Vec<RoadmapRecord> = serde_json::from_value(records).unwrap();
        let names = Names::new(&records, None).unwrap();
        let account = RoadmapRecord::account(&records, &names).unwrap();
        let elsewhere = TreeId::new("t_00000000000000ff").unwrap();

        let typed = Typed::new("Big words".to_owned(), String::new());
        let saved = Typed::new("Big task".to_owned(), "Big task".to_owned());
        let draft = StepDraft::default().with_name(Some(saved)).with_note(Some(typed));
        let steps = ["big-task", "old-task", "last-task"].map(|step| StepId::new(step).unwrap());
        let drafts = steps.iter().fold(StepDrafts::default(), |drafts, step| {
            drafts.with_draft(step.clone(), draft.clone())
        });
        let tree = |name: &str| names.id(name).unwrap();
        let trees = [
            tree("Home"),
            tree("Gone"),
            tree("Below"),
            tree("Coming"),
            elsewhere,
        ];
        let unsaved = trees.map(|tree| (tree, drafts.clone()));

        let lost = |listed: &[TreeId]| {
            let listed = listed.iter().copied().collect();
            let lost = LostDraft::all(&account, &listed, &unsaved);
            let mut told: Vec<String> = Vec::new();
            for lost in lost {
                let place = trees.iter().position(|tree| *tree == lost.tree()).unwrap();
                let name = ["Home", "Gone", "Below", "Coming", "Elsewhere"][place];
                assert_eq!(lost.draft().words(), ["Big words"]);
                told.push(format!(
                    "{name} {} {:?}",
                    lost.step().as_str(),
                    lost.reason()
                ));
            }
            told
        };
        let gone = [
            "Home last-task StepDeleted",
            "Home old-task StepDeleted",
            "Gone big-task RoadmapDeleted",
            "Gone last-task RoadmapDeleted",
            "Gone old-task RoadmapDeleted",
            "Below big-task RoadmapDeleted",
            "Below last-task RoadmapDeleted",
            "Below old-task RoadmapDeleted",
        ];
        assert_eq!(lost(&[elsewhere]), gone);

        let unlisted = lost(&[]);
        assert_eq!(unlisted[..gone.len()], gone);
        assert_eq!(
            unlisted[gone.len()..],
            [
                "Elsewhere big-task RoadmapDeleted",
                "Elsewhere last-task RoadmapDeleted",
                "Elsewhere old-task RoadmapDeleted",
            ]
        );
    }
}
