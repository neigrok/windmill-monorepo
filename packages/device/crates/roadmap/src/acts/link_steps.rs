use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::errors::Capacity;
use product_roadmap::ids::TreeId;
use product_roadmap::reads::graph::FollowGraph;
use product_roadmap::records::EdgeKey;
use product_roadmap::roadmap::Roadmap;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::{ActError, Refusal};
use crate::held_step::HeldStep;
use crate::landing::LandingNote;
use crate::reading::RoadmapReading;

// Lets one step follow another, or no more.
#[derive(Clone)]
pub struct LinkSteps {
    tree: TreeId,
    link: EdgeKey,
    is_linked: bool,
}

impl LinkSteps {
    pub fn new(tree: TreeId, link: EdgeKey, is_linked: bool) -> LinkSteps {
        LinkSteps {
            tree,
            link,
            is_linked,
        }
    }

    pub fn decision(
        &self,
        roadmap: &Roadmap,
        from: &HeldStep,
        to: &HeldStep,
        note: LandingNote,
    ) -> Result<Decision<()>, ActError> {
        to.refuse_unknown()?;

        match self.is_linked {
            true => {
                from.refuse_unknown()?;
                self.joined(roadmap, note)
            }
            false => self.parted(roadmap),
        }
    }

    fn joined(&self, roadmap: &Roadmap, note: LandingNote) -> Result<Decision<()>, ActError> {
        let from = self.link.from();
        let to = self.link.to();
        if roadmap.has_edge(from, to) {
            return Ok(Decision::new((), None));
        }

        let after = FollowGraph::new(roadmap, &[]).after(to);
        if from == to || after.iter().any(|step| step.id() == from) {
            return Err(Refusal::ClosesLoop(from.clone()).into());
        }
        let room = roadmap.refuse_growth(Capacity::Edges, roadmap.present_edges() + 1);
        room.map_err(|_| Refusal::Full(Capacity::Edges))?;

        let names = roadmap.step(from).map(|step| (from.clone(), step.label().to_owned()));
        let note = note.with_made(vec![], vec![self.link.clone()], names.into_iter().collect());

        let edge = DrawnRecord::edge_id(&self.link)?;
        let draft = Draft::new()
            .retiring(DrawnRecord::EDGE, &edge)
            .with(RecordWrite::put(DrawnRecord::EDGE, edge, true))
            .with_device_row(&LandingNote::key(self.tree), Some(note.row()));
        Ok(Decision::new(
            (),
            Some((RoadmapScope::Tree(self.tree), draft)),
        ))
    }

    // A step followed through one that was deleted is followed by the links from that one, and they go.
    fn parted(&self, roadmap: &Roadmap) -> Result<Decision<()>, ActError> {
        let graph = FollowGraph::new(roadmap, &[]);
        let followed = graph.followed(self.link.to());
        let Some(followed) = followed.iter().find(|step| step.step().id() == self.link.from())
        else {
            return Ok(Decision::new((), None));
        };

        let mut draft = Draft::new();
        for &from in followed.linked_from() {
            let edge = DrawnRecord::edge_id(&EdgeKey::new(from.clone(), self.link.to().clone()))?;
            draft = draft.with(RecordWrite::put(DrawnRecord::EDGE, edge, false));
        }
        Ok(Decision::new(
            (),
            Some((RoadmapScope::Tree(self.tree), draft)),
        ))
    }
}

impl RoadmapAct for LinkSteps {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let roadmap = reading.steps(self.tree)?;
        let from = reading.step(self.tree, self.link.from())?;
        let to = reading.step(self.tree, self.link.to())?;
        let note = reading.note(self.tree)?;

        self.decision(&roadmap, &from, &to, note)
    }
}
