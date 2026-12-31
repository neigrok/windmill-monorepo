use device_kit::service_call::{CallFault, ServiceAnswer, ServiceCall};
use product_gym::ids::WorkoutId;
use sync_core::json::{Json, ObjectBuilder};

use crate::coach::input::CallInput;
use crate::coach::refusal::CoachRefusal;
use crate::workout_link::WorkoutLink;

// Coach's call for a link to a workout, or for its end, which the gym's service alone can answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkCall {
    Make(WorkoutId),
    End(WorkoutId),
}

impl LinkCall {
    pub fn making(input: CallInput<'_>) -> Result<LinkCall, CoachRefusal> {
        LinkCall::workout(input).map(LinkCall::Make)
    }

    pub fn ending(input: CallInput<'_>) -> Result<LinkCall, CoachRefusal> {
        LinkCall::workout(input).map(LinkCall::End)
    }

    pub fn request(&self) -> ServiceCall {
        match self {
            LinkCall::Make(workout) => WorkoutLink::request(workout),
            LinkCall::End(workout) => WorkoutLink::revocation(workout),
        }
    }

    // What the model reads of it, which holds an address only where the service gave one.
    pub fn heard(&self, answer: ServiceAnswer<'_>) -> Result<Json, CallFault> {
        let told = match self {
            LinkCall::Make(_) => WorkoutLink::heard(answer).map(|link| {
                ObjectBuilder::new()
                    .str("url", link.url())
                    .str("token", link.token())
                    .count("expiresAt", link.ends_at().millis())
                    .object()
            }),
            LinkCall::End(workout) => WorkoutLink::heard_revoked(answer).map(|()| {
                ObjectBuilder::new()
                    .bool("revoked", true)
                    .str("sessionId", workout.as_str())
                    .object()
            }),
        };

        told.map_err(|_| answer.fault())
    }

    // Whatever no workout can be called is no workout of the account's.
    fn workout(input: CallInput<'_>) -> Result<WorkoutId, CoachRefusal> {
        let sent = input.text("sessionId")?;

        WorkoutId::new(sent).map_err(|_| CoachRefusal::Refused)
    }
}
