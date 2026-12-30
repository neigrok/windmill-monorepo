use std::sync::Arc;

use device_roadmap::roadmap_report::RoadmapReport;
use product_roadmap::ids::TreeId;

use crate::door_call::DoorCall;
use crate::events::ApiOperation;

// The call that tells us about a roadmap. None of what is no roadmap's id, and where more was written than a report holds.
#[uniffi::export]
pub fn roadmap_report_call(roadmap: String, words: String) -> Option<Arc<DoorCall>> {
    let report = RoadmapReport::new(TreeId::new(&roadmap).ok()?, &words)?;

    Some(Arc::new(DoorCall::new(
        report.request(),
        ApiOperation::Report,
    )))
}

// How many letters a person may add to one, as a field counts them.
#[uniffi::export]
pub fn longest_roadmap_report() -> u32 {
    RoadmapReport::MOST_LETTERS
}
