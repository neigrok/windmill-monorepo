use device_kit::service_call::{CallMethod, ServiceAnswer, ServiceCall};
use product_roadmap::ids::TreeId;
use sync_core::json::{Json, ObjectBuilder};

// A copy of a roadmap that somebody shows, asked of the service. The phone names the copy before it is made, and the call by it: so asked for once more after an answer was lost, it is made once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ForkCall {
    source: TreeId,
    copy: TreeId,
}

impl ForkCall {
    pub fn new(source: TreeId, copy: TreeId) -> ForkCall {
        ForkCall { source, copy }
    }

    pub fn request(self) -> ServiceCall {
        let copy = self.copy.text();
        let named = ObjectBuilder::new().str("id", &copy).str("requestId", &copy).object();

        let path = format!("/v1/trees/{}/fork", self.source.text());
        ServiceCall::new(CallMethod::Post, &path).with_body(&named)
    }
}

// What became of a copy that was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForkEnd {
    // The service has made it, under the name it answers.
    Made(TreeId),
    // It takes the credential no more.
    SignedOut,
    // There is no such roadmap, or none that this account may read.
    NoSource,
    // It makes none under that name, so one asked for again needs a name of its own.
    Refused,
    // Nobody knows whether it is made, and the same call may be sent again.
    Unknown,
}

impl ForkEnd {
    pub fn heard(answer: ServiceAnswer<'_>) -> ForkEnd {
        let made = answer.done(201).and_then(|answered| {
            let copy = answered.get("data")?.get("id").and_then(Json::as_str)?;
            TreeId::new(copy).ok()
        });
        if let Some(made) = made {
            return ForkEnd::Made(made);
        }
        if answer.is_refused(404, "no-source") {
            return ForkEnd::NoSource;
        }

        match answer.status() {
            Some(401) => ForkEnd::SignedOut,
            // One that is asked too often is told to wait.
            Some(408 | 429) => ForkEnd::Unknown,
            Some(400..=499) => ForkEnd::Refused,
            Some(_) | None => ForkEnd::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_is_asked_for_by_its_own_name_and_a_refusal_alone_uses_that_up() {
        let source = TreeId::new("t_0000000000000001").unwrap();
        let copy = TreeId::new("t_0000000000000002").unwrap();

        let call = ForkCall::new(source, copy).request();
        assert_eq!(call.method(), CallMethod::Post);
        assert_eq!(call.path(), "/v1/trees/t_0000000000000001/fork");
        assert_eq!(
            call.body(),
            Some(r#"{"id":"t_0000000000000002","requestId":"t_0000000000000002"}"#)
        );

        let heard = |status: u16, body: &str| {
            ForkEnd::heard(ServiceAnswer::new(Some((status, body.as_bytes()))))
        };
        let ends = [
            heard(201, r#"{"data":{"id":"t_0000000000000002"}}"#),
            heard(201, r#"{"data":{"id":"t_0000000000000003"}}"#),
            heard(201, "a page of the network's"),
            heard(401, r#"{"code":"unauthenticated"}"#),
            heard(404, r#"{"code":"no-source"}"#),
            heard(404, ""),
            heard(409, r#"{"code":"source-moved"}"#),
            heard(429, ""),
            heard(503, r#"{"code":"busy"}"#),
            ForkEnd::heard(ServiceAnswer::new(None)),
        ];
        assert_eq!(
            ends,
            [
                ForkEnd::Made(copy),
                ForkEnd::Made(TreeId::new("t_0000000000000003").unwrap()),
                ForkEnd::Unknown,
                ForkEnd::SignedOut,
                ForkEnd::NoSource,
                ForkEnd::Refused,
                ForkEnd::Refused,
                ForkEnd::Unknown,
                ForkEnd::Unknown,
                ForkEnd::Unknown,
            ]
        );
    }
}
