use std::collections::{BTreeMap, BTreeSet};

use crate::ids::StepId;
use crate::records::EdgeKey;
use crate::values::TreeTitle;
use crate::written_plan::kinds::PlanKind;
use crate::written_plan::plan::{PlanStep, WrittenPlan};
use crate::written_plan::text::PlanText;

// A plan as a roadmap of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planting {
    title: String,
    // None where they are those every roadmap is born with.
    kinds: Option<Vec<PlanKind>>,
    steps: Vec<PlanStep>,
}

impl Planting {
    pub fn new(title: String, kinds: Option<Vec<PlanKind>>, steps: Vec<PlanStep>) -> Planting {
        Planting {
            title,
            kinds,
            steps,
        }
    }

    // Under the name a person typed, or the plan's own. A plan without either makes no roadmap.
    pub fn planned(plan: &WrittenPlan, typed_name: &str) -> Option<Planting> {
        let typed = typed_name.replace('\0', "");
        let name = PlanText::new(&typed).trimmed().clipped(TreeTitle::MAX_CHARS);
        if name.is_empty() && !plan.has_name() {
            return None;
        }

        let mut steps = plan.steps().to_vec();
        if let Some(first) = steps.first_mut() {
            let named = first.clone().with_icon(PlanStep::FIRST_ICON);
            *first = match name.is_empty() || plan.is_file() {
                true => named,
                false => named.with_label(name.clone()),
            };
        }

        let title = match name.is_empty() {
            true => plan.title().to_owned(),
            false => name,
        };
        Some(Planting::new(
            title,
            Planting::own_kinds(plan.kinds()),
            steps,
        ))
    }

    fn own_kinds(kinds: &[PlanKind]) -> Option<Vec<PlanKind>> {
        let genesis = PlanKind::genesis();
        let is_genesis = |(kind, born): (&PlanKind, &PlanKind)| {
            kind.hue() == born.hue()
                && kind.label() == born.label()
                && kind.description() == born.description()
        };
        let is_as_born = kinds.len() == genesis.len() && kinds.iter().zip(&genesis).all(is_genesis);

        (!kinds.is_empty() && !is_as_born).then(|| kinds.to_vec())
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn kinds(&self) -> Option<&[PlanKind]> {
        self.kinds.as_deref()
    }

    pub fn steps(&self) -> &[PlanStep] {
        &self.steps
    }

    pub fn links(&self) -> Vec<EdgeKey> {
        let links = self.steps.iter();
        links
            .filter_map(|step| Some(EdgeKey::new(step.follows()?.clone(), step.key().clone())))
            .collect()
    }
}

// Steps brought into a roadmap that stands, each that follows none of the others under one step of it, or first beside its first ones.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Graft {
    steps: Vec<PlanStep>,
    links: Vec<EdgeKey>,
    under: Option<StepId>,
    kinds: Vec<PlanKind>,
}

impl Graft {
    pub fn new(steps: Vec<PlanStep>, links: Vec<EdgeKey>, under: Option<StepId>) -> Graft {
        Graft {
            steps,
            links,
            under,
            kinds: Vec::new(),
        }
    }

    // The kinds the plan adds to the roadmap's own.
    pub fn with_kinds(self, kinds: Vec<PlanKind>) -> Graft {
        Graft { kinds, ..self }
    }

    // Without the step that only stood for a name the plan never had, and no key one of a step the roadmap ever held. None where nothing lands.
    pub fn pasted(
        plan: &WrittenPlan,
        under: Option<StepId>,
        held: &BTreeSet<StepId>,
        legend: &[PlanKind],
    ) -> Option<Graft> {
        let nameless = plan.steps().first().filter(|_| !plan.has_name()).map(PlanStep::key);
        let landing = plan.steps().iter().filter(|step| Some(step.key()) != nameless);

        let mut keys: BTreeMap<&StepId, StepId> = BTreeMap::new();
        let mut taken = held.clone();
        let mut steps = Vec::new();
        let mut links = Vec::new();
        for step in landing {
            let mut key = step.key().clone();
            let mut count = 2;
            while !taken.insert(key.clone()) {
                let Ok(counted) = StepId::new(&format!("{}-{count}", step.key().as_str())) else {
                    unreachable!("a slug and its counts hold the step id caps");
                };
                key = counted;
                count += 1;
            }

            if let Some(followed) = step.follows().and_then(|followed| keys.get(followed)) {
                links.push(EdgeKey::new(followed.clone(), key.clone()));
            }
            steps.push(step.clone().with_key(key.clone()).with_follows(None).with_icon(""));
            keys.insert(step.key(), key);
        }
        if steps.is_empty() {
            return None;
        }

        let is_added = |kind: &&PlanKind| !legend.iter().any(|held| held.id() == kind.id());
        let added = plan.kinds().iter().filter(is_added).cloned().collect();
        Some(Graft::new(steps, links, under).with_kinds(added))
    }

    pub fn steps(&self) -> &[PlanStep] {
        &self.steps
    }

    // Those between two steps of it.
    pub fn links(&self) -> &[EdgeKey] {
        &self.links
    }

    pub fn under(&self) -> Option<&StepId> {
        self.under.as_ref()
    }

    pub fn kinds(&self) -> &[PlanKind] {
        &self.kinds
    }

    // Every link it makes, those from the step it lands under too.
    pub fn whole_links(&self) -> Vec<EdgeKey> {
        let led: BTreeSet<&StepId> = self.links.iter().map(EdgeKey::to).collect();
        let first = self.steps.iter().filter(|step| !led.contains(step.key()));
        let under =
            first.filter_map(|step| Some(EdgeKey::new(self.under.clone()?, step.key().clone())));

        under.chain(self.links.iter().cloned()).collect()
    }
}
