use device_kit::service_call::{CallMethod, ServiceAnswer, ServiceCall};
use device_kit::syncing::awaits::Awaits;
use product_roadmap::ids::TreeId;
use product_roadmap::records::Meta;
use sync_core::json::{Json, ObjectBuilder};

// What the phone knows of a roadmap that somebody else shows, once it follows it by its address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SharedRoadmap {
    // None of a title where its owner gave it none.
    Readable { title: Option<String> },
    OnItsWay(Awaits),
    // Nobody shows one at that address, or its owner no longer does.
    Missing,
}

impl SharedRoadmap {
    pub fn new(meta: Option<&Meta>, is_pulled: bool, awaits: Awaits) -> SharedRoadmap {
        match meta {
            Some(meta) => SharedRoadmap::Readable {
                title: Some(meta.title().to_owned()).filter(|title| !title.is_empty()),
            },
            None if is_pulled => SharedRoadmap::Missing,
            None => SharedRoadmap::OnItsWay(awaits),
        }
    }
}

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
    fn a_roadmap_is_missing_only_once_all_of_its_first_answer_is_here_without_it() {
        let titled = Meta::new("Big roadmap".to_owned());
        let untitled = Meta::new(String::new());

        let shown = [
            (Some(&titled), false),
            (Some(&untitled), true),
            (None, false),
            (None, true),
        ];
        assert_eq!(
            shown.map(|(meta, is_pulled)| SharedRoadmap::new(meta, is_pulled, Awaits::Network)),
            [
                SharedRoadmap::Readable {
                    title: Some("Big roadmap".to_owned())
                },
                SharedRoadmap::Readable { title: None },
                SharedRoadmap::OnItsWay(Awaits::Network),
                SharedRoadmap::Missing,
            ]
        );
    }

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
                ForkEnd::Refused,
                ForkEnd::Refused,
                ForkEnd::Unknown,
                ForkEnd::Unknown,
                ForkEnd::Unknown,
            ]
        );
    }
}
