use device_kit::draft::Draft;
use product_roadmap::ids::{KindId, StepId, TreeId};
use product_roadmap::roadmap::Roadmap;
use product_roadmap::written_plan::imported::Graft;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, IdMint, RoadmapAct};
use crate::acts::planted_kinds::PlantedKinds;
use crate::acts::planted_steps::PlantedSteps;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::ActError;
use crate::landing::LandingNote;
use crate::made_note::MadeNote;
use crate::reading::RoadmapReading;

// Steps brought into a roadmap that stands, under one of its steps or beside its first ones, with their marks and the kinds that are new to it.
#[derive(Clone)]
pub struct ImportSteps {
    tree: TreeId,
    graft: Graft,
}

impl ImportSteps {
    pub fn new(tree: TreeId, graft: Graft) -> ImportSteps {
        ImportSteps { tree, graft }
    }

    // The ids are for the kinds and the steps it brings, in their order, and those of the steps are what it makes.
    pub fn decision(
        &self,
        kinds: &[KindId],
        steps: Vec<StepId>,
        roadmap: &Roadmap,
        landing: LandingNote,
        made: MadeNote,
    ) -> Result<Decision<Vec<StepId>>, ActError> {
        let brought: Vec<_> =
            self.graft.kinds().iter().cloned().zip(kinds.iter().cloned()).collect();
        let kinds = PlantedKinds::new(&brought, roadmap)?;
        let planted = PlantedSteps::new(
            self.graft.steps(),
            self.graft.links(),
            &steps,
            self.graft.under(),
            roadmap,
        )?;

        let landing = planted.noted(landing);
        let parts = planted.into_parts(self.tree, kinds.written(Draft::new()), brought.len());

        // What an earlier act left goes first. Where the store does not take that, nothing is pasted, and whoever pasted is told.
        let mut made = made.with_left(parts);
        let first = made.next_part().map(|(scope, draft)| {
            let key = LandingNote::key(self.tree);
            (scope, draft.with_device_row(&key, Some(landing.row())))
        });
        Ok(Decision::new(steps, first).with_note(made))
    }
}

impl RoadmapAct for ImportSteps {
    type Made = Vec<StepId>;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<Vec<StepId>>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        if let Some(under) = self.graft.under() {
            reading.step(self.tree, under)?.refuse_unknown()?;
        }
        let roadmap = reading.steps(self.tree)?;
        let landing = reading.note(self.tree)?;
        let made = reading.made_note(self.tree)?;

        let mint = IdMint::new(RoadmapScope::Tree(self.tree), DrawnRecord::KIND);
        let kinds = self.graft.kinds().iter();
        let kinds = kinds.map(|_| mint.id(desk, |id| KindId::new(id).ok()));
        let kinds: Vec<KindId> = kinds.collect::<Result<_, _>>()?;

        let mint = IdMint::new(RoadmapScope::Tree(self.tree), DrawnRecord::STEP);
        let steps = self.graft.steps().iter();
        let steps = steps.map(|_| mint.id(desk, |id| StepId::new(id).ok()));
        let steps: Vec<StepId> = steps.collect::<Result<_, _>>()?;

        self.decision(&kinds, steps, &roadmap, landing, made)
    }
}
