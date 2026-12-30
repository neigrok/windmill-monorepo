use std::fmt;

use device_ai::doors::DoorFault;
use device_ai::passes::{PassNumber, PassUse};
use device_journal::talk::passage::ShownPage;
use device_journal::talk::pause_rule::{Energy, Loudness};
use device_journal::talk::step::TalkPhase;
use sync_core::id::AccountId;

use crate::talk::answer::{TalkAnswer, TalkFeel};
use crate::talk::answers::PlanAnswer;

// The number one request of Talk's went by. An answer to one that nobody waits for any more is not heard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RequestNumber(u64);

impl RequestNumber {
    pub fn new(number: u64) -> RequestNumber {
        RequestNumber(number)
    }

    pub fn value(self) -> u64 {
        self.0
    }

    pub fn next(self) -> RequestNumber {
        RequestNumber(self.0 + 1)
    }
}

// What stopped the microphone, but for the app itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MicrophoneStop {
    // Another app has it now, or the system.
    Taken,
    // The device it was on is gone.
    Gone,
    Failed,
}

// How an open connection went without its last message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineLoss {
    Closed,
    // The service answered no ping.
    Unanswered,
    Broken,
}

// What happens to Talk, one thing a call.
#[derive(Clone)]
pub enum TalkHeard<'a> {
    // Talk is touched, and what was typed is saved.
    Pressed {
        is_microphone_allowed: bool,
    },
    // The finger stayed on it, or was drawn to its lock.
    Held,
    Locked,
    // The person ends it, or the room is left.
    Ended,
    // Nobody looks at the app any more.
    LeftFront,
    // What the person answered the system's question with.
    MicrophoneAnswered {
        is_allowed: bool,
    },
    MicrophoneStopped(MicrophoneStop),
    // A tenth of a second of sound.
    Frame(Vec<u8>),
    // No pass was found for a request.
    NoPass {
        number: RequestNumber,
        fault: DoorFault,
    },
    // A read under a pass came to its end: with its status and body, or with none.
    Read {
        number: RequestNumber,
        pass: PassNumber,
        answer: Option<(u16, &'a [u8])>,
    },
    PlanRead {
        number: RequestNumber,
        answer: PlanAnswer,
    },
    // The live door did not open: by the status it answered with, or by none.
    Unopened {
        number: RequestNumber,
        pass: PassNumber,
        status: Option<u16>,
    },
    Said {
        number: RequestNumber,
        text: &'a str,
    },
    // What was given out last has left the phone.
    Sent(RequestNumber),
    Lost {
        number: RequestNumber,
        loss: LineLoss,
    },
    // The journal's room is open, or its pages have changed, so a take that was cut off may be brought to its end.
    RoomOpened,
    // The person has read the answer, or goes on without it.
    Dismissed,
    // The time a call before gave is up, or the phone's clock was set.
    Woke,
}

// One request to the AI service, whole but for its pass. `expired` is the pass that the service would not take any more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TalkRequest {
    number: RequestNumber,
    usage: PassUse,
    path: String,
    expired: Option<PassNumber>,
}

impl TalkRequest {
    pub fn new(
        number: RequestNumber,
        usage: PassUse,
        path: String,
        expired: Option<PassNumber>,
    ) -> TalkRequest {
        TalkRequest {
            number,
            usage,
            path,
            expired,
        }
    }

    pub fn number(&self) -> RequestNumber {
        self.number
    }

    pub fn usage(&self) -> &PassUse {
        &self.usage
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn expired(&self) -> Option<PassNumber> {
        self.expired
    }
}

// What whoever carries Talk is to do, in this order.
#[derive(Clone, PartialEq, Eq)]
pub enum TalkOrder {
    AskMicrophone,
    OpenMicrophone,
    CloseMicrophone,
    // By the credential of this account.
    ReadPlan {
        number: RequestNumber,
        account: AccountId,
    },
    Read(TalkRequest),
    OpenDoor(TalkRequest),
    // On the door of this number. The next is given out once this one has left the phone.
    SendSound {
        number: RequestNumber,
        sound: Vec<u8>,
    },
    SendWord {
        number: RequestNumber,
        word: &'static str,
    },
    LetGo(RequestNumber),
    // Of the microphone, and of every request and door.
    LetGoOfAll,
}

// A sound is somebody's, so it is printed by its length alone.
impl fmt::Debug for TalkOrder {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TalkOrder::AskMicrophone => formatter.write_str("AskMicrophone"),
            TalkOrder::OpenMicrophone => formatter.write_str("OpenMicrophone"),
            TalkOrder::CloseMicrophone => formatter.write_str("CloseMicrophone"),
            TalkOrder::ReadPlan { number, .. } => write!(formatter, "ReadPlan({})", number.0),
            TalkOrder::Read(request) => write!(formatter, "Read({})", request.number.0),
            TalkOrder::OpenDoor(request) => write!(formatter, "OpenDoor({})", request.number.0),
            TalkOrder::SendSound { number, sound } => {
                write!(formatter, "SendSound({}, {} bytes)", number.0, sound.len())
            }
            TalkOrder::SendWord { number, word } => {
                write!(formatter, "SendWord({}, {word})", number.0)
            }
            TalkOrder::LetGo(number) => write!(formatter, "LetGo({})", number.0),
            TalkOrder::LetGoOfAll => formatter.write_str("LetGoOfAll"),
        }
    }
}

// An open microphone, by the clock that counts sleep: since when, and when it closes at the latest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listening {
    since: u64,
    ends_at: u64,
    loudness: Option<Loudness>,
    sounds: u64,
}

impl Listening {
    const LAST_MINUTE: u64 = 60_000;

    pub fn new(since: u64, ends_at: u64) -> Listening {
        Listening {
            since,
            ends_at,
            loudness: None,
            sounds: 0,
        }
    }

    pub fn hear(&mut self, energy: Energy) {
        self.loudness = Some(energy.loudness());
        self.sounds += 1;
    }

    pub fn since(&self) -> u64 {
        self.since
    }

    pub fn ends_at(&self) -> u64 {
        self.ends_at
    }

    // From then on a person is told what is left, and no longer how long they have talked.
    pub fn last_minute_at(&self) -> u64 {
        self.ends_at.saturating_sub(Listening::LAST_MINUTE)
    }

    // Of the last sound, and how many there were, so that two alike are told apart.
    pub fn loudness(&self) -> Option<Loudness> {
        self.loudness
    }

    pub fn sounds(&self) -> u64 {
        self.sounds
    }
}

// What the room shows of Talk.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TalkShown {
    pub phase: Option<TalkPhase>,
    // A press is being looked into, and nothing listens yet.
    pub is_checking: bool,
    // While the microphone is open.
    pub listening: Option<Listening>,
    // Today's page while Talk writes on it.
    pub page: Option<ShownPage>,
    // What the last press came to, until the person has read it.
    pub answer: Option<TalkAnswer>,
}

#[derive(Debug)]
pub struct TalkTold {
    pub orders: Vec<TalkOrder>,
    // In how many milliseconds something is due though nothing happens. It takes the place of the one before.
    pub wakes_after: Option<u64>,
    pub shown: TalkShown,
    // What a hand feels of it, once.
    pub feel: Option<TalkFeel>,
    // Whether words may still come, for which the phone stays at work though nobody looks.
    pub is_under_way: bool,
    // Whether there is something to record.
    pub has_events: bool,
}
