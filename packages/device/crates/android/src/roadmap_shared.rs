use std::sync::Arc;

use device_app::device::Device as PhoneApp;
use device_app::turn::Turn;
use device_kit::service_call::ServiceAnswer;
use device_roadmap::shared_roadmap::{ForkCall, ForkEnd, SharedRoadmap};
use product_roadmap::ids::{StepId, TreeId};

use crate::device::Device;
use crate::door_call::DoorCall;
use crate::events::{ApiFailure, ApiOperation};
use crate::sync::AwaitsOut;
use crate::turn::{FailureOut, TurnOut};

#[uniffi::export]
impl Device {
    // A roadmap that somebody else shows is asked for from now on, until it is let go of as often as it was followed.
    pub fn follow_roadmap(&self, id: String) -> TurnOut {
        match TreeId::new(&id) {
            Ok(tree) => TurnOut::from(&self.0.follow_roadmap(tree)),
            Err(_) => TurnOut::from(&Turn::default()),
        }
    }

    pub fn let_go_of_roadmap(&self, id: String) -> TurnOut {
        match TreeId::new(&id) {
            Ok(tree) => TurnOut::from(&self.0.let_go_of_roadmap(tree)),
            Err(_) => TurnOut::from(&Turn::default()),
        }
    }

    pub fn shared_roadmap(&self, id: String) -> SharedRoadmapReadOut {
        let Ok(tree) = TreeId::new(&id) else {
            return SharedRoadmapReadOut {
                roadmap: Some(SharedRoadmapOut::Missing),
                turn: TurnOut::from(&Turn::default()),
            };
        };

        let (roadmap, turn) = self.0.shared_roadmap(tree);
        SharedRoadmapReadOut {
            roadmap: roadmap.map(SharedRoadmapOut::from),
            turn: TurnOut::from(&turn),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "SharedRoadmapRead")]
pub struct SharedRoadmapReadOut {
    // None where the store could not be read.
    pub roadmap: Option<SharedRoadmapOut>,
    pub turn: TurnOut,
}

// What the phone knows of a roadmap that somebody else shows.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "SharedRoadmap")]
pub enum SharedRoadmapOut {
    Readable { title: Option<String> },
    OnItsWay { awaits: AwaitsOut },
    Missing,
}

impl From<SharedRoadmap> for SharedRoadmapOut {
    fn from(roadmap: SharedRoadmap) -> Self {
        match roadmap {
            SharedRoadmap::Readable { title } => SharedRoadmapOut::Readable { title },
            SharedRoadmap::OnItsWay(awaits) => SharedRoadmapOut::OnItsWay {
                awaits: awaits.into(),
            },
            SharedRoadmap::Missing => SharedRoadmapOut::Missing,
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "RoadmapAddress")]
pub struct RoadmapAddressOut {
    pub roadmap: String,
    pub step: Option<String>,
}

// The roadmap that a pasted address leads to, and none of any other page.
#[uniffi::export]
pub fn roadmap_address(text: String) -> Result<Option<RoadmapAddressOut>, FailureOut> {
    FailureOut::or_read("roadmap.address", || {
        let address = PhoneApp::roadmap_address(&text)?;

        Some(RoadmapAddressOut {
            roadmap: address.tree().text(),
            step: address.step().map(StepId::as_str).map(str::to_owned),
        })
    })
}

// The call that has somebody's roadmap copied, under the name the copy is to have. None where one of the two is no roadmap's.
#[uniffi::export]
pub fn fork_call(source: String, copy: String) -> Option<Arc<DoorCall>> {
    let call = ForkCall::new(TreeId::new(&source).ok()?, TreeId::new(&copy).ok()?);

    Some(Arc::new(DoorCall::new(
        call.request(),
        ApiOperation::ForkRoadmap,
    )))
}

#[derive(uniffi::Record)]
#[uniffi(name = "HeardFork")]
pub struct HeardForkOut {
    pub end: ForkEndOut,
    pub failure: Option<ApiFailure>,
}

// What became of a copy that was asked for.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "ForkEnd")]
pub enum ForkEndOut {
    Made { id: String },
    // The service takes the credential no more.
    SignedOut,
    // It makes none under that name.
    Refused,
    // Nobody knows whether it is made. The same call may be sent again.
    Unknown,
}

impl From<ForkEnd> for ForkEndOut {
    fn from(end: ForkEnd) -> Self {
        match end {
            ForkEnd::Made(copy) => ForkEndOut::Made { id: copy.text() },
            ForkEnd::SignedOut => ForkEndOut::SignedOut,
            ForkEnd::Refused => ForkEndOut::Refused,
            ForkEnd::Unknown => ForkEndOut::Unknown,
        }
    }
}

// What the service answered to a copy asked for under this name. One made under another counts as it is, and is told of.
#[uniffi::export]
pub fn hear_fork(copy: String, status: Option<u16>, body: Vec<u8>) -> HeardForkOut {
    let answer = ServiceAnswer::new(status.map(|status| (status, body.as_slice())));
    let end = ForkEnd::heard(answer);

    HeardForkOut {
        failure: match end {
            ForkEnd::Made(made) => (made.text() != copy).then_some(ApiFailure::Decode),
            ForkEnd::SignedOut | ForkEnd::Refused | ForkEnd::Unknown => Some(answer.fault().into()),
        },
        end: end.into(),
    }
}
