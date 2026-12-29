use std::sync::Arc;

use device_ai::passes::PassNumber;
use device_app::coach_turn::{self, TurnNext};
use device_coach::end::{TurnEnd, TurnOver};

use crate::ai_call::CallRequest;
use crate::ai_passes::PassUseIo;
use crate::sync::LaneIo;
use crate::turn::TurnOut;

// One turn of a Coach. It says what to do now, and hears what came of that; every call that may write its store is made on its lane.
#[derive(uniffi::Object)]
pub struct CoachTurn(pub(crate) Arc<coach_turn::CoachTurn>);

#[uniffi::export]
impl CoachTurn {
    pub fn lane(&self) -> LaneIo {
        self.0.lane().into()
    }

    // Asked again once whatever it said last was carried out, and at no other time but after `stop`, by whoever only waits.
    pub fn next(&self) -> NextInTurnOut {
        let (next, left_millis) = self.0.next();

        NextInTurnOut {
            next: match next {
                TurnNext::Steps => TurnNextOut::Steps,
                TurnNext::NeedsPass { expired } => TurnNextOut::NeedsPass {
                    usage: PassUseIo::from(self.0.usage()),
                    expired: expired.map(PassNumber::value),
                },
                TurnNext::Sends(sent) => TurnNextOut::Sends {
                    request: Arc::new(CallRequest::new(sent)),
                },
                TurnNext::Waits => TurnNextOut::Waits,
                TurnNext::Over(over) => TurnNextOut::Over { over: over.into() },
            },
            left_millis,
        }
    }

    // Whether it has ended, which a change of account does without a word to whoever carries it.
    pub fn is_over(&self) -> bool {
        self.0.over().is_some()
    }

    pub fn step(&self) -> TurnOut {
        TurnOut::from(&self.0.step())
    }

    // The number of the pass that was found, or the code of why there is none, or neither where no answer came.
    pub fn hear_pass(&self, number: Option<u64>, refusal: Option<String>) -> TurnOut {
        TurnOut::from(&self.0.hear_pass(CallRequest::found_pass(number, refusal)))
    }

    pub fn begin_answer(&self, status: u16, content_type: &str) {
        self.0.begin_answer(status, content_type);
    }

    pub fn hear_bytes(&self, bytes: Vec<u8>) -> ReadBytesOut {
        let (is_over, turn) = self.0.hear_bytes(&bytes);

        ReadBytesOut {
            is_over,
            turn: TurnOut::from(&turn),
        }
    }

    // The answer has ended or broken off, or none has begun.
    pub fn end_answer(&self) -> TurnOut {
        TurnOut::from(&self.0.end_answer())
    }

    // The time that `next` gave is up.
    pub fn wake(&self) -> TurnOut {
        TurnOut::from(&self.0.wake())
    }

    // The person pressed Stop. A request under way is read to its end all the same.
    pub fn stop(&self) -> TurnOut {
        TurnOut::from(&self.0.stop())
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "NextInTurn")]
pub struct NextInTurnOut {
    pub next: TurnNextOut,
    // The longest it takes, or waits, before the turn is woken.
    pub left_millis: u64,
}

#[derive(uniffi::Enum)]
#[uniffi(name = "TurnNext")]
pub enum TurnNextOut {
    Steps,
    NeedsPass {
        usage: PassUseIo,
        expired: Option<u64>,
    },
    Sends {
        request: Arc<CallRequest>,
    },
    Waits,
    Over {
        over: TurnOverOut,
    },
}

// Where a person finds how it ended. The code is that of what went wrong, if anything did.
#[derive(uniffi::Enum)]
#[uniffi(name = "TurnOver")]
pub enum TurnOverOut {
    Recorded { code: Option<String> },
    // The question is in its field again.
    Withdrawn { code: Option<String> },
    // The store took no end, and the next start of the app writes one.
    Unrecorded { code: Option<String> },
    // There was none, or it is no longer this person's.
    Gone,
}

impl From<TurnOver> for TurnOverOut {
    fn from(over: TurnOver) -> Self {
        let code = |end: &TurnEnd| end.code().map(|code| code.text().to_owned());

        match over {
            TurnOver::Recorded(end) => TurnOverOut::Recorded { code: code(&end) },
            TurnOver::Withdrawn { why, .. } => TurnOverOut::Withdrawn { code: code(&why) },
            TurnOver::Unrecorded(end) => TurnOverOut::Unrecorded { code: code(&end) },
            TurnOver::Gone => TurnOverOut::Gone,
        }
    }
}

// What came of some bytes of an answer.
#[derive(uniffi::Record)]
#[uniffi(name = "ReadBytes")]
pub struct ReadBytesOut {
    // Nothing more of this answer is listened to.
    pub is_over: bool,
    pub turn: TurnOut,
}
