use std::collections::BTreeMap;

use device_kit::draft::Draft;
use product_roadmap::ids::{StepId, TreeId};
use sync_replica::model::notice::ReadNotice;
use sync_replica_sqlite::function::WritingDesk;

use crate::acts::act::{Decision, RoadmapAct};
use crate::drawn::RoadmapScope;
use crate::errors::ActError;
use crate::reading::RoadmapReading;
use crate::set_aside::changes::Source;
use crate::step::draft::StepDrafts;

// Takes from the phone what a person gave up of the words no roadmap holds, all of it in one write.
#[derive(Clone)]
pub struct DiscardSetAside {
    refusals: Vec<ReadNotice>,
    drafts: BTreeMap<TreeId, Vec<StepId>>,
}

impl DiscardSetAside {
    pub fn new(sources: Vec<Source>) -> DiscardSetAside {
        let mut refusals = Vec::new();
        let mut drafts: BTreeMap<TreeId, Vec<StepId>> = BTreeMap::new();
        for source in sources {
            match source {
                Source::Refusal(read) => refusals.push(read),
                Source::Draft { tree, step } => drafts.entry(tree).or_default().push(step),
            }
        }

        DiscardSetAside { refusals, drafts }
    }
}

impl RoadmapAct for DiscardSetAside {
    type Made = ();

    fn decide(self, desk: &mut WritingDesk<'_, '_>) -> Result<Decision<()>, ActError> {
        let mut reading = RoadmapReading::new(desk.store())?;
        let mut draft = Draft::new().letting_go(&self.refusals);
        for (tree, steps) in &self.drafts {
            let left = reading.drafts(*tree)?.without_steps(steps);
            draft = draft.with_device_row(&StepDrafts::key(*tree), left.row());
        }

        let written = (!draft.is_empty()).then_some((RoadmapScope::Account, draft));
        Ok(Decision::new((), written))
    }
}
