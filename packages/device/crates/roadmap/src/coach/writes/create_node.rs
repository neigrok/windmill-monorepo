use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::Hue;

use crate::coach::coach_write::{CoachWrite, StepWrite};
use crate::coach::input::CallInput;
use crate::coach::refusal::{CoachRefusal, RefusalCode};
use crate::coach::sent_texts::SentTexts;
use crate::coach::standing::StandingRoadmaps;
use crate::words::StepWords;

// A new step after those named, of a kind the legend shows.
pub struct CreateNode<'c> {
    tree: &'c str,
    label: &'c str,
    description: Option<&'c str>,
    kind: Option<&'c str>,
    prerequisites: Vec<&'c str>,
}

impl<'c> CreateNode<'c> {
    pub fn new(input: CallInput<'c>) -> Result<CreateNode<'c>, CoachRefusal> {
        Ok(CreateNode {
            tree: input.text("treeId")?,
            label: input.text("label")?,
            description: input.optional_text("description")?,
            kind: input.optional_text("kind")?,
            prerequisites: input.optional_ids("prerequisites")?.unwrap_or_default(),
        })
    }

    pub fn answer(
        &self,
        roadmaps: &StandingRoadmaps,
        about: Option<TreeId>,
    ) -> Result<CoachWrite, CoachRefusal> {
        let roadmap = roadmaps.writable(self.tree, about, &self.prerequisites)?;

        let sent = SentTexts::default().with_label(Some(self.label));
        if let Some(code) = sent.with_description(self.description).refusal() {
            return Err(CoachRefusal::new(code));
        }
        if roadmap.is_full_for(1, self.prerequisites.len(), 0) {
            return Err(CoachRefusal::naming(RefusalCode::OverLimit, self.tree));
        }

        let prerequisites =
            self.prerequisites.iter().map(|step| Ok(roadmap.step(step)?.id().clone()));
        let prerequisites = prerequisites.collect::<Result<Vec<StepId>, CoachRefusal>>()?;
        let color = match self.kind {
            None => Hue::UNNAMED,
            Some(named) => {
                let kinds = roadmap.kinds().into_iter();
                let worn = kinds.map(|kind| (kind.id(), kind.hue()));
                let worn = worn.into_iter().find(|(id, _)| id.as_str() == named);
                worn.ok_or(CoachRefusal::naming(RefusalCode::UnknownKind, named))?.1
            }
        };

        let malformed = |_| CoachRefusal::new(RefusalCode::InvalidInput);
        let words = StepWords::default().with_label(self.label).map_err(malformed)?;
        let words = match self.description.filter(|description| !description.is_empty()) {
            Some(description) => words.with_description(description).map_err(malformed)?,
            None => words,
        };
        let write = StepWrite::Create {
            words: words.with_color(color),
            prerequisites,
        };
        Ok(CoachWrite::new(roadmap.tree(), write))
    }
}
