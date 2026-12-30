use device_kit::draft::{Draft, RecordWrite};
use product_roadmap::folders::Folders;
use product_roadmap::ids::{FolderId, KindId, StepId, TreeId};
use product_roadmap::records::Tree;
use product_roadmap::roadmap::Roadmap;
use product_roadmap::values::TreeTitle;
use product_roadmap::written_plan::imported::Planting;
use product_roadmap::written_plan::kinds::PlanKind;
use sync_core::id::RecordId;
use sync_core::json::Json;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, IdMint, RoadmapAct};
use crate::acts::planted_kinds::PlantedKinds;
use crate::acts::planted_steps::PlantedSteps;
use crate::drawn::{DrawnRecord, RoadmapScope};
use crate::errors::{ActError, Refusal};
use crate::made_note::MadeNote;
use crate::reading::RoadmapReading;

// A roadmap with its name, its kinds and its first steps. Its record is written first, and the rest of it once that stands.
#[derive(Clone)]
pub struct CreateRoadmap {
    planting: Planting,
    // The id its surface was given before, so that asked for twice it is made once.
    given: Option<TreeId>,
    folder: Option<FolderId>,
}

impl CreateRoadmap {
    pub fn new(planting: Planting) -> CreateRoadmap {
        CreateRoadmap {
            planting,
            given: None,
            folder: None,
        }
    }

    pub fn with_id(self, id: TreeId) -> CreateRoadmap {
        CreateRoadmap {
            given: Some(id),
            ..self
        }
    }

    pub fn in_folder(self, folder: Option<FolderId>) -> CreateRoadmap {
        CreateRoadmap { folder, ..self }
    }

    pub fn refuse_gone_folder(&self, folders: &Folders) -> Result<(), Refusal> {
        if let Some(folder) = self.folder {
            folders.held(folder)?;
        }

        Ok(())
    }

    // One that was deleted keeps its id.
    pub fn refuse_taken(&self, trees: &[Tree]) -> Result<(), Refusal> {
        match self.given.filter(|given| trees.iter().any(|tree| tree.id() == *given)) {
            Some(taken) => Err(Refusal::TakenRoadmap(taken)),
            None => Ok(()),
        }
    }

    // The ids are for the kinds and the steps it brings, in their order. The kinds every roadmap is born with have theirs.
    pub fn decision(
        &self,
        tree: TreeId,
        kinds: &[KindId],
        steps: &[StepId],
    ) -> Result<Decision<TreeId>, ActError> {
        let title = TreeTitle::new(self.planting.title()).map_err(Refusal::Title)?;
        let title = Json::String(title.as_str().into());
        let named = RecordWrite::new(DrawnRecord::META, DrawnRecord::META);
        let begun = Draft::new().with(named.with_value("title", title));

        let legend: Vec<(PlanKind, KindId)> = match self.planting.kinds() {
            Some(own) => own.iter().cloned().zip(kinds.iter().cloned()).collect(),
            None => {
                let born = PlanKind::genesis().into_iter();
                born.map(|kind| (kind.clone(), kind.id().clone())).collect()
            }
        };
        let empty = Roadmap::empty(tree);
        let kinds = PlantedKinds::new(&legend, &empty)?;

        let links = self.planting.links();
        let planted = PlantedSteps::new(self.planting.steps(), &links, steps, None, &empty)?;
        let left = planted.into_parts(tree, kinds.written(begun), 1 + legend.len());

        let entry = RecordWrite::create(DrawnRecord::TREE, RecordId::named(&tree.text()));
        let entry = match self.folder {
            Some(folder) => entry.with_value("folder", Json::String(folder.text().into())),
            None => entry,
        };
        let written = (RoadmapScope::Account, Draft::new().with(entry));
        let note = MadeNote::new(tree).made_here().with_left(left);
        Ok(Decision::new(tree, Some(written)).with_note(note))
    }
}

impl RoadmapAct for CreateRoadmap {
    type Made = TreeId;

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<TreeId>, ActError> {
        self.refuse_gone_folder(&RoadmapReading::new(desk.store())?.folders()?)?;

        let tree = match self.given {
            Some(given) => {
                self.refuse_taken(&RoadmapReading::new(desk.store())?.every_tree()?)?;
                given
            }
            None => {
                let mint = IdMint::new(RoadmapScope::Account, DrawnRecord::TREE);
                mint.id(desk, |id| TreeId::new(id).ok())?
            }
        };

        let mint = IdMint::new(RoadmapScope::Tree(tree), DrawnRecord::KIND);
        let kinds = self.planting.kinds().unwrap_or_default().iter();
        let kinds = kinds.map(|_| mint.id(desk, |id| KindId::new(id).ok()));
        let kinds: Vec<KindId> = kinds.collect::<Result<_, _>>()?;

        let mint = IdMint::new(RoadmapScope::Tree(tree), DrawnRecord::STEP);
        let steps = self.planting.steps().iter();
        let steps = steps.map(|_| mint.id(desk, |id| StepId::new(id).ok()));
        let steps: Vec<StepId> = steps.collect::<Result<_, _>>()?;

        self.decision(tree, &kinds, &steps)
    }
}
