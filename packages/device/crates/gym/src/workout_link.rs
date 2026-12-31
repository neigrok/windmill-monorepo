use device_kit::service_call::{CallFault, CallMethod, Secret, ServiceAnswer, ServiceCall};
use product_gym::ids::WorkoutId;
use product_gym::time::EpochMillis;
use sync_core::json::Json;

// What anybody reads one workout by, until it ends. The service makes it and ends it, and the phone keeps none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkoutLink {
    url: Secret,
    token: Secret,
    ends_at: EpochMillis,
}

impl WorkoutLink {
    // A workout has one at a time, so asked for again it is the same one.
    pub fn request(workout: &WorkoutId) -> ServiceCall {
        ServiceCall::new(CallMethod::Post, &WorkoutLink::path(workout))
    }

    // One that has ended already is done with.
    pub fn revocation(workout: &WorkoutId) -> ServiceCall {
        ServiceCall::new(CallMethod::Delete, &WorkoutLink::path(workout))
    }

    pub fn heard(answer: ServiceAnswer<'_>) -> Result<WorkoutLink, LinkTrouble> {
        let made = answer.done(200).and_then(|answered| {
            let text = |member: &str| {
                let text = answered.get(member).and_then(Json::as_str);
                text.filter(|text| !text.is_empty()).map(Secret::new)
            };
            let ends_at = answered.get("expiresAt")?.as_number()?.safe_count()?;

            Some(WorkoutLink {
                url: text("url")?,
                token: text("token")?,
                ends_at: EpochMillis::new(ends_at),
            })
        });

        made.ok_or(LinkTrouble::new(answer))
    }

    pub fn heard_revoked(answer: ServiceAnswer<'_>) -> Result<(), LinkTrouble> {
        match answer.status() {
            Some(204) => Ok(()),
            Some(_) | None => Err(LinkTrouble::new(answer)),
        }
    }

    // Whoever has it reads the workout, so nothing prints it.
    pub fn url(&self) -> &str {
        self.url.as_str()
    }

    pub fn token(&self) -> &str {
        self.token.as_str()
    }

    pub fn ends_at(&self) -> EpochMillis {
        self.ends_at
    }

    fn path(workout: &WorkoutId) -> String {
        format!("/gym/v1/sessions/{}/share", workout.as_str())
    }
}

// Why a link was not made, or not ended. It stands as it did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkTrouble {
    // The service takes the credential no more.
    SignedOut,
    // The account does not hold the workout, or not yet.
    NoWorkout,
    NoConnection,
    Failed,
}

impl LinkTrouble {
    pub fn new(answer: ServiceAnswer<'_>) -> LinkTrouble {
        if answer.is_refused(404, "unknown-record") {
            return LinkTrouble::NoWorkout;
        }
        if answer.status() == Some(401) {
            return LinkTrouble::SignedOut;
        }

        match answer.fault() {
            CallFault::NoAnswer => LinkTrouble::NoConnection,
            CallFault::Refused | CallFault::Unreadable => LinkTrouble::Failed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_is_made_and_ended_by_one_address_and_each_answer_says_why_it_was_not() {
        let workout = WorkoutId::new("workout-1").unwrap();
        let calls = [
            WorkoutLink::request(&workout),
            WorkoutLink::revocation(&workout),
        ];
        let path = "/gym/v1/sessions/workout-1/share";
        assert_eq!(
            calls.each_ref().map(|call| (call.method(), call.path(), call.body())),
            [
                (CallMethod::Post, path, Some("")),
                (CallMethod::Delete, path, None),
            ]
        );

        let answers = [
            Some((
                200,
                r#"{"token":"a","url":"https://windmill.works/#/gym/shared/a","expiresAt":3000}"#,
            )),
            Some((200, r#"{"token":"a","url":"","expiresAt":3000}"#)),
            Some((
                200,
                r#"{"url":"https://windmill.works/#/gym/shared/a","expiresAt":3000}"#,
            )),
            Some((200, "a page of the network's")),
            Some((204, "")),
            Some((401, r#"{"code":"unauthenticated"}"#)),
            Some((404, r#"{"code":"unknown-record"}"#)),
            Some((404, "")),
            Some((429, "")),
            Some((503, r#"{"code":"busy"}"#)),
            None,
        ];
        let answer = |said: &Option<(u16, &'static str)>| {
            ServiceAnswer::new(said.map(|(status, body)| (status, body.as_bytes())))
        };
        let made = answers.each_ref().map(|said| WorkoutLink::heard(answer(said)));
        let link = WorkoutLink {
            url: Secret::new("https://windmill.works/#/gym/shared/a"),
            token: Secret::new("a"),
            ends_at: EpochMillis::new(3000),
        };
        assert_eq!(
            made,
            [
                Ok(link),
                Err(LinkTrouble::Failed),
                Err(LinkTrouble::Failed),
                Err(LinkTrouble::Failed),
                Err(LinkTrouble::Failed),
                Err(LinkTrouble::SignedOut),
                Err(LinkTrouble::NoWorkout),
                Err(LinkTrouble::Failed),
                Err(LinkTrouble::Failed),
                Err(LinkTrouble::Failed),
                Err(LinkTrouble::NoConnection),
            ]
        );

        let ended = answers.each_ref().map(|said| WorkoutLink::heard_revoked(answer(said)).is_ok());
        assert_eq!(ended.iter().position(|&is_ended| is_ended), Some(4));
        assert_eq!(ended.iter().filter(|&&is_ended| is_ended).count(), 1);
    }
}
