use product_roadmap::ids::{StepId, TreeId};
use product_roadmap::records::{Life, Step};
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::standing::{RoadmapCopy, StandingRoadmaps};

// What only the phone can tell of where a conversation started: its roadmap, and the step it was opened from.
pub struct Setting {
    about: Option<TreeId>,
    step: Option<StepId>,
}

impl Setting {
    pub fn new(about: Option<TreeId>, step: Option<StepId>) -> Setting {
        Setting { about, step }
    }

    // None of a conversation about all of the person's roadmaps, which has nothing to name.
    pub fn json(&self, roadmaps: &StandingRoadmaps) -> Option<Json> {
        let tree = self.about?;
        let copy = roadmaps.copy(tree);
        let roadmap = ObjectBuilder::new()
            .str("id", &tree.text())
            .str_or_null("title", copy.and_then(RoadmapCopy::title))
            .bool("yours", copy.is_some_and(RoadmapCopy::is_own))
            .object();
        let setting = ObjectBuilder::new().json("roadmap", roadmap);

        let held = roadmaps.account().roadmap(tree);
        let step = self.step.as_ref().and_then(|step| held?.step(step));
        let Some(step) = step.filter(|step| step.present()) else {
            return Some(setting.object());
        };
        let named = ObjectBuilder::new().str("id", step.id().as_str());
        let named = named.str("label", Step::label(step)).object();
        Some(setting.json("step", named).object())
    }
}
