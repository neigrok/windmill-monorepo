use product_roadmap::ids::{KindId, StepId, TreeId};
use product_roadmap::reads::legend::{Legend, LegendEntry};
use product_roadmap::records::{Hue, Link};
use product_roadmap::typed_address::TypedAddress;
use product_roadmap::values::Links;
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::input::CallInput;
use crate::coach::refusal::{CoachRefusal, RefusalCode};
use crate::coach::sent_texts::SentTexts;
use crate::coach::standing::StandingRoadmaps;
use crate::coach::standing_roadmap::StandingRoadmap;

// A field of the New step form that Coach may fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormField {
    Label,
    Description,
    Kind,
    Requires,
    Opens,
    Links,
}

impl FormField {
    // In the order of the form's rows.
    pub fn all() -> [FormField; 6] {
        [
            FormField::Label,
            FormField::Description,
            FormField::Kind,
            FormField::Requires,
            FormField::Opens,
            FormField::Links,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            FormField::Label => "label",
            FormField::Description => "description",
            FormField::Kind => "kind",
            FormField::Requires => "requires",
            FormField::Opens => "opens",
            FormField::Links => "links",
        }
    }
}

// What a person has chosen of a step in the New step form, before their Create writes it.
#[derive(Clone, PartialEq, Eq)]
pub struct StepForm {
    tree: TreeId,
    // The id the new step takes.
    step: StepId,
    label: String,
    description: String,
    color: Hue,
    requires: Vec<StepId>,
    opens: Vec<StepId>,
    links: Vec<Link>,
}

impl StepForm {
    pub fn new(tree: TreeId, step: StepId, color: Hue) -> StepForm {
        StepForm {
            tree,
            step,
            label: String::new(),
            description: String::new(),
            color,
            requires: Vec::new(),
            opens: Vec::new(),
            links: Vec::new(),
        }
    }

    pub fn with_label(self, label: String) -> StepForm {
        StepForm { label, ..self }
    }

    pub fn with_description(self, description: String) -> StepForm {
        StepForm {
            description,
            ..self
        }
    }

    pub fn with_color(self, color: Hue) -> StepForm {
        StepForm { color, ..self }
    }

    pub fn with_requires(self, requires: Vec<StepId>) -> StepForm {
        StepForm { requires, ..self }
    }

    pub fn with_opens(self, opens: Vec<StepId>) -> StepForm {
        StepForm { opens, ..self }
    }

    pub fn with_links(self, links: Vec<Link>) -> StepForm {
        StepForm { links, ..self }
    }

    pub fn json(&self) -> Json {
        let ids = |steps: &[StepId]| {
            let ids = steps.iter().map(|step| Json::String(step.as_str().into()));
            Json::Array(ids.collect())
        };
        let links = self.links.iter().map(|link| {
            ObjectBuilder::new().str("url", link.url()).str("label", link.label()).object()
        });

        ObjectBuilder::new()
            .str("step", self.step.as_str())
            .str("label", &self.label)
            .str("description", &self.description)
            .str("color", self.color.name())
            .json("requires", ids(&self.requires))
            .json("opens", ids(&self.opens))
            .json("links", Json::Array(links.collect()))
            .object()
    }

    // The first step chosen that would have the new one wait on itself: one it requires that is, or comes after, one it opens.
    fn closing_step(&self, roadmap: &StandingRoadmap<'_>) -> Option<&StepId> {
        self.requires.iter().find(|required| {
            self.opens.iter().any(|opened| {
                let after = roadmap.graph().after(opened);
                opened == *required || after.iter().any(|after| after.id() == *required)
            })
        })
    }

    fn changed_fields(&self, before: &StepForm) -> Vec<FormField> {
        let changed = [
            (FormField::Label, self.label != before.label),
            (
                FormField::Description,
                self.description != before.description,
            ),
            (FormField::Kind, self.color != before.color),
            (FormField::Requires, self.requires != before.requires),
            (FormField::Opens, self.opens != before.opens),
            (FormField::Links, self.links != before.links),
        ];

        changed.into_iter().filter(|(_, is_changed)| *is_changed).map(|(field, _)| field).collect()
    }
}

// A form as a call left it, and the fields whose value that changed.
pub struct FilledForm {
    form: StepForm,
    filled: Vec<FormField>,
}

impl FilledForm {
    pub fn form(&self) -> &StepForm {
        &self.form
    }

    pub fn filled(&self) -> &[FormField] {
        &self.filled
    }

    pub fn result(&self) -> Json {
        let filled = self.filled.iter().map(|field| Json::String(field.name().into()));

        ObjectBuilder::new().json("filled", Json::Array(filled.collect())).object()
    }
}

// Fills the open form as the person's own hand would, and writes nothing to the roadmap: their Create does.
pub struct DraftStep<'c> {
    tree: &'c str,
    label: Option<&'c str>,
    description: Option<&'c str>,
    kind: Option<&'c str>,
    requires: Option<Vec<&'c str>>,
    opens: Option<Vec<&'c str>>,
    links: Option<Vec<Link>>,
}

impl<'c> DraftStep<'c> {
    pub fn new(input: CallInput<'c>) -> Result<DraftStep<'c>, CoachRefusal> {
        Ok(DraftStep {
            tree: input.text("treeId")?,
            label: input.optional_text("label")?,
            description: input.optional_text("description")?,
            kind: input.optional_text("kind")?,
            requires: input.optional_ids("requires")?,
            opens: input.optional_ids("opens")?,
            links: input.optional_links("links")?,
        })
    }

    // None is the form where it has closed.
    pub fn answer(
        &self,
        roadmaps: &StandingRoadmaps,
        form: Option<&StepForm>,
    ) -> Result<FilledForm, CoachRefusal> {
        let refused = |code| Err(CoachRefusal::new(code));
        let form = form.ok_or(CoachRefusal::new(RefusalCode::NoDraft))?;
        let requires = self.requires.as_deref().unwrap_or_default();
        let opens = self.opens.as_deref().unwrap_or_default();
        let named = [requires, opens].concat();
        let roadmap = roadmaps.writable(self.tree, Some(form.tree), &named)?;

        let is_blank = self.label.is_some_and(|label| label.trim().is_empty());
        if self.names_nothing() || is_blank {
            return refused(RefusalCode::InvalidInput);
        }
        let links = self.links.as_deref().unwrap_or_default();
        let stored = links.iter().map(|link| {
            let address = TypedAddress::new(link.url())?;
            Some(Link::new(
                address.text().to_owned(),
                link.label().to_owned(),
            ))
        });
        let stored: Vec<Option<Link>> = stored.collect();
        // One that is no address is measured by nothing but its label.
        let measured = stored.iter().zip(links).map(|(stored, sent)| {
            stored.clone().unwrap_or(Link::new(String::new(), sent.label().to_owned()))
        });
        let measured: Vec<Link> = measured.collect();
        let sent = SentTexts::default().with_label(self.label).with_description(self.description);
        if let Some(code) = sent.with_links(&measured).refusal() {
            return refused(code);
        }
        if links.len() > Links::MAX_LINKS {
            return refused(RefusalCode::OverLimit);
        }
        let stored: Option<Vec<Link>> = stored.into_iter().collect();
        let stored = stored.ok_or(CoachRefusal::new(RefusalCode::AddressNotAllowed))?;

        let color = match self.kind {
            Some(named) => Some(DraftStep::hue(&roadmap, named)?),
            None => None,
        };
        let steps = named.iter().map(|step| {
            let shown = roadmap.step(step)?.id();
            let is_own = *shown == form.step;
            let unknown = CoachRefusal::naming(RefusalCode::UnknownStep, step);
            (!is_own).then(|| shown.clone()).ok_or(unknown)
        });
        let mut steps = steps.collect::<Result<Vec<StepId>, CoachRefusal>>()?;
        let opened = steps.split_off(requires.len());

        let filled = StepForm {
            tree: form.tree,
            step: form.step.clone(),
            label: self.label.unwrap_or(&form.label).to_owned(),
            description: self.description.unwrap_or(&form.description).to_owned(),
            color: color.unwrap_or(form.color),
            requires: self.requires.as_ref().map_or(form.requires.clone(), |_| steps),
            opens: self.opens.as_ref().map_or(form.opens.clone(), |_| opened),
            links: self.links.as_ref().map_or(form.links.clone(), |_| stored),
        };
        if let Some(closing) = filled.closing_step(&roadmap) {
            return Err(CoachRefusal::naming(
                RefusalCode::ClosesCycle,
                closing.as_str(),
            ));
        }

        let changed = filled.changed_fields(form);
        if changed.is_empty() {
            return refused(RefusalCode::NoChange);
        }
        Ok(FilledForm {
            form: filled,
            filled: changed,
        })
    }

    fn names_nothing(&self) -> bool {
        self.label.is_none()
            && self.description.is_none()
            && self.kind.is_none()
            && self.requires.is_none()
            && self.opens.is_none()
            && self.links.is_none()
    }

    // The colour of a choice of the form's Kind list: a named kind by its id, and any other by the name of its hue.
    fn hue(roadmap: &StandingRoadmap<'_>, named: &str) -> Result<Hue, CoachRefusal> {
        let choices = Legend::new(roadmap.roadmap()).choices().into_iter();
        let mut choices = choices
            .filter(|choice| choice.kind().map_or(choice.hue().name(), KindId::as_str) == named);

        let chosen = choices.next().map(LegendEntry::hue);
        chosen.ok_or(CoachRefusal::naming(RefusalCode::UnknownKind, named))
    }
}
