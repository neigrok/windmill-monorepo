use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::values::SubtaskLabel;
use sync_core::json::Json;
use sync_core::order_key::OrderKey;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::IdMint;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::ActError;
use crate::step::workspace::ItemId;

// Several subtasks of one step, which keep their order at the bottom of its list. Dropped one by one below the same last one they would all get one place, so each is given its own.
#[derive(Clone, PartialEq)]
pub struct AddedSubtasks {
    tree: TreeId,
    step: StepId,
    items: Vec<(ItemId, SubtaskLabel)>,
}

impl AddedSubtasks {
    pub fn new(tree: TreeId, step: StepId, items: Vec<(ItemId, SubtaskLabel)>) -> AddedSubtasks {
        AddedSubtasks { tree, step, items }
    }

    pub fn minted(
        tree: TreeId,
        step: StepId,
        labels: &[SubtaskLabel],
        desk: &mut WritingDesk<'_, '_>,
    ) -> Result<AddedSubtasks, ActError> {
        let mint = IdMint::new(RoadmapScope::Overlay(tree), DrawnRecord::SUBTASK);
        let items = labels.iter().map(|label| {
            let id = mint.id(desk, |id| Some(ItemId::new(id)))?;
            Ok((id, label.clone()))
        });

        let items = items.collect::<Result<_, ActError>>()?;
        Ok(AddedSubtasks { tree, step, items })
    }

    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn step(&self) -> &StepId {
        &self.step
    }

    pub fn items(&self) -> &[(ItemId, SubtaskLabel)] {
        &self.items
    }

    pub fn draft(&self, last: Option<&OrderKey>) -> Draft {
        let text = |text: &str| Json::String(text.into());
        let mut last = last.cloned();
        let mut draft = Draft::new();

        for (id, label) in &self.items {
            let ord = OrderKey::after(last.as_ref());
            let made = RecordWrite::create(DrawnRecord::SUBTASK, id.record())
                .with_value("step", text(self.step.as_str()))
                .with_value("label", text(label.as_str()))
                .with_value("done", Json::Bool(false))
                .with_value("ord", text(ord.as_str()));

            draft = draft.with(made);
            last = Some(ord);
        }
        draft
    }
}
