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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roadmap::RoadmapEndOut;
    use crate::testing::{Folder, open_roadmap};

    #[test]
    fn a_roadmap_and_its_steps_have_links_for_as_long_as_everybody_may_see_them() {
        let folder = Folder::new("sharing");
        let id = "t_000000000000000a";
        folder.plant_roadmap(id, &["big"], &[]);
        let device = folder.device();
        let links = || {
            let roadmap = open_roadmap(&device, id);
            let sharing = roadmap.sharing().unwrap().unwrap();
            (sharing.link, roadmap.step_link("big".to_owned()).unwrap())
        };
        let share = |is_public: bool| {
            let shared = device.share_roadmap(open_roadmap(&device, id), is_public);
            assert!(matches!(shared.end, RoadmapEndOut::Done { .. }));
        };
        assert_eq!(links(), (None, None));

        share(true);
        let link = "https://windmill.works/t/t_000000000000000a".to_owned();
        let step_link = format!("{link}#?step=big");
        assert_eq!(links(), (Some(link), Some(step_link)));

        share(false);
        assert_eq!(links(), (None, None));
    }

    #[test]
    fn a_roadmap_that_a_step_owns_is_shared_with_the_one_above_it_alone() {
        let folder = Folder::new("sharing_owned");
        let home = "t_000000000000000a";
        let owned = "t_000000000000000b";
        folder.plant_roadmap(home, &["big"], &[]);
        folder.plant_owned_roadmap(owned, home, "big");
        let device = folder.device();

        let above = open_roadmap(&device, home).sharing().unwrap().unwrap();
        assert!(above.has_subtrees);
        assert_eq!(open_roadmap(&device, owned).sharing().unwrap(), None);
    }
}
