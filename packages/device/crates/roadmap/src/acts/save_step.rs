use product_roadmap::errors::TextError;
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::Link;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::acts::change_links::LinkChange;
use crate::acts::change_step::ChangeStep;
use crate::drawn::RoadmapScope;
use crate::errors::{ActError, Refusal, WordsError};
use crate::held_step::HeldStep;
use crate::reading::RoadmapReading;
use crate::step::draft::{LineTarget, Saving, StepDrafts};
use crate::words::StepWords;

// Saves what was typed of the step itself: its name, its description and the title of a link it carries. A step deleted meanwhile comes back, for its words are here.
pub struct SaveStep {
    tree: TreeId,
    step: StepId,
    saving: Saving,
}

impl SaveStep {
    pub fn new(tree: TreeId, step: StepId, saving: Saving) -> SaveStep {
        SaveStep { tree, step, saving }
    }

    // The words as they are to stand. Of a step whose values the phone does not hold, nothing was written meanwhile that it knows of.
    pub fn words(&self, held: &HeldStep) -> Result<StepWords, Refusal> {
        let saved = self.saving.saved();
        let mut words = StepWords::default();

        if let Some(name) = saved.name() {
            let now = held.step().map_or(name.over(), |step| step.label());
            if name.is_overtaken(now) {
                let now = now.to_owned();
                return Err(Refusal::Overtaken { now });
            }
            if name.text().trim().is_empty() {
                return Err(WordsError::Label(TextError::Blank).into());
            }
            words = words.with_label(name.text().trim())?;
        }

        if let Some(description) = saved.description() {
            let now = held.step().map_or(description.over(), |step| step.description());
            words = words.with_description(&description.joined(now))?;
        }

        let shared = saved.line().and_then(|line| match line.target() {
            LineTarget::SharedLink(url) => Some((url, line.words())),
            LineTarget::NewSubtask
            | LineTarget::NewLink
            | LineTarget::Subtask(_)
            | LineTarget::Link(_) => None,
        });
        if let Some((url, typed)) = shared {
            let retitled = LinkChange::Retitle {
                link: Link::new(url.clone(), typed.over().to_owned()),
                title: typed.text().to_owned(),
            };
            let links = held.step().map_or(&[][..], |step| step.links());
            words = words.with_links(retitled.onto(links)?)?;
        }

        Ok(words)
    }

    pub fn decision(&self, held: HeldStep, drafts: StepDrafts) -> Result<Decision<()>, Refusal> {
        held.refuse_unknown()?;

        let words = self.words(&held)?;
        let change = ChangeStep::new(self.tree, self.step.clone(), words);
        let written = if held.is_present() {
            change.decision(held)?.into_parts().1
        } else {
            Some(change.revived(held))
        };

        let left = drafts.clone().with_draft(self.step.clone(), self.saving.after_step());
        if left == drafts {
            return Ok(Decision::new((), written));
        }
        let (scope, draft) = written.unwrap_or((RoadmapScope::Tree(self.tree), Default::default()));
        let draft = draft.with_device_row(&StepDrafts::key(self.tree), left.row());
        Ok(Decision::new((), Some((scope, draft))))
    }
}

impl RoadmapAct for SaveStep {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let held = reading.step(self.tree, &self.step)?;
        let drafts = reading.drafts(self.tree)?;

        Ok(self.decision(held, drafts)?)
    }
}
