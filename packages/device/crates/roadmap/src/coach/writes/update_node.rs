use product_roadmap::ids::TreeId;
use product_roadmap::records::Link;
use product_roadmap::values::{Links, SubtaskLabel};

use crate::coach::coach_write::{CoachWrite, StepWrite};
use crate::coach::input::CallInput;
use crate::coach::refusal::{CoachRefusal, RefusalCode};
use crate::coach::sent_texts::SentTexts;
use crate::coach::standing::StandingRoadmaps;
use crate::coach::turn_reads::TurnReads;
use crate::words::StepWords;

// New words for a step, each part whole, and new subtasks at the end of its checklist.
pub struct UpdateNode<'c> {
    tree: &'c str,
    step: &'c str,
    label: Option<&'c str>,
    description: Option<&'c str>,
    links: Option<Vec<Link>>,
    subtasks: Option<Vec<&'c str>>,
}

impl<'c> UpdateNode<'c> {
    pub fn new(input: CallInput<'c>) -> Result<UpdateNode<'c>, CoachRefusal> {
        let links = input.optional_links("links")?;
        let links = links.map(|links| {
            let trimmed = links.into_iter().map(|link| {
                let url = link.url().trim().to_owned();
                link.with_url(url)
            });
            trimmed.collect()
        });

        Ok(UpdateNode {
            tree: input.text("treeId")?,
            step: input.text("nodeId")?,
            label: input.optional_text("label")?,
            description: input.optional_text("description")?,
            links,
            subtasks: input.optional_texts("subtasks")?,
        })
    }

    // Words are replaced whole, so none are that the turn has not read as they stand.
    pub fn answer(
        &self,
        roadmaps: &StandingRoadmaps,
        about: Option<TreeId>,
        reads: &TurnReads,
    ) -> Result<CoachWrite, CoachRefusal> {
        let roadmap = roadmaps.writable(self.tree, about, &[self.step])?;
        let refused = |code| CoachRefusal::naming(code, self.step);
        let says_words = self.label.is_some() || self.description.is_some() || self.links.is_some();
        if !says_words && self.subtasks.is_none() {
            return Err(refused(RefusalCode::InvalidInput));
        }

        let links = self.links.as_deref().unwrap_or_default();
        let subtasks = self.subtasks.as_deref().unwrap_or_default();
        let sent = SentTexts::default().with_label(self.label).with_description(self.description);
        if let Some(code) = sent.with_links(links).with_subtasks(subtasks).refusal() {
            return Err(refused(code));
        }
        if links.len() > Links::MAX_LINKS {
            return Err(refused(RefusalCode::OverLimit));
        }
        if roadmap.is_full_for(0, 0, subtasks.len()) {
            return Err(CoachRefusal::naming(RefusalCode::OverLimit, self.tree));
        }

        let step = roadmap.step(self.step)?;
        if links.iter().any(|link| Links::shown_url(link.url()).is_none()) {
            return Err(refused(RefusalCode::AddressNotAllowed));
        }
        let words = self.words().ok_or(refused(RefusalCode::InvalidInput))?;
        if words.changes(Some(step)).is_empty() && subtasks.is_empty() {
            return Err(refused(RefusalCode::NoChange));
        }
        if reads.replaces_unread(
            roadmap.tree(),
            step,
            self.description,
            self.links.as_deref(),
        ) {
            return Err(refused(RefusalCode::NotRead));
        }

        let subtasks = subtasks.iter().filter_map(|label| SubtaskLabel::new(label).ok());
        let write = StepWrite::Change {
            step: step.id().clone(),
            words,
            subtasks: subtasks.collect(),
        };
        Ok(CoachWrite::new(roadmap.tree(), write))
    }

    fn words(&self) -> Option<StepWords> {
        let words = StepWords::default();
        let words = match self.label {
            Some(label) => words.with_label(label).ok()?,
            None => words,
        };
        let words = match self.description {
            Some(description) => words.with_description(description).ok()?,
            None => words,
        };

        match &self.links {
            Some(links) => words.with_links(links.clone()).ok(),
            None => Some(words),
        }
    }
}
