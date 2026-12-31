use std::sync::Arc;

use device_gym::coach::link_call::LinkCall;
use device_gym::workout_link::{LinkTrouble, WorkoutLink};
use device_kit::service_call::ServiceAnswer;
use product_gym::ids::WorkoutId;

use crate::door_call::DoorCall;
use crate::events::{ApiFailure, ApiOperation};
use crate::workout::EpochOut;

// The call that makes the link of a workout, or answers the one that still opens it. None of what is no workout's id.
#[uniffi::export]
pub fn workout_link_call(workout: String) -> Option<Arc<DoorCall>> {
    let workout = WorkoutId::new(&workout).ok()?;

    Some(Arc::new(DoorCall::from(&LinkCall::Make(workout))))
}

// The call that ends it.
#[uniffi::export]
pub fn revoke_workout_link_call(workout: String) -> Option<Arc<DoorCall>> {
    let workout = WorkoutId::new(&workout).ok()?;

    Some(Arc::new(DoorCall::from(&LinkCall::End(workout))))
}

impl From<&LinkCall> for DoorCall {
    fn from(link: &LinkCall) -> Self {
        let operation = match link {
            LinkCall::Make(_) => ApiOperation::ShareWorkout,
            LinkCall::End(_) => ApiOperation::RevokeWorkoutLink,
        };

        DoorCall::new(link.request(), operation)
    }
}

// What anybody reads one workout by. It is no record, since nothing may print its address.
#[derive(uniffi::Object)]
pub struct HeldWorkoutLink(WorkoutLink);

#[uniffi::export]
impl HeldWorkoutLink {
    pub fn address(&self) -> String {
        self.0.url().to_owned()
    }

    pub fn ends_at_ms(&self) -> i64 {
        EpochOut::millis(self.0.ends_at())
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "HeardLink")]
pub struct HeardLinkOut {
    pub end: LinkEndOut,
    pub failure: Option<ApiFailure>,
}

impl HeardLinkOut {
    fn new(answer: ServiceAnswer<'_>, end: Result<LinkEndOut, LinkTrouble>) -> HeardLinkOut {
        match end {
            Ok(end) => HeardLinkOut { end, failure: None },
            Err(why) => HeardLinkOut {
                end: LinkEndOut::NotDone { why: why.into() },
                failure: Some(answer.fault().into()),
            },
        }
    }
}

// What came of a link that was asked for, or of its end.
#[derive(uniffi::Enum)]
#[uniffi(name = "LinkEnd")]
pub enum LinkEndOut {
    Made { link: Arc<HeldWorkoutLink> },
    Revoked,
    NotDone { why: LinkTroubleOut },
}

#[derive(uniffi::Enum)]
#[uniffi(name = "LinkTrouble")]
pub enum LinkTroubleOut {
    SignedOut,
    NoWorkout,
    NoConnection,
    Failed,
}

impl From<LinkTrouble> for LinkTroubleOut {
    fn from(trouble: LinkTrouble) -> Self {
        match trouble {
            LinkTrouble::SignedOut => LinkTroubleOut::SignedOut,
            LinkTrouble::NoWorkout => LinkTroubleOut::NoWorkout,
            LinkTrouble::NoConnection => LinkTroubleOut::NoConnection,
            LinkTrouble::Failed => LinkTroubleOut::Failed,
        }
    }
}

#[uniffi::export]
pub fn hear_workout_link(status: Option<u16>, body: Vec<u8>) -> HeardLinkOut {
    let answer = ServiceAnswer::new(status.map(|status| (status, body.as_slice())));
    let made = WorkoutLink::heard(answer).map(|link| LinkEndOut::Made {
        link: Arc::new(HeldWorkoutLink(link)),
    });

    HeardLinkOut::new(answer, made)
}

#[uniffi::export]
pub fn hear_workout_link_revoked(status: Option<u16>, body: Vec<u8>) -> HeardLinkOut {
    let answer = ServiceAnswer::new(status.map(|status| (status, body.as_slice())));
    let revoked = WorkoutLink::heard_revoked(answer).map(|()| LinkEndOut::Revoked);

    HeardLinkOut::new(answer, revoked)
}
