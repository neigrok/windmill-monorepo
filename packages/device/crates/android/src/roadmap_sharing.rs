use std::sync::Arc;

use device_app::device::Device as PhoneApp;
use product_roadmap::addresses::AppOrigin;
use product_roadmap::ids::StepId;
use product_roadmap::records::Visibility;

use crate::device::Device;
use crate::roadmap::{HeldRoadmap, RoadmapAnswerOut};
use crate::turn::FailureOut;

#[uniffi::export]
impl Device {
    // Whether everybody who has its link can see it, or its owner alone.
    pub fn share_roadmap(&self, roadmap: Arc<HeldRoadmap>, is_public: bool) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.set_visibility", || {
            let visibility = match is_public {
                true => Visibility::Public,
                false => Visibility::Private,
            };

            Some(self.0.set_visibility(roadmap.held(), visibility))
        })
    }
}

#[uniffi::export]
impl HeldRoadmap {
    // None of one that a step owns, which is seen by whoever sees the roadmap of that step.
    pub fn sharing(&self) -> Result<Option<RoadmapSharingOut>, FailureOut> {
        FailureOut::or_read("roadmap.sharing", || {
            let roadmap = self.held().shown();
            let sharing = roadmap.sharing().filter(|sharing| sharing.is_at_top())?;

            Some(RoadmapSharingOut {
                link: roadmap.link(None, &AppOrigin::new(PhoneApp::APP_ORIGIN)),
                is_heard: sharing.is_heard(),
                has_subtrees: sharing.has_subtrees(),
            })
        })
    }

    // Where others open one of its steps. None where only the owner can.
    pub fn step_link(&self, step: String) -> Result<Option<String>, FailureOut> {
        FailureOut::or_read("roadmap.step_link", || {
            let step = StepId::new(&step).ok()?;

            self.held().shown().link(Some(&step), &AppOrigin::new(PhoneApp::APP_ORIGIN))
        })
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "RoadmapSharing")]
pub struct RoadmapSharingOut {
    // None while only its owner can see it.
    pub link: Option<String>,
    // Whether the account was heard to hold that too. Until then the link does what it did before.
    pub is_heard: bool,
    // The roadmaps that its steps own are seen with it.
    pub has_subtrees: bool,
}
