use device_kit::service_call::{CallFault, CallMethod, ServiceAnswer, ServiceCall};
use product_roadmap::ids::TreeId;
use product_roadmap::time::EpochMillis;
use sync_core::json::Json;

// A roadmap by which the person who made it is blocked, or no longer. Nobody is told who that is, so the roadmap names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PersonBlock(TreeId);

impl PersonBlock {
    pub fn new(tree: TreeId) -> PersonBlock {
        PersonBlock(tree)
    }

    pub fn request(self) -> ServiceCall {
        ServiceCall::new(CallMethod::Put, &self.path())
    }

    pub fn end_request(self) -> ServiceCall {
        ServiceCall::new(CallMethod::Delete, &self.path())
    }

    // Asks whether it stands.
    pub fn question(self) -> ServiceCall {
        ServiceCall::new(CallMethod::Get, &self.path())
    }

    // None where the service does not say.
    pub fn heard_stands(answer: ServiceAnswer<'_>) -> Option<bool> {
        answer.done(200)?.get("blocked")?.as_bool()
    }

    fn path(self) -> String {
        format!("/v1/trees/{}/block", self.0.text())
    }
}

// What became of a block that was asked for, or of its end. Where it is not done, everything is as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockEnd {
    Done,
    // The service takes the credential no more.
    SignedOut,
    // The account has blocked as many people as it can.
    NoRoom,
    NoConnection,
    NotDone,
}

impl BlockEnd {
    pub fn heard(answer: ServiceAnswer<'_>) -> BlockEnd {
        if answer.is_refused(409, "block-limit") {
            return BlockEnd::NoRoom;
        }

        match answer.status() {
            Some(204) => BlockEnd::Done,
            Some(401) => BlockEnd::SignedOut,
            Some(_) => BlockEnd::NotDone,
            None => BlockEnd::NoConnection,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockedPerson {
    tree: TreeId,
    blocked_at: EpochMillis,
    title: Option<String>,
}

impl BlockedPerson {
    pub fn tree(&self) -> TreeId {
        self.tree
    }

    pub fn blocked_at(&self) -> EpochMillis {
        self.blocked_at
    }

    // None while not everybody may read the roadmap.
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    fn parse(said: &Json) -> Option<BlockedPerson> {
        Some(BlockedPerson {
            tree: TreeId::new(said.get("treeId")?.as_str()?).ok()?,
            blocked_at: EpochMillis::new(said.get("blockedAt")?.as_number()?.safe_count()?),
            title: said.get("title").and_then(Json::as_str).map(str::to_owned),
        })
    }
}

// Some of the people whom the account has blocked, the one blocked last first, and how many there are in all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockedPeople {
    people: Vec<BlockedPerson>,
    count: u64,
}

impl BlockedPeople {
    const AT_ONCE: u64 = 50;

    // Those who come after so many.
    pub fn request(after: u64) -> ServiceCall {
        let path = format!("/v1/blocks?offset={after}&limit={}", BlockedPeople::AT_ONCE);

        ServiceCall::new(CallMethod::Get, &path)
    }

    pub fn heard(answer: ServiceAnswer<'_>) -> Result<BlockedPeople, CallFault> {
        let read = answer.done(200).and_then(|answered| {
            let said = answered.get("blocks")?.as_array()?;

            Some(BlockedPeople {
                people: said.iter().map(BlockedPerson::parse).collect::<Option<Vec<_>>>()?,
                count: answered.get("count")?.as_number()?.safe_count()?,
            })
        });

        read.ok_or(answer.fault())
    }

    pub fn people(&self) -> &[BlockedPerson] {
        &self.people
    }

    pub fn count(&self) -> u64 {
        self.count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_is_made_asked_after_and_ended_at_one_address_and_only_a_done_one_counts() {
        let block = PersonBlock::new(TreeId::new("t_0000000000000001").unwrap());
        let calls = [block.request(), block.question(), block.end_request()];
        let path = "/v1/trees/t_0000000000000001/block";
        assert_eq!(
            calls.each_ref().map(|call| (call.method(), call.path(), call.body())),
            [
                (CallMethod::Put, path, Some("")),
                (CallMethod::Get, path, None),
                (CallMethod::Delete, path, None),
            ]
        );

        let heard = |status: u16, body: &str| {
            BlockEnd::heard(ServiceAnswer::new(Some((status, body.as_bytes()))))
        };
        let ends = [
            heard(204, ""),
            heard(200, "a page of the network's"),
            heard(401, r#"{"code":"unauthenticated"}"#),
            heard(404, ""),
            heard(409, r#"{"code":"block-limit"}"#),
            heard(409, ""),
            heard(503, ""),
            BlockEnd::heard(ServiceAnswer::new(None)),
        ];
        assert_eq!(
            ends,
            [
                BlockEnd::Done,
                BlockEnd::NotDone,
                BlockEnd::SignedOut,
                BlockEnd::NotDone,
                BlockEnd::NoRoom,
                BlockEnd::NotDone,
                BlockEnd::NotDone,
                BlockEnd::NoConnection,
            ]
        );

        let stands = |status: u16, body: &str| {
            PersonBlock::heard_stands(ServiceAnswer::new(Some((status, body.as_bytes()))))
        };
        let said = [
            stands(200, r#"{"blocked": true}"#),
            stands(200, r#"{"blocked": false}"#),
            stands(200, "{}"),
            stands(404, r#"{"blocked": true}"#),
        ];
        assert_eq!(said, [Some(true), Some(false), None, None]);
    }

    #[test]
    fn blocked_people_come_so_many_at_a_time_without_a_title_where_their_roadmap_is_not_public() {
        let call = BlockedPeople::request(50);
        assert_eq!(
            (call.method(), call.path()),
            (CallMethod::Get, "/v1/blocks?offset=50&limit=50")
        );

        let heard = |status: u16, body: &str| {
            BlockedPeople::heard(ServiceAnswer::new(Some((status, body.as_bytes()))))
        };
        let answered = r#"{"blocks": [{"treeId": "t_0000000000000001", "blockedAt": 1893456000000, "title": "Big roadmap"}, {"treeId": "t_0000000000000002", "blockedAt": 1893369600000}], "count": 52}"#;
        let person = |tree: &str, at: u64, title: Option<&str>| BlockedPerson {
            tree: TreeId::new(tree).unwrap(),
            blocked_at: EpochMillis::new(at),
            title: title.map(str::to_owned),
        };
        let people = BlockedPeople {
            people: vec![
                person("t_0000000000000001", 1_893_456_000_000, Some("Big roadmap")),
                person("t_0000000000000002", 1_893_369_600_000, None),
            ],
            count: 52,
        };
        assert_eq!(heard(200, answered), Ok(people));

        let refusals = [
            heard(200, r#"{"blocks": [{"treeId": "small"}], "count": 1}"#),
            heard(404, ""),
            heard(401, r#"{"code":"unauthenticated"}"#),
        ];
        assert_eq!(
            refusals,
            [
                Err(CallFault::Unreadable),
                Err(CallFault::Refused),
                Err(CallFault::Refused)
            ]
        );
    }
}
