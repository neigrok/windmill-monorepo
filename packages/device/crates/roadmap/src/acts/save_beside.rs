use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::typed_address::TypedAddress;
use product_roadmap::values::{OwnLinkTitle, OwnLinkUrl, StepNoteText, SubtaskLabel};
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::acts::change_beside::{BesideChange, ChangeBeside};
use crate::drawn::RoadmapScope;
use crate::errors::{ActError, Refusal, WordsError};
use crate::held_step::HeldStep;
use crate::reading::RoadmapReading;
use crate::step::draft::{DraftLine, LineTarget, Saving, StepDrafts};
use crate::step::workspace::{ItemId, Workspaces};

// Saves what was typed beside a step: the person's note, and the line of a subtask or of a link of their own.
pub struct SaveBeside {
    tree: TreeId,
    step: StepId,
    saving: Saving,
}

impl SaveBeside {
    pub fn new(tree: TreeId, step: StepId, saving: Saving) -> SaveBeside {
        SaveBeside { tree, step, saving }
    }

    // What the words come to, over what stands beside the step now.
    pub fn change(&self, beside: &Workspaces) -> Result<ChangeBeside, Refusal> {
        let saved = self.saving.saved();
        let mut changes = Vec::new();

        if let Some(note) = saved.note() {
            let joined = note.joined(beside.step(&self.step).note());
            let joined = StepNoteText::new(&joined).map_err(WordsError::Note)?;
            changes.push(BesideChange::WriteNote(joined));
        }
        if let Some(line) = saved.line() {
            changes.extend(SaveBeside::line_change(line, beside)?);
        }

        Ok(ChangeBeside::new(self.tree, self.step.clone(), changes))
    }

    // A subtask that is gone is made anew under its words. A link that is gone has no address left to give a title to.
    fn line_change(line: &DraftLine, beside: &Workspaces) -> Result<Option<BesideChange>, Refusal> {
        let words = line.words();
        let overtaken = |now: &str| match words.is_overtaken(now) {
            true => Err(Refusal::Overtaken {
                now: now.to_owned(),
            }),
            false => Ok(()),
        };

        match line.target() {
            LineTarget::NewSubtask => {
                let label = SubtaskLabel::new(words.text()).map_err(WordsError::Subtask)?;
                Ok(Some(BesideChange::AddSubtask(label)))
            }
            LineTarget::Subtask(id) => {
                let label = SubtaskLabel::new(words.text()).map_err(WordsError::Subtask)?;
                let Some(held) = beside.subtask(id) else {
                    return Ok(Some(BesideChange::AddSubtask(label)));
                };

                overtaken(held.label())?;
                Ok(Some(BesideChange::RenameSubtask(id.clone(), label)))
            }
            LineTarget::NewLink => {
                let address = TypedAddress::new(words.text()).ok_or(WordsError::NotAnAddress)?;
                let url = OwnLinkUrl::new(address.text()).map_err(WordsError::OwnLinkUrl)?;
                let title = OwnLinkTitle::new("").map_err(WordsError::OwnLinkTitle)?;
                Ok(Some(BesideChange::AddLink(url, title)))
            }
            LineTarget::Link(id) => {
                let title = OwnLinkTitle::new(words.text()).map_err(WordsError::OwnLinkTitle)?;
                let Some(held) = beside.link(id) else {
                    return Ok(None);
                };

                overtaken(held.title())?;
                Ok(Some(BesideChange::RetitleLink(id.clone(), title)))
            }
            LineTarget::SharedLink(_) => Ok(None),
        }
    }

    pub fn decision(
        &self,
        change: &ChangeBeside,
        held: &HeldStep,
        beside: &Workspaces,
        minted: Vec<ItemId>,
        drafts: StepDrafts,
    ) -> Result<Decision<()>, Refusal> {
        let draft = change.draft(held, beside, minted)?;

        let left = drafts.clone().with_draft(self.step.clone(), self.saving.after_all().clone());
        let draft = if left == drafts {
            draft
        } else {
            draft.with_device_row(&StepDrafts::key(self.tree), left.row())
        };

        let written = (!draft.is_empty()).then_some((RoadmapScope::Overlay(self.tree), draft));
        Ok(Decision::new((), written))
    }
}

impl RoadmapAct for SaveBeside {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let held = reading.step(self.tree, &self.step)?;
        let beside = reading.workspaces(self.tree)?;
        let drafts = reading.drafts(self.tree)?;

        let change = self.change(&beside)?;
        let minted = change.mint(desk)?;
        Ok(self.decision(&change, &held, &beside, minted, drafts)?)
    }
}
