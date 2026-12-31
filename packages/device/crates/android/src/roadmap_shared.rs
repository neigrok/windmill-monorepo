use std::sync::Arc;

use device_app::device::Device as PhoneApp;
use device_app::turn::Turn;
use device_kit::service_call::ServiceAnswer;
use device_roadmap::fork_call::{ForkCall, ForkEnd};
use device_roadmap::owners_progress::OwnersProgress;
use product_roadmap::ids::{StepId, TreeId};

use crate::device::Device;
use crate::door_call::DoorCall;
use crate::events::{ApiFailure, ApiOperation};
use crate::roadmap::RoadmapReadOut;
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

    // As its readers see it, with how far its owner is once the service has said so.
    pub fn shared_roadmap(
        &self,
        id: String,
        progress: Option<Arc<OwnersProgressOut>>,
    ) -> RoadmapReadOut {
        let Ok(tree) = TreeId::new(&id) else {
            return RoadmapReadOut::missing();
        };

        let progress = progress.map(|progress| Arc::clone(&progress.0));
        RoadmapReadOut::from(self.0.shared_roadmap(tree, progress))
    }
}

// How far the owner of a shared roadmap is, for the roadmap to be read with.
#[derive(uniffi::Object)]
#[uniffi(name = "OwnersProgress")]
pub struct OwnersProgressOut(Arc<OwnersProgress>);

// The call that asks how far the owner is. None of what is no roadmap's id.
#[uniffi::export]
pub fn owners_progress_call(roadmap: String) -> Option<Arc<DoorCall>> {
    let tree = TreeId::new(&roadmap).ok()?;

    Some(Arc::new(DoorCall::new(
        OwnersProgress::request(tree),
        ApiOperation::RoadmapProgress,
    )))
}

#[derive(uniffi::Record)]
#[uniffi(name = "HeardProgress")]
pub struct HeardProgressOut {
    // None where nobody said how far the owner is. The steps then say what they were planted with.
    pub progress: Option<Arc<OwnersProgressOut>>,
    pub failure: Option<ApiFailure>,
}

#[uniffi::export]
pub fn hear_owners_progress(status: Option<u16>, body: Vec<u8>) -> HeardProgressOut {
    let answer = ServiceAnswer::new(status.map(|status| (status, body.as_slice())));
    let progress = OwnersProgress::heard(answer);

    HeardProgressOut {
        failure: match &progress {
            Some(progress) => (!progress.is_whole()).then_some(ApiFailure::Decode),
            None => Some(answer.fault().into()),
        },
        progress: progress.map(|progress| Arc::new(OwnersProgressOut(Arc::new(progress)))),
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
    // There is no such roadmap, or none that this account may read.
    NoSource,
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
            ForkEnd::NoSource => ForkEndOut::NoSource,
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
            ForkEnd::SignedOut | ForkEnd::NoSource | ForkEnd::Refused | ForkEnd::Unknown => {
                Some(answer.fault().into())
            }
        },
        end: end.into(),
    }
}
