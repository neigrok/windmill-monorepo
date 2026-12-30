use device_ai::ids::CallId;
use device_ai::live::{LiveCode, LiveMessage, LiveResult};
use device_kit::day::EpochMillis;

use crate::talk::passage::ShownPage;
use crate::talk::pause_rule::Energy;
use crate::talk::spoken_save::SpokenSave;

// When a step is taken, and how far the phone's clock is ahead of UTC then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepMoment {
    at: EpochMillis,
    offset_seconds: i32,
}

impl StepMoment {
    pub fn new(at: EpochMillis, offset_seconds: i32) -> StepMoment {
        StepMoment { at, offset_seconds }
    }

    pub fn at(self) -> EpochMillis {
        self.at
    }

    pub fn offset_seconds(self) -> i32 {
        self.offset_seconds
    }
}

// What may happen to the room's takes, one thing a step.
#[derive(Clone, Debug)]
pub enum TakeInput {
    // Talk is pressed, a take may begin, and what was typed is saved.
    Press,
    // Talk is touched, where a take began a little ago: it listens at once, and whether it may is still being asked.
    Listen,
    Checked { may_begin: bool },
    // The person ends it.
    End,
    Undo,
    // Captured one after the other, each a tenth of a second.
    Frames(Vec<Energy>),
    LeftFront,
    MicrophoneTaken,
    CaptureFailed,
    Heard { call: CallId, message: LiveMessage },
    // The connection went without a last message.
    Lost(CallId),
    // It never came to be.
    Unopened { call: CallId, code: LiveCode },
    // A message came that breaks the wire's rules.
    Unreadable(CallId),
    Result { call: CallId, result: LiveResult },
    // The room is open, and whatever an earlier take left may be asked for.
    Recover,
    // The hour that a step asked to be woken at.
    Wake,
    // The store did not take what the step before had it save.
    Unsaved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TakePhase {
    Connecting,
    Listening,
    // The connection went, and a new one is not there yet.
    Bridging,
    // Nobody is listened to any more, and the last words are on their way.
    Ending,
    Ended,
}

// The part of Talk that the room shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TalkPhase {
    Take(TakePhase),
    Recovering,
    Recovered,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TakeOrder {
    OpenMicrophone,
    CloseMicrophone,
    // The live door of this call.
    CloseDoor(CallId),
    OpenDoor(CallId),
    // The words of a call that was cut off.
    ReadResult(CallId),
}

// What goes to the service on the connection of the take's last session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SentFrame {
    // Of the frames captured in this take, counted from one, the first and the last of a run.
    Audio { first: u64, last: u64 },
    // What was said until now is to be settled.
    Commit,
    End,
}

// What one step asks of whoever made it: first the frames are sent, then the orders carried out and the saves made, each in its order.
#[derive(Clone, Debug)]
pub struct TakeStep {
    phase: Option<TalkPhase>,
    orders: Vec<TakeOrder>,
    sent: Vec<SentFrame>,
    page: Option<ShownPage>,
    saves: Vec<SpokenSave>,
    wake_at: Option<EpochMillis>,
}

impl TakeStep {
    pub fn new(
        phase: Option<TalkPhase>,
        orders: Vec<TakeOrder>,
        sent: Vec<SentFrame>,
        page: Option<ShownPage>,
        saves: Vec<SpokenSave>,
        wake_at: Option<EpochMillis>,
    ) -> TakeStep {
        TakeStep {
            phase,
            orders,
            sent,
            page,
            saves,
            wake_at,
        }
    }

    // None while Talk was not used and nothing was left of an earlier take.
    pub fn phase(&self) -> Option<TalkPhase> {
        self.phase
    }

    pub fn orders(&self) -> &[TakeOrder] {
        &self.orders
    }

    pub fn sent(&self) -> &[SentFrame] {
        &self.sent
    }

    pub fn page(&self) -> Option<&ShownPage> {
        self.page.as_ref()
    }

    pub fn saves(&self) -> &[SpokenSave] {
        &self.saves
    }

    // When something is due though nothing happens.
    pub fn wake_at(&self) -> Option<EpochMillis> {
        self.wake_at
    }
}

// What waits for an hour. Of two that are due at one instant the earlier named takes effect first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeadlineKind {
    DayEnd,
    LongestTake,
    OpenWait,
    BridgeWait,
    EndWait,
    // A session's words are asked for no longer.
    GivenUp,
    BridgeRetry,
    ResultAgain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Deadline {
    at: EpochMillis,
    kind: DeadlineKind,
}

impl Deadline {
    pub fn new(at: EpochMillis, kind: DeadlineKind) -> Deadline {
        Deadline { at, kind }
    }

    pub fn at(self) -> EpochMillis {
        self.at
    }

    pub fn kind(self) -> DeadlineKind {
        self.kind
    }
}
