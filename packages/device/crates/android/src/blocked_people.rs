use std::sync::Arc;

use device_kit::service_call::ServiceAnswer;
use device_roadmap::blocked_people::{BlockEnd, BlockedPeople, BlockedPerson, PersonBlock};
use product_roadmap::ids::TreeId;

use crate::door_call::DoorCall;
use crate::events::{ApiFailure, ApiOperation};

// The call that blocks the person who made a roadmap. None of what is no roadmap's id.
#[uniffi::export]
pub fn block_call(roadmap: String) -> Option<Arc<DoorCall>> {
    let block = PersonBlock::new(TreeId::new(&roadmap).ok()?);

    Some(Arc::new(DoorCall::new(
        block.request(),
        ApiOperation::BlockPerson,
    )))
}

// The call that ends it.
#[uniffi::export]
pub fn unblock_call(roadmap: String) -> Option<Arc<DoorCall>> {
    let block = PersonBlock::new(TreeId::new(&roadmap).ok()?);

    Some(Arc::new(DoorCall::new(
        block.end_request(),
        ApiOperation::UnblockPerson,
    )))
}

#[derive(uniffi::Record)]
#[uniffi(name = "HeardBlock")]
pub struct HeardBlockOut {
    pub end: BlockEndOut,
    pub failure: Option<ApiFailure>,
}

// What became of a block that was asked for, or of its end.
#[derive(uniffi::Enum)]
#[uniffi(name = "BlockEnd")]
pub enum BlockEndOut {
    Done,
    // The service takes the credential no more.
    SignedOut,
    // The account has blocked as many people as it can.
    NoRoom,
    NoConnection,
    NotDone,
}

impl From<BlockEnd> for BlockEndOut {
    fn from(end: BlockEnd) -> Self {
        match end {
            BlockEnd::Done => BlockEndOut::Done,
            BlockEnd::SignedOut => BlockEndOut::SignedOut,
            BlockEnd::NoRoom => BlockEndOut::NoRoom,
            BlockEnd::NoConnection => BlockEndOut::NoConnection,
            BlockEnd::NotDone => BlockEndOut::NotDone,
        }
    }
}

#[uniffi::export]
pub fn hear_block(status: Option<u16>, body: Vec<u8>) -> HeardBlockOut {
    let answer = ServiceAnswer::new(status.map(|status| (status, body.as_slice())));
    let end = BlockEnd::heard(answer);

    HeardBlockOut {
        failure: (end != BlockEnd::Done).then(|| answer.fault().into()),
        end: end.into(),
    }
}

// The call that asks whether somebody is blocked by this very roadmap.
#[uniffi::export]
pub fn block_question_call(roadmap: String) -> Option<Arc<DoorCall>> {
    let block = PersonBlock::new(TreeId::new(&roadmap).ok()?);

    Some(Arc::new(DoorCall::new(
        block.question(),
        ApiOperation::AskAboutBlock,
    )))
}

#[derive(uniffi::Record)]
#[uniffi(name = "HeardBlocked")]
pub struct HeardBlockedOut {
    // False where the service does not say.
    pub stands: bool,
    pub failure: Option<ApiFailure>,
}

#[uniffi::export]
pub fn hear_blocked(status: Option<u16>, body: Vec<u8>) -> HeardBlockedOut {
    let answer = ServiceAnswer::new(status.map(|status| (status, body.as_slice())));
    let said = PersonBlock::heard_stands(answer);

    HeardBlockedOut {
        stands: said == Some(true),
        failure: said.is_none().then(|| answer.fault().into()),
    }
}

// The call that lists the people whom the account has blocked, from those on who come after so many.
#[uniffi::export]
pub fn blocked_people_call(after: u64) -> Arc<DoorCall> {
    Arc::new(DoorCall::new(
        BlockedPeople::request(after),
        ApiOperation::ReadBlockedPeople,
    ))
}

#[derive(uniffi::Record)]
#[uniffi(name = "BlockedRoadmap")]
pub struct BlockedRoadmapOut {
    pub id: String,
    // None while not everybody may read it.
    pub title: Option<String>,
    pub blocked_at_ms: u64,
}

impl From<&BlockedPerson> for BlockedRoadmapOut {
    fn from(person: &BlockedPerson) -> Self {
        BlockedRoadmapOut {
            id: person.tree().text(),
            title: person.title().map(str::to_owned),
            blocked_at_ms: person.blocked_at().millis(),
        }
    }
}

// The one blocked last stands first. `count` is of them all.
#[derive(uniffi::Record)]
#[uniffi(name = "BlockedRoadmaps")]
pub struct BlockedRoadmapsOut {
    pub roadmaps: Vec<BlockedRoadmapOut>,
    pub count: u64,
}

#[derive(uniffi::Record)]
#[uniffi(name = "HeardBlockedPeople")]
pub struct HeardBlockedPeopleOut {
    pub blocked: Option<BlockedRoadmapsOut>,
    pub failure: Option<ApiFailure>,
}

#[uniffi::export]
pub fn hear_blocked_people(status: Option<u16>, body: Vec<u8>) -> HeardBlockedPeopleOut {
    let answer = ServiceAnswer::new(status.map(|status| (status, body.as_slice())));

    match BlockedPeople::heard(answer) {
        Ok(blocked) => HeardBlockedPeopleOut {
            blocked: Some(BlockedRoadmapsOut {
                roadmaps: blocked.people().iter().map(BlockedRoadmapOut::from).collect(),
                count: blocked.count(),
            }),
            failure: None,
        },
        Err(fault) => HeardBlockedPeopleOut {
            blocked: None,
            failure: Some(fault.into()),
        },
    }
}
