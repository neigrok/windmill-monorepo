use std::sync::Arc;

use device_roadmap::landed::{Landed, Meeting};
use product_roadmap::ids::StepId;
use product_roadmap::time::EpochMillis;

use crate::device::Device;
use crate::roadmap::{HeldRoadmap, RoadmapAnswerOut};
use crate::turn::FailureOut;

#[uniffi::export]
impl HeldRoadmap {
    // What of the person's own met what another device did, and they have yet to be told.
    pub fn landed(&self) -> Result<Vec<LandedOut>, FailureOut> {
        FailureOut::or_read("roadmap.landed", || {
            self.held().shown().landed().iter().map(LandedOut::from).collect()
        })
    }
}

#[uniffi::export]
impl Device {
    // They were told of it by now, wherever it stood first. One that came back was linked from none.
    pub fn clear_landed(
        &self,
        roadmap: Arc<HeldRoadmap>,
        step: String,
        linked_from: Vec<String>,
    ) -> RoadmapAnswerOut {
        RoadmapAnswerOut::or_mistaken("roadmap.clear_landed", || {
            let step = StepId::new(&step).ok()?;
            let linked_from: Result<Vec<StepId>, _> =
                linked_from.iter().map(|from| StepId::new(from)).collect();

            Some(self.0.clear_landed(roadmap.held(), step, linked_from.ok()?))
        })
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "LandedStep")]
pub struct LandedOut {
    pub step: String,
    pub name: String,
    pub meeting: MeetingOut,
}

// How it stands otherwise than its person left it.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "Meeting")]
pub enum MeetingOut {
    // The steps it was linked from were deleted elsewhere before that came to the server. `followed` are the names of those it follows now.
    Follows {
        linked_from: Vec<String>,
        removed: Vec<String>,
        followed: Vec<String>,
        // Epoch milliseconds. None where another phone made it.
        made_at: Option<u64>,
    },
    CameBack,
}

impl From<&Landed> for LandedOut {
    fn from(landed: &Landed) -> Self {
        LandedOut {
            step: landed.step().as_str().to_owned(),
            name: landed.name().to_owned(),
            meeting: match landed.meeting() {
                Meeting::Follows {
                    linked_from,
                    removed,
                    followed,
                    made_at,
                } => MeetingOut::Follows {
                    linked_from: linked_from.iter().map(|from| from.as_str().to_owned()).collect(),
                    removed: removed.clone(),
                    followed: followed.clone(),
                    made_at: made_at.map(EpochMillis::millis),
                },
                Meeting::CameBack => MeetingOut::CameBack,
            },
        }
    }
}
