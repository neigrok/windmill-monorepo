use std::sync::Arc;

use device_ai::passes::{PassNumber, PassSeat};
use device_ai::wire::allowance::Allowance;
use device_app::coach_turn::{self, TurnNext};
use device_app::turn::Turn;
use device_coach::end::{Access, EndCode, EndState, TurnEnd, TurnOver};
use device_gym::coach::records::record_refusal::RecordRefusal;
use device_kit::service_call::ServiceAnswer;
use sync_core::id::AccountId;

use crate::ai_call::CallRequest;
use crate::ai_passes::PassUseIo;
use crate::door_call::DoorCall;
use crate::events::ApiFailure;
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

    // Where the question stands, once it does. None of a turn that an earlier process left.
    pub fn conversation(&self) -> Option<String> {
        self.0.conversation()
    }

    // How often the words of the answer were written, or may have been. The conversation is read again each time.
    pub fn text_writes(&self) -> u32 {
        self.0.text_writes()
    }

    // Whether its answer broke off on the way and is asked for again.
    pub fn is_reconnecting(&self) -> bool {
        self.0.is_reconnecting()
    }

    // In how many milliseconds `show_text` is to be called. Asked after each call, and none where no words wait.
    pub fn shows_in_millis(&self) -> Option<u64> {
        self.0.shows_in()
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
                TurnNext::Asks(link) => TurnNextOut::Asks {
                    account: PassUseIo::from(self.0.usage()).account,
                    call: Arc::new(DoorCall::from(&link)),
                },
                TurnNext::Waits => TurnNextOut::Waits,
                TurnNext::Over(over) => TurnNextOut::Over {
                    over: TurnOverOut::new(&over, self.0.allowance()),
                },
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

    // The time that `shows_in_millis` gave is up. The turn is asked for nothing else because of it.
    pub fn show_text(&self) -> TurnOut {
        TurnOut::from(&self.0.show_text())
    }

    // The answer has ended or broken off, or none has begun.
    pub fn end_answer(&self) -> TurnOut {
        TurnOut::from(&self.0.end_answer())
    }

    // What the service answered, with neither status nor body where no answer came.
    pub fn hear_link(&self, status: Option<u16>, body: Vec<u8>) -> HeardInTurnOut {
        let answer = ServiceAnswer::new(status.map(|status| (status, body.as_slice())));
        let (fault, turn) = self.0.hear_link(answer);

        HeardInTurnOut {
            failure: fault.map(ApiFailure::from),
            turn: TurnOut::from(&turn),
        }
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
    // The product's own service is asked, for this account.
    Asks {
        account: Option<String>,
        call: Arc<DoorCall>,
    },
    Waits,
    Over {
        over: TurnOverOut,
    },
}

// Where a person finds how it ended, and why there is no answer, where a refusal or a failure kept it from them.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "TurnOver")]
pub enum TurnOverOut {
    Recorded { refusal: Option<TurnRefusalOut> },
    // The question is in its field again.
    Withdrawn { refusal: Option<TurnRefusalOut> },
    // The store took no end, and the next start of the app writes one.
    Unrecorded { refusal: Option<TurnRefusalOut> },
    // There was none, or it is no longer this person's.
    Gone,
}

impl TurnOverOut {
    fn new(over: &TurnOver, allowance: Option<Allowance>) -> TurnOverOut {
        let refusal = |end: &TurnEnd| TurnRefusalOut::new(end, allowance);

        match over {
            TurnOver::Recorded(end) => TurnOverOut::Recorded {
                refusal: refusal(end),
            },
            TurnOver::Withdrawn { why, .. } => TurnOverOut::Withdrawn {
                refusal: refusal(why),
            },
            TurnOver::Unrecorded(end) => TurnOverOut::Unrecorded {
                refusal: refusal(end),
            },
            TurnOver::Gone => TurnOverOut::Gone,
        }
    }
}

#[derive(Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "TurnRefusal")]
pub struct TurnRefusalOut {
    pub why: CoachAccessOut,
    // When what is used up is there again, where the service said it.
    pub returns_at_ms: Option<i64>,
}

impl TurnRefusalOut {
    // None of a turn that ended as its person or the model meant it to.
    fn new(end: &TurnEnd, allowance: Option<Allowance>) -> Option<TurnRefusalOut> {
        let why = match end.state() {
            EndState::Completed | EndState::Declined | EndState::Stopped => return None,
            EndState::Failed | EndState::Interrupted => {
                CoachAccessOut::new(end.code(), allowance.as_ref())
            }
        };

        Some(TurnRefusalOut::told(why, allowance))
    }

    // What a question asked now would be refused with. None where it could be answered.
    pub(crate) fn ahead(allowance: Allowance) -> Option<TurnRefusalOut> {
        let why = Access::ahead(&allowance)?;

        Some(TurnRefusalOut::told(why.into(), Some(allowance)))
    }

    fn told(why: CoachAccessOut, allowance: Option<Allowance>) -> TurnRefusalOut {
        let returns_at = allowance.and_then(|allowance| allowance.returns_at());

        TurnRefusalOut {
            why,
            returns_at_ms: returns_at.and_then(|at| i64::try_from(at).ok()),
        }
    }
}

// What a person can do about a question that has no answer.
#[derive(Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "CoachAccess")]
pub enum CoachAccessOut {
    AllowanceUsed,
    // Earlier questions hold the rest of it until what they cost is known.
    AllowanceHeld,
    // Something is left, and this question needs more.
    AllowanceTooSmall,
    // Nobody said how much is left.
    AllowanceLacksRoom,
    // What everybody without Windmill One shares is used up, for the day or for the month.
    DayUsed,
    MonthUsed,
    // As many of the person's questions are under way as may be.
    PlacesTaken,
    Busy,
    SignIn,
    Update,
    SwitchedOff,
    Offline,
    // The log of the gym is not all here yet, and Coach answers over nothing less.
    LogArriving,
    DidNotAnswer,
}

impl CoachAccessOut {
    fn new(code: Option<&EndCode>, allowance: Option<&Allowance>) -> CoachAccessOut {
        if code.is_some_and(|code| code.text() == RecordRefusal::LogArriving.name()) {
            return CoachAccessOut::LogArriving;
        }

        Access::new(code, allowance).into()
    }
}

impl From<Access> for CoachAccessOut {
    fn from(access: Access) -> CoachAccessOut {
        match access {
            Access::AllowanceUsed => CoachAccessOut::AllowanceUsed,
            Access::AllowanceHeld => CoachAccessOut::AllowanceHeld,
            Access::AllowanceTooSmall => CoachAccessOut::AllowanceTooSmall,
            Access::AllowanceLacksRoom => CoachAccessOut::AllowanceLacksRoom,
            Access::DayUsed => CoachAccessOut::DayUsed,
            Access::MonthUsed => CoachAccessOut::MonthUsed,
            Access::PlacesTaken => CoachAccessOut::PlacesTaken,
            Access::Busy => CoachAccessOut::Busy,
            Access::SignIn => CoachAccessOut::SignIn,
            Access::Update => CoachAccessOut::Update,
            Access::SwitchedOff => CoachAccessOut::SwitchedOff,
            Access::Offline => CoachAccessOut::Offline,
            Access::DidNotAnswer => CoachAccessOut::DidNotAnswer,
        }
    }
}

// What became of sending a question.
#[derive(uniffi::Record)]
#[uniffi(name = "BegunCoach")]
pub struct BegunCoachOut {
    // None where nothing was begun.
    pub coach: Option<Arc<CoachTurn>>,
    pub turn: TurnOut,
}

impl BegunCoachOut {
    // Nothing is begun for what is no account's id.
    pub(crate) fn seated(
        account: Option<String>,
        begin: impl FnOnce(PassSeat) -> (Option<Arc<coach_turn::CoachTurn>>, Turn),
    ) -> BegunCoachOut {
        let seat = match account.as_deref().map(AccountId::new) {
            None => PassSeat::Installation,
            Some(Ok(account)) => PassSeat::Account(account),
            Some(Err(_)) => {
                return BegunCoachOut {
                    coach: None,
                    turn: TurnOut::from(&Turn::default()),
                };
            }
        };

        let (coach, turn) = begin(seat);
        BegunCoachOut {
            coach: coach.map(|coach| Arc::new(CoachTurn(coach))),
            turn: TurnOut::from(&turn),
        }
    }
}

// What came of an answer of the product's own service.
#[derive(uniffi::Record)]
#[uniffi(name = "HeardInTurn")]
pub struct HeardInTurnOut {
    pub failure: Option<ApiFailure>,
    pub turn: TurnOut,
}

// What came of some bytes of an answer.
#[derive(uniffi::Record)]
#[uniffi(name = "ReadBytes")]
pub struct ReadBytesOut {
    // Nothing more of this answer is listened to.
    pub is_over: bool,
    pub turn: TurnOut,
}

#[cfg(test)]
mod tests {
    use device_ai::refusals::CallRefusal;
    use device_ai::wire::answer::{Awaited, CallAnswer};
    use device_ai::words::Words;
    use sync_core::jcs::Canonical;
    use sync_core::json::{Json, ObjectBuilder};

    use super::*;

    // What the service says is left, beside a refusal.
    fn allowance(name: &str) -> Allowance {
        let wire = include_str!("../../../../api-contract/ai/wire/fixtures.json");
        let wire = Json::parse(wire.as_bytes()).unwrap();
        let allowance = wire.get("allowances").unwrap().get(name).unwrap().clone();

        let refusal = CallRefusal::SubjectExhausted;
        let body = ObjectBuilder::new().str("code", refusal.code()).json("allowance", allowance);
        let mut answer = CallAnswer::new(&Awaited::Kept, refusal.status(), "application/json");
        answer.hear(Canonical::new(&body.object()).into_string().as_bytes());
        answer.end();
        answer.allowance().unwrap()
    }

    fn refusal(
        state: EndState,
        code: Option<EndCode>,
        allowance: Option<Allowance>,
    ) -> Option<(CoachAccessOut, Option<i64>)> {
        let end = TurnEnd::new(state, Words::default(), false, code);

        match TurnOverOut::new(&TurnOver::Recorded(end), allowance) {
            TurnOverOut::Recorded { refusal } => {
                refusal.map(|refusal| (refusal.why, refusal.returns_at_ms))
            }
            TurnOverOut::Withdrawn { .. } | TurnOverOut::Unrecorded { .. } | TurnOverOut::Gone => {
                unreachable!("it was recorded")
            }
        }
    }

    #[test]
    fn a_question_without_an_answer_says_what_its_person_can_do_and_when() {
        let exhausted = || Some(EndCode::Call(CallRefusal::SubjectExhausted));
        let arriving = EndCode::Product(RecordRefusal::LogArriving.name().into());

        let told = [
            refusal(
                EndState::Failed,
                exhausted(),
                Some(allowance("subject_exhausted")),
            ),
            refusal(
                EndState::Failed,
                exhausted(),
                Some(allowance("concurrency_exhausted")),
            ),
            refusal(EndState::Failed, Some(arriving), None),
            refusal(EndState::Interrupted, None, None),
            refusal(EndState::Stopped, None, None),
        ];
        assert_eq!(
            told,
            [
                Some((CoachAccessOut::AllowanceUsed, Some(1_801_440_000_000))),
                Some((CoachAccessOut::AllowanceTooSmall, None)),
                Some((CoachAccessOut::LogArriving, None)),
                Some((CoachAccessOut::Offline, None)),
                None,
            ]
        );
    }
}
