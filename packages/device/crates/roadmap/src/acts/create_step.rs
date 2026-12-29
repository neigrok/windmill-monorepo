use std::collections::BTreeSet;

use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::errors::Capacity;
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::EdgeKey;
use product_roadmap::roadmap::Roadmap;
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, IdMint, RoadmapAct};
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::{ActError, Refusal};
use crate::landing::LandingNote;
use crate::reading::RoadmapReading;
use crate::words::StepWords;

// A step made after others, last of the steps its first prerequisite leads to, or last of the first steps.
#[derive(Clone)]
pub struct CreateStep {
    tree: TreeId,
    words: StepWords,
    prerequisites: Vec<StepId>,
    // The id its surface gave it, to draw it before it is written.
    given: Option<StepId>,
}

impl CreateStep {
    pub fn new(tree: TreeId, words: StepWords, prerequisites: Vec<StepId>) -> CreateStep {
        let mut seen = BTreeSet::new();
        let mut prerequisites = prerequisites;
        prerequisites.retain(|step| seen.insert(step.clone()));

        CreateStep {
            tree,
            words,
            prerequisites,
            given: None,
        }
    }

    pub fn with_id(self, id: StepId) -> CreateStep {
        CreateStep {
            given: Some(id),
            ..self
        }
    }

    // The steps it names, which may be ones the phone knows only to have been there.
    pub fn named(&self) -> Vec<StepId> {
        self.prerequisites.iter().chain(&self.given).cloned().collect()
    }

    // The step and its links are one write. A prerequisite deleted elsewhere is linked all the same.
    pub fn decision(
        &self,
        id: StepId,
        roadmap: &Roadmap,
        spent: &BTreeSet<StepId>,
        note: LandingNote,
    ) -> Result<Decision<StepId>, ActError> {
        let is_known = |step: &StepId| roadmap.step(step).is_some() || spent.contains(step);
        if let Some(unknown) = self.prerequisites.iter().find(|step| !is_known(step)) {
            return Err(Refusal::Gone(unknown.clone()).into());
        }
        if is_known(&id) {
            return Err(Refusal::Taken(id).into());
        }

        let room = roadmap.refuse_growth(Capacity::Steps, roadmap.present_steps() + 1);
        room.map_err(|_| Refusal::Full(Capacity::Steps))?;
        let links = roadmap.present_edges() + self.prerequisites.len();
        let room = roadmap.refuse_growth(Capacity::Edges, links);
        room.map_err(|_| Refusal::Full(Capacity::Edges))?;

        let ord = roadmap.next_step_ord(self.prerequisites.first());
        let made = RecordWrite::create(DrawnRecord::STEP, DrawnRecord::step_id(&id));
        let made = made.with_value("ord", Json::String(ord.as_str().into()));
        let fields = self.words.whole().into_iter();
        let made = fields.fold(made, |made, (field, value)| made.with_value(field, value));

        let mut draft = Draft::new().with(made);
        let mut links = Vec::new();
        for from in &self.prerequisites {
            let link = EdgeKey::new(from.clone(), id.clone());
            let edge = DrawnRecord::edge_id(&link)?;
            draft = draft.retiring(DrawnRecord::EDGE, &edge).with(RecordWrite::put(
                DrawnRecord::EDGE,
                edge,
                true,
            ));
            links.push(link);
        }

        let held = self.prerequisites.iter().filter_map(|from| roadmap.step(from));
        let names = held.map(|step| (step.id().clone(), step.label().to_owned())).collect();
        let note = note.with_made(vec![id.clone()], links, names);
        let draft = draft.with_device_row(&LandingNote::key(self.tree), Some(note.row()));

        Ok(Decision::new(
            id,
            Some((RoadmapScope::Tree(self.tree), draft)),
        ))
    }
}

impl RoadmapAct for CreateStep {
    type Made = StepId;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<StepId>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let roadmap = reading.steps(self.tree)?;
        let spent = reading.spent(self.tree, &self.named())?;
        let note = reading.note(self.tree)?;

        let id = match &self.given {
            Some(given) => given.clone(),
            None => {
                let mint = IdMint::new(RoadmapScope::Tree(self.tree), DrawnRecord::STEP);
                mint.id(desk, |id| StepId::new(id).ok())?
            }
        };

        self.decision(id, &roadmap, &spent, note)
    }
}
