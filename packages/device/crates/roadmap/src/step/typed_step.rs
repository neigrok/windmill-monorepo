use product_roadmap::ids::StepId;
use product_roadmap::roadmap::Roadmap;

use crate::step::draft::{DraftLine, LineTarget, StepDraft, Typed};
use crate::step::new_step::NewStep;

// A step as a person left its form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypedStep {
    step: NewStep,
    name: String,
    description: String,
    // What is written in the list of its links and is none of them yet.
    line: String,
}

impl TypedStep {
    pub fn new(step: NewStep, name: String, description: String) -> TypedStep {
        TypedStep {
            step,
            name,
            description,
            line: String::new(),
        }
    }

    pub fn with_line(self, line: String) -> TypedStep {
        TypedStep { line, ..self }
    }

    // None of a draft of a step that stands.
    pub fn from_draft(draft: &StepDraft) -> Option<TypedStep> {
        let text = |typed: Option<&Typed>| typed.map(|typed| typed.text().to_owned());

        Some(TypedStep {
            step: draft.new_step()?.clone(),
            name: text(draft.name()).unwrap_or_default(),
            description: text(draft.description()).unwrap_or_default(),
            line: text(draft.line().map(DraftLine::words)).unwrap_or_default(),
        })
    }

    pub fn step(&self) -> &NewStep {
        &self.step
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn line(&self) -> &str {
        &self.line
    }

    // The form as it opens once more: a step that has no name takes the one that was looked for, and the one whose menu asked for it stands before it too.
    pub fn begun(self, name: &str, after: Option<StepId>, roadmap: &Roadmap) -> TypedStep {
        let step = self.step.standing_in(roadmap);
        let after = after.filter(|after| !step.requires().contains(after));
        let requires = step.requires().iter().cloned().chain(after).collect();

        let is_nameless = self.name.trim().is_empty();
        TypedStep {
            step: step.with_requires(requires),
            name: if is_nameless {
                name.to_owned()
            } else {
                self.name
            },
            ..self
        }
    }

    // What the phone keeps of it until it is made.
    pub fn draft(&self) -> StepDraft {
        let typed = |text: &str| {
            let is_blank = text.trim().is_empty();
            (!is_blank).then(|| Typed::new(text.to_owned(), String::new()))
        };

        StepDraft::default()
            .with_new_step(Some(self.step.clone()))
            .with_name(typed(&self.name))
            .with_description(typed(&self.description))
            .with_line(typed(&self.line).map(|line| DraftLine::new(LineTarget::NewLink, line)))
    }
}

#[cfg(test)]
mod tests {
    use product_roadmap::ids::TreeId;
    use product_roadmap::records::{Hue, Link};

    use super::*;

    #[test]
    fn what_was_typed_of_a_step_is_its_texts_and_those_of_its_links() {
        let step = NewStep::new(StepId::new("new-step").unwrap());
        let typed = |step: &NewStep, name: &str, description: &str| {
            TypedStep::new(step.clone(), name.to_owned(), description.to_owned())
        };
        assert!(typed(&step, " ", "\n").draft().is_empty());

        let first = Link::new(
            "https://example.com/one".to_owned(),
            "First page".to_owned(),
        );
        let second = Link::new("https://example.com/two".to_owned(), String::new());
        let step = step.with_links(vec![first, second]);
        let draft = typed(&step, "New task", "").with_line("example.com/thr".to_owned()).draft();
        assert_eq!(
            draft.words(),
            [
                "New task",
                "First page",
                "https://example.com/one",
                "https://example.com/two",
                "example.com/thr",
            ]
        );
    }

    #[test]
    fn a_kind_a_step_after_it_or_a_roadmap_is_kept_without_a_word_and_the_step_before_it_is_not() {
        let id = |id: &str| StepId::new(id).unwrap();
        let blank = NewStep::new(id("new-step"));
        let kept =
            |step: NewStep| !TypedStep::new(step, String::new(), String::new()).draft().is_empty();

        assert!(!kept(blank.clone()));
        assert!(!kept(blank.clone().with_requires(vec![id("big-task")])));
        assert!(kept(blank.clone().with_hue(Hue::Plum)));
        assert!(kept(blank.clone().with_opens(vec![id("big-task")])));
        let roadmap = TreeId::new("t_00000000000000ff").unwrap();
        assert!(kept(blank.with_roadmap(Some(roadmap))));
    }
}
