use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::values::{OwnLinkTitle, OwnLinkUrl, StepNoteText, SubtaskLabel};
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, IdMint, RoadmapAct};
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::{ActError, Refusal};
use crate::held_step::HeldStep;
use crate::reading::RoadmapReading;
use crate::step::workspace::{ItemId, Workspaces};

// What a person does to one thing they keep beside a step. Nobody else sees any of it.
#[derive(Clone, Debug)]
pub enum BesideChange {
    // An empty one leaves no note.
    WriteNote(StepNoteText),
    AddSubtask(SubtaskLabel),
    RenameSubtask(ItemId, SubtaskLabel),
    TickSubtask(ItemId, bool),
    DeleteSubtask(ItemId),
    AddLink(OwnLinkUrl, OwnLinkTitle),
    RetitleLink(ItemId, OwnLinkTitle),
    DeleteLink(ItemId),
}

impl BesideChange {
    // The type of the record it makes, for its id to be minted, or none where it makes none.
    pub fn makes(&self) -> Option<&'static str> {
        match self {
            BesideChange::AddSubtask(_) => Some(DrawnRecord::SUBTASK),
            BesideChange::AddLink(..) => Some(DrawnRecord::OWN_LINK),
            BesideChange::WriteNote(_)
            | BesideChange::RenameSubtask(..)
            | BesideChange::TickSubtask(..)
            | BesideChange::DeleteSubtask(_)
            | BesideChange::RetitleLink(..)
            | BesideChange::DeleteLink(_) => None,
        }
    }

    // A delete waits on the phone until its Undo is gone.
    fn is_held(&self) -> bool {
        match self {
            BesideChange::DeleteSubtask(_) | BesideChange::DeleteLink(_) => true,
            BesideChange::WriteNote(_)
            | BesideChange::AddSubtask(_)
            | BesideChange::RenameSubtask(..)
            | BesideChange::TickSubtask(..)
            | BesideChange::AddLink(..)
            | BesideChange::RetitleLink(..) => false,
        }
    }

    // None where all stands so already, or where what it names is gone.
    fn write(
        &self,
        step: &StepId,
        beside: &Workspaces,
        minted: Option<ItemId>,
    ) -> Option<RecordWrite> {
        let text = |text: &str| Json::String(text.into());
        let made = |type_name, id: ItemId, last: Option<&ItemId>| {
            let below = last.map(ItemId::record);
            let made = RecordWrite::create_in(type_name, id.record(), "ord", below);
            made.with_value("step", text(step.as_str()))
        };

        match self {
            BesideChange::WriteNote(note) => {
                let stands = beside.step(step).note();
                let write = RecordWrite::new(DrawnRecord::NOTE, step.as_str());

                (note.as_str() != stands).then(|| write.with_text("text", note.as_str(), stands))
            }
            BesideChange::AddSubtask(label) => {
                let made = made(DrawnRecord::SUBTASK, minted?, beside.last_subtask());
                let made = made.with_value("label", text(label.as_str()));

                Some(made.with_value("done", Json::Bool(false)))
            }
            BesideChange::RenameSubtask(id, label) => {
                let held = beside.subtask(id)?;
                let write = RecordWrite::update(DrawnRecord::SUBTASK, id.record());

                (held.label() != label.as_str())
                    .then(|| write.with_value("label", text(label.as_str())))
            }
            BesideChange::TickSubtask(id, is_done) => {
                let held = beside.subtask(id)?;
                let write = RecordWrite::update(DrawnRecord::SUBTASK, id.record());

                (held.is_done() != *is_done).then(|| write.with_value("done", Json::Bool(*is_done)))
            }
            BesideChange::DeleteSubtask(id) => {
                let held = beside.subtask(id)?;

                Some(RecordWrite::delete(
                    DrawnRecord::SUBTASK,
                    held.id().record(),
                ))
            }
            BesideChange::AddLink(url, title) => {
                let made = made(DrawnRecord::OWN_LINK, minted?, beside.last_link());
                let made = made.with_value("url", text(url.as_str()));

                Some(made.with_value("title", text(title.as_str())))
            }
            BesideChange::RetitleLink(id, title) => {
                let held = beside.link(id)?;
                let write = RecordWrite::update(DrawnRecord::OWN_LINK, id.record());

                (held.title() != title.as_str())
                    .then(|| write.with_value("title", text(title.as_str())))
            }
            BesideChange::DeleteLink(id) => {
                let held = beside.link(id)?;

                Some(RecordWrite::delete(
                    DrawnRecord::OWN_LINK,
                    held.id().record(),
                ))
            }
        }
    }
}

// One such change or several at once, all of one step.
#[derive(Clone)]
pub struct ChangeBeside {
    tree: TreeId,
    step: StepId,
    changes: Vec<BesideChange>,
}

impl ChangeBeside {
    pub fn new(tree: TreeId, step: StepId, changes: Vec<BesideChange>) -> ChangeBeside {
        ChangeBeside {
            tree,
            step,
            changes,
        }
    }

    // An id for each change that makes something, in their order.
    pub fn mint(&self, desk: &mut WritingDesk<'_, '_>) -> Result<Vec<ItemId>, ActError> {
        let made = self.changes.iter().filter_map(BesideChange::makes);
        let made = made.map(|type_name| {
            let mint = IdMint::new(RoadmapScope::Overlay(self.tree), type_name);
            mint.id(desk, |id| Some(ItemId::new(id)))
        });

        made.collect()
    }

    pub fn draft(
        &self,
        held: &HeldStep,
        beside: &Workspaces,
        minted: Vec<ItemId>,
    ) -> Result<Draft, Refusal> {
        held.refuse_unknown()?;

        let mut minted = minted.into_iter();
        let mut draft = Draft::new();
        for change in &self.changes {
            let id = change.makes().and_then(|_| minted.next());
            if let Some(write) = change.write(&self.step, beside, id) {
                draft = draft.with(write);
            }
        }
        match self.changes.iter().any(BesideChange::is_held) {
            true => Ok(draft.held()),
            false => Ok(draft),
        }
    }

    pub fn decision(
        &self,
        held: &HeldStep,
        beside: &Workspaces,
        minted: Vec<ItemId>,
    ) -> Result<Decision<()>, Refusal> {
        let draft = self.draft(held, beside, minted)?;
        if draft.is_empty() {
            return Ok(Decision::new((), None));
        }

        Ok(Decision::new(
            (),
            Some((RoadmapScope::Overlay(self.tree), draft)),
        ))
    }
}

impl RoadmapAct for ChangeBeside {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let held = reading.step(self.tree, &self.step)?;
        let beside = reading.workspaces(self.tree)?;

        let minted = self.mint(desk)?;
        Ok(self.decision(&held, &beside, minted)?)
    }
}
