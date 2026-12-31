use std::collections::BTreeSet;
use std::slice;

use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::errors::{Capacity, TextError};
use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::reads::graph::FollowGraph;
use product_roadmap::records::EdgeKey;
use product_roadmap::roadmap::Roadmap;
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, IdMint, RoadmapAct};
use crate::acts::point_step::PointStep;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::{ActError, Refusal, WordsError};
use crate::landing::LandingNote;
use crate::reading::RoadmapReading;
use crate::step::draft::StepDrafts;
use crate::step::typed_step::TypedStep;
use crate::words::StepWords;

// A step made after others, last of the steps its first prerequisite leads to, or last of the first steps. It may be put before others too, and open a roadmap from the start.
#[derive(Clone)]
pub struct CreateStep {
    tree: TreeId,
    words: StepWords,
    prerequisites: Vec<StepId>,
    followers: Vec<StepId>,
    opens: Option<TreeId>,
    // The id its surface gave it, to draw it before it is written.
    given: Option<StepId>,
}

impl CreateStep {
    // One that was typed in a form. What is written among its links and is none of them yet is no part of it.
    pub fn typed(tree: TreeId, typed: &TypedStep) -> Result<CreateStep, Refusal> {
        let refused = |error| Refusal::Step { place: 0, error };
        let name = typed.name().trim();
        if name.is_empty() {
            return Err(refused(WordsError::Label(TextError::Blank)));
        }

        let step = typed.step();
        let words =
            StepWords::default().with_color(step.hue()).with_label(name).map_err(refused)?;
        let words = words.with_description(typed.description()).map_err(refused)?;
        let words = words.with_links(step.links().to_vec()).map_err(refused)?;
        Ok(CreateStep::new(tree, words, step.requires().to_vec())
            .with_followers(step.opens().to_vec())
            .opening(step.roadmap())
            .with_id(step.id().clone()))
    }

    pub fn new(tree: TreeId, words: StepWords, prerequisites: Vec<StepId>) -> CreateStep {
        CreateStep {
            tree,
            words,
            prerequisites: CreateStep::each_once(prerequisites),
            followers: Vec::new(),
            opens: None,
            given: None,
        }
    }

    pub fn with_followers(self, followers: Vec<StepId>) -> CreateStep {
        CreateStep {
            followers: CreateStep::each_once(followers),
            ..self
        }
    }

    pub fn opening(self, opens: Option<TreeId>) -> CreateStep {
        CreateStep { opens, ..self }
    }

    pub fn with_id(self, id: StepId) -> CreateStep {
        CreateStep {
            given: Some(id),
            ..self
        }
    }

    fn each_once(steps: Vec<StepId>) -> Vec<StepId> {
        let mut seen = BTreeSet::new();
        let mut steps = steps;
        steps.retain(|step| seen.insert(step.clone()));

        steps
    }

    // The steps it names, which may be ones the phone knows only to have been there.
    pub fn named(&self) -> Vec<StepId> {
        self.prerequisites.iter().chain(&self.followers).chain(&self.given).cloned().collect()
    }

    // The step and its links are one write, and what was kept of its form goes with it. A step deleted elsewhere is linked all the same.
    pub fn decision(
        &self,
        id: StepId,
        roadmap: &Roadmap,
        spent: &BTreeSet<StepId>,
        note: LandingNote,
        drafts: StepDrafts,
    ) -> Result<Decision<StepId>, ActError> {
        let is_known = |step: &StepId| roadmap.step(step).is_some() || spent.contains(step);
        if let Some(unknown) =
            self.prerequisites.iter().chain(&self.followers).find(|step| !is_known(step))
        {
            return Err(Refusal::Gone(unknown.clone()).into());
        }
        if is_known(&id) {
            return Err(Refusal::Taken(id).into());
        }

        let graph = FollowGraph::new(roadmap, &[]);
        let closes_loop = |follower: &&StepId| {
            graph.after(follower).iter().any(|step| self.prerequisites.contains(step.id()))
        };
        if let Some(follower) = self.followers.iter().find(closes_loop) {
            return Err(Refusal::ClosesLoop(follower.clone()).into());
        }

        let room = roadmap.refuse_growth(Capacity::Steps, roadmap.present_steps() + 1);
        room.map_err(|_| Refusal::Full(Capacity::Steps))?;
        let links = roadmap.present_edges() + self.prerequisites.len() + self.followers.len();
        let room = roadmap.refuse_growth(Capacity::Edges, links);
        room.map_err(|_| Refusal::Full(Capacity::Edges))?;

        let ord = roadmap.next_step_ord(self.prerequisites.first());
        let made = RecordWrite::create(DrawnRecord::STEP, DrawnRecord::step_id(&id));
        let made = made.with_value("ord", Json::String(ord.as_str().into()));
        let fields = self.words.whole().into_iter();
        let made = fields.fold(made, |made, (field, value)| made.with_value(field, value));

        let mut draft = Draft::new().with(made);
        let leading = self.prerequisites.iter().map(|from| EdgeKey::new(from.clone(), id.clone()));
        let following = self.followers.iter().map(|to| EdgeKey::new(id.clone(), to.clone()));
        let links: Vec<EdgeKey> = leading.chain(following).collect();
        for link in &links {
            let edge = DrawnRecord::edge_id(link)?;
            draft = draft.retiring(DrawnRecord::EDGE, &edge).with(RecordWrite::put(
                DrawnRecord::EDGE,
                edge,
                true,
            ));
        }

        let held = self.prerequisites.iter().filter_map(|from| roadmap.step(from));
        let held = held.map(|step| (step.id().clone(), step.label().to_owned()));
        let own = self.words.label().filter(|_| !self.followers.is_empty());
        let own = own.map(|label| (id.clone(), label.as_str().to_owned()));
        let names = held.chain(own).collect();
        let note = note.with_made(vec![id.clone()], links, names);
        let draft = draft.with_device_row(&LandingNote::key(self.tree), Some(note.row()));

        let left = drafts.clone().without_steps(slice::from_ref(&id));
        let draft = match left == drafts {
            true => draft,
            false => draft.with_device_row(&StepDrafts::key(self.tree), left.row()),
        };

        Ok(Decision::new(
            id,
            Some((RoadmapScope::Tree(self.tree), draft)),
        ))
    }
}

impl RoadmapAct for CreateStep {
    type Made = StepId;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<StepId>, ActError> {
        let id = match &self.given {
            Some(given) => given.clone(),
            None => {
                let mint = IdMint::new(RoadmapScope::Tree(self.tree), DrawnRecord::STEP);
                mint.id(desk, |id| StepId::new(id).ok())?
            }
        };

        let mut reading = RoadmapReading::new(desk.store())?;
        let roadmap = reading.steps(self.tree)?;
        let spent = reading.spent(self.tree, &self.named())?;
        let note = reading.note(self.tree)?;
        let drafts = reading.drafts(self.tree)?;

        let decision = self.decision(id.clone(), &roadmap, &spent, note, drafts)?;
        let Some(opens) = self.opens else {
            return Ok(decision);
        };

        // The store takes one scope at a time, so the way into the other roadmap is left for the next write.
        let pointing = PointStep::new(self.tree, id, Some(opens));
        pointing.refuse_target(&reading.around(self.tree, &BTreeSet::from([opens]))?)?;
        let left = reading.made_note(self.tree)?.with_left(vec![pointing.written()]);
        Ok(decision.with_note(left))
    }
}
