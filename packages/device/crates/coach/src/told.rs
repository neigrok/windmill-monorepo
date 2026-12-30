use device_ai::passes::PassSeat;

use crate::end::{EndCode, EndState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeatKind {
    Anon,
    Bound,
}

impl SeatKind {
    pub fn name(self) -> &'static str {
        match self {
            SeatKind::Anon => "anon",
            SeatKind::Bound => "bound",
        }
    }
}

impl From<&PassSeat> for SeatKind {
    fn from(seat: &PassSeat) -> SeatKind {
        match seat {
            PassSeat::Account(_) => SeatKind::Bound,
            PassSeat::Installation => SeatKind::Anon,
        }
    }
}

// What a turn tells us of itself: codes of closed lists, names the profile gave, and counts. None of it is a word of a person's or a model's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    Ability {
        // None for a name the profile does not offer, which the model made up.
        name: Option<Box<str>>,
        refused: Option<Box<str>>,
    },
    Turn(TurnTold),
    Fault(Fault),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnTold {
    pub(crate) state: EndState,
    pub(crate) seat: SeatKind,
    pub(crate) is_truncated: bool,
    pub(crate) code: Option<EndCode>,
    pub(crate) rounds: u64,
    pub(crate) runs: u64,
    pub(crate) refusals: u64,
    pub(crate) answer_bytes: usize,
    pub(crate) duration_ms: u64,
}

impl TurnTold {
    pub fn state(&self) -> EndState {
        self.state
    }

    pub fn seat(&self) -> SeatKind {
        self.seat
    }

    pub fn is_truncated(&self) -> bool {
        self.is_truncated
    }

    pub fn code(&self) -> Option<&EndCode> {
        self.code.as_ref()
    }

    pub fn rounds(&self) -> u64 {
        self.rounds
    }

    pub fn runs(&self) -> u64 {
        self.runs
    }

    pub fn refusals(&self) -> u64 {
        self.refusals
    }

    pub fn answer_bytes(&self) -> usize {
        self.answer_bytes
    }

    pub fn duration_ms(&self) -> u64 {
        self.duration_ms
    }
}

// Something that ought not to happen, by whose it is. Each is an issue for us.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Pass,
    Call,
    Product,
}

impl Fault {
    pub fn name(self) -> &'static str {
        match self {
            Fault::Pass => "ai-pass",
            Fault::Call => "ai-call",
            Fault::Product => "agent-host",
        }
    }
}
