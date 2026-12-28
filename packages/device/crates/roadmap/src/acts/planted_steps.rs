use std::collections::{BTreeMap, BTreeSet};

use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::errors::Capacity;
use product_roadmap::ids::{FracKey, StepId, TreeId};
use product_roadmap::records::{EdgeKey, Link, MarkStatus};
use product_roadmap::roadmap::Roadmap;
use product_roadmap::written_plan::placement::Placement;
use product_roadmap::written_plan::plan::PlanStep;
use sync_core::id::RecordId;
use sync_core::json::Json;

use crate::acts::scope_parts::ScopeParts;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::{ActError, Refusal, WordsError};
use crate::landing::LandingNote;
use crate::words::StepWords;

// A step with the links that lead to it, which are written together or not at all.
struct PlantedStep {
    write: RecordWrite,
    links: Vec<RecordId>,
}

impl PlantedStep {
    fn new(
        id: &StepId,
        words: &StepWords,
        ord: &FracKey,
        follows: &[EdgeKey],
    ) -> Result<PlantedStep, ActError> {
        let mut fields = words.whole();
        fields.push(("ord", Json::String(ord.as_str().into())));

        let write = RecordWrite::create(DrawnRecord::STEP, DrawnRecord::step_id(id));
        let write = fields.into_iter().fold(write, |write, (field, value)| {
            write.with_value(field, value)
        });
        let links = follows.iter().map(DrawnRecord::edge_id);
        Ok(PlantedStep {
            write,
            links: links.collect::<Result<_, _>>()?,
        })
    }
}

// Steps brought in at once, each after those it follows, under ids of their own.
pub struct PlantedSteps {
    steps: Vec<PlantedStep>,
    ids: Vec<StepId>,
    links: Vec<EdgeKey>,
    // Of each step a link comes from, once.
    names: Vec<(StepId, String)>,
    done: Vec<StepId>,
}

impl PlantedSteps {
    // The ids are the steps' own, in the order they come. One that follows no other of them follows the step they land under, or stands last of the first steps.
    pub fn new(
        steps: &[PlanStep],
        links: &[EdgeKey],
        minted: &[StepId],
        under: Option<&StepId>,
        roadmap: &Roadmap,
    ) -> Result<PlantedSteps, ActError> {
        let placement = Placement::new(steps, links);
        let placement = placement.map_err(|link| Refusal::Loop { link: link.0 })?;
        let ids: BTreeMap<&StepId, &StepId> = steps.iter().map(PlanStep::key).zip(minted).collect();
        let id = |step: &PlanStep| match ids.get(step.key()) {
            Some(&id) => id,
            None => unreachable!("each step brought is given an id"),
        };
        let grown = roadmap.present_steps() + steps.len();
        let room = roadmap.refuse_growth(Capacity::Steps, grown);
        room.map_err(|_| Refusal::Full(Capacity::Steps))?;

        let mut planted = PlantedSteps {
            steps: Vec::with_capacity(steps.len()),
            ids: Vec::with_capacity(steps.len()),
            links: Vec::new(),
            names: Vec::new(),
            done: steps.iter().filter(|step| step.is_done()).map(|step| id(step).clone()).collect(),
        };
        let mut last_ords: BTreeMap<Option<&StepId>, FracKey> = BTreeMap::new();
        let mut named = BTreeSet::new();
        for placed in placement.steps() {
            let brought = placed.follows().iter();
            let mut follows: Vec<(&StepId, Option<&str>)> =
                brought.map(|step| (id(step), Some(step.label()))).collect();
            if let Some(under) = under.filter(|_| follows.is_empty()) {
                follows.push((under, roadmap.step(under).map(|step| step.label())));
            }

            let first = follows.first().map(|&(from, _)| from);
            let ord = match last_ords.get(&first) {
                Some(last) => FracKey::after(Some(last)),
                None if first == under => roadmap.next_step_ord(under),
                None => FracKey::after(None),
            };
            let words = PlantedSteps::words(placed.step());
            let words = words.map_err(|error| Refusal::Step {
                place: placed.place(),
                error,
            })?;
            let made = id(placed.step());
            let leading: Vec<EdgeKey> =
                follows.iter().map(|&(from, _)| EdgeKey::new(from.clone(), made.clone())).collect();
            planted.steps.push(PlantedStep::new(made, &words, &ord, &leading)?);
            planted.ids.push(made.clone());
            planted.links.extend(leading);
            last_ords.insert(first, ord);

            for (from, name) in follows {
                if named.insert(from) {
                    planted.names.extend(name.map(|name| (from.clone(), name.to_owned())));
                }
            }
        }

        let grown = roadmap.present_edges() + planted.links.len();
        let room = roadmap.refuse_growth(Capacity::Edges, grown);
        room.map_err(|_| Refusal::Full(Capacity::Edges))?;
        Ok(planted)
    }

    fn words(step: &PlanStep) -> Result<StepWords, WordsError> {
        let links = step.addresses().iter();
        let links = links.map(|url| Link::new(url.clone(), String::new())).collect();

        StepWords::default()
            .with_color(step.hue())
            .with_label(step.label())?
            .with_icon(step.icon())?
            .with_description(step.description().unwrap_or_default())?
            .with_links(links)
    }

    // The phone's note of the roadmap with all of them.
    pub fn noted(&self, note: LandingNote) -> LandingNote {
        note.with_made(self.ids.clone(), self.links.clone(), self.names.clone())
    }

    // In as many parts as the server takes them in, never none: the first goes on with a draft of so many records, and the marks come last.
    pub fn into_parts(
        self,
        tree: TreeId,
        begun: Draft,
        records: usize,
    ) -> Vec<(RoadmapScope, Draft)> {
        let begun = ScopeParts::new(RoadmapScope::Tree(tree), begun, records);
        let steps = self.steps.into_iter();
        let steps = steps.fold(begun, |parts, step| {
            parts.with(vec![step.write], step.links)
        });

        let marks = ScopeParts::new(RoadmapScope::Overlay(tree), Draft::new(), 0);
        let marks = self.done.iter().fold(marks, |parts, step| {
            let mark = DrawnRecord::marking(step, MarkStatus::Complete, false);
            parts.with(vec![mark], Vec::new())
        });
        let marks = marks.into_parts().into_iter().filter(|(_, draft)| !draft.is_empty());
        steps.into_parts().into_iter().chain(marks).collect()
    }
}
