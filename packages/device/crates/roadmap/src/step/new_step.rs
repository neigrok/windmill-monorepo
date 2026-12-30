use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::{Hue, Link};

use crate::step::draft::{DraftLine, LineTarget, StepDraft, Typed};

// A step that is still to be made, with what was chosen of its places so far: its kind, the steps on both of its sides, the roadmap it opens and its links.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewStep {
    id: StepId,
    hue: Hue,
    requires: Vec<StepId>,
    opens: Vec<StepId>,
    roadmap: Option<TreeId>,
    links: Vec<Link>,
}

impl NewStep {
    // As on the iPhone, whose form begins with it.
    pub const HUE: Hue = Hue::Sky;

    pub fn new(id: StepId) -> NewStep {
        NewStep {
            id,
            hue: NewStep::HUE,
            requires: Vec::new(),
            opens: Vec::new(),
            roadmap: None,
            links: Vec::new(),
        }
    }

    pub fn with_hue(self, hue: Hue) -> NewStep {
        NewStep { hue, ..self }
    }

    pub fn with_requires(self, requires: Vec<StepId>) -> NewStep {
        NewStep { requires, ..self }
    }

    pub fn with_opens(self, opens: Vec<StepId>) -> NewStep {
        NewStep { opens, ..self }
    }

    pub fn with_roadmap(self, roadmap: Option<TreeId>) -> NewStep {
        NewStep { roadmap, ..self }
    }

    pub fn with_links(self, links: Vec<Link>) -> NewStep {
        NewStep { links, ..self }
    }

    pub fn id(&self) -> &StepId {
        &self.id
    }

    pub fn hue(&self) -> Hue {
        self.hue
    }

    pub fn requires(&self) -> &[StepId] {
        &self.requires
    }

    pub fn opens(&self) -> &[StepId] {
        &self.opens
    }

    pub fn roadmap(&self) -> Option<TreeId> {
        self.roadmap
    }

    pub fn links(&self) -> &[Link] {
        &self.links
    }

    // What a person typed of it, its links among that. The kind and the places that they chose are no words.
    pub fn draft(&self, name: &str, description: &str) -> StepDraft {
        let typed = |text: &str| {
            let is_blank = text.trim().is_empty();
            (!is_blank).then(|| Typed::new(text.to_owned(), String::new()))
        };
        let links = self.links.iter().flat_map(|link| [link.label(), link.url()]);
        let links = links.filter_map(typed).map(|words| DraftLine::new(LineTarget::NewLink, words));

        StepDraft::default()
            .with_new(true)
            .with_name(typed(name))
            .with_description(typed(description))
            .with_waiting(links.collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_typed_of_a_step_is_its_texts_and_those_of_its_links() {
        let step = NewStep::new(StepId::new("new-step").unwrap());
        assert!(step.draft(" ", "\n").is_empty());

        let first = Link::new(
            "https://example.com/one".to_owned(),
            "First page".to_owned(),
        );
        let second = Link::new("https://example.com/two".to_owned(), String::new());
        let draft = step.with_links(vec![first, second]).draft("New task", "");
        assert_eq!(
            draft.words(),
            [
                "New task",
                "First page",
                "https://example.com/one",
                "https://example.com/two",
            ]
        );
    }
}
