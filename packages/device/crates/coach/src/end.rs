use device_ai::refusals::{CallFailure, CallRefusal, PassRefusal};
use device_ai::wire::allowance::{Allowance, Shortfall};
use device_ai::words::Words;

use crate::product::DraftRow;
use crate::profile::Profile;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndState {
    Completed,
    Declined,
    Failed,
    Stopped,
    Interrupted,
}

impl EndState {
    pub fn name(self) -> &'static str {
        match self {
            EndState::Completed => "completed",
            EndState::Declined => "declined",
            EndState::Failed => "failed",
            EndState::Stopped => "stopped",
            EndState::Interrupted => "interrupted",
        }
    }
}

// Why a turn failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EndCode {
    Pass(PassRefusal),
    Call(CallRefusal),
    Answer(CallFailure),
    // One of the profile's codes.
    Product(Box<str>),
    InvalidAnswer,
    AnswerTimeout,
    ModelCallLimit,
    HostFault,
}

impl EndCode {
    pub fn text(&self) -> &str {
        match self {
            EndCode::Product(code) => code,
            EndCode::Pass(_)
            | EndCode::Call(_)
            | EndCode::Answer(_)
            | EndCode::InvalidAnswer
            | EndCode::AnswerTimeout
            | EndCode::ModelCallLimit
            | EndCode::HostFault => self.label(),
        }
    }

    // The word it goes by in our figures, where a code of a product's own is any of them.
    pub fn label(&self) -> &'static str {
        match self {
            EndCode::Pass(refusal) => refusal.code(),
            EndCode::Call(refusal) => refusal.code(),
            EndCode::Answer(failure) => failure.code(),
            EndCode::Product(_) => Profile::PRODUCT_REFUSED,
            EndCode::InvalidAnswer => "invalid-answer",
            EndCode::AnswerTimeout => "answer-timeout",
            EndCode::ModelCallLimit => "model-call-limit",
            EndCode::HostFault => "host-fault",
        }
    }
}

// How a turn ended, as its record is to hold it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnEnd {
    state: EndState,
    text: Words,
    is_truncated: bool,
    code: Option<EndCode>,
}

impl TurnEnd {
    pub fn new(state: EndState, text: Words, is_truncated: bool, code: Option<EndCode>) -> TurnEnd {
        TurnEnd {
            state,
            text,
            is_truncated,
            code,
        }
    }

    pub fn state(&self) -> EndState {
        self.state
    }

    pub fn text(&self) -> &Words {
        &self.text
    }

    pub fn is_truncated(&self) -> bool {
        self.is_truncated
    }

    pub fn code(&self) -> Option<&EndCode> {
        self.code.as_ref()
    }
}

// What is left of a turn that is over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnOver {
    Recorded(TurnEnd),
    // Nothing was taken by the service, so the records are gone and the question is in its draft again.
    Withdrawn { why: TurnEnd, question: DraftRow },
    // The store took no end. A turn that was opened keeps its mark, and the next start of the app ends it.
    Unrecorded(TurnEnd),
    // There is no such running turn, or it is no longer this person's.
    Gone,
}

// Where an answer stands with the person who waits for it, by the abilities of the product that is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnswerStanding<A> {
    // This phone runs its turn, though another device may have called it interrupted. What it did last is none until a call has run.
    Working(Option<A>),
    WorkingElsewhere,
    Whole,
    // It ended before all was said.
    CutShort,
    Declined,
    Failed,
    Stopped,
    Interrupted,
}

impl<A> AnswerStanding<A> {
    pub fn is_working(&self) -> bool {
        match self {
            AnswerStanding::Working(_) | AnswerStanding::WorkingElsewhere => true,
            AnswerStanding::Whole
            | AnswerStanding::CutShort
            | AnswerStanding::Declined
            | AnswerStanding::Failed
            | AnswerStanding::Stopped
            | AnswerStanding::Interrupted => false,
        }
    }
}

// What a person can do about a turn without an answer. The words for each are the product's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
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
    DidNotAnswer,
}

impl Access {
    // Beside what the service said is left. Without a code nothing was refused, so it was the connection.
    pub fn new(code: Option<&EndCode>, allowance: Option<&Allowance>) -> Access {
        match code {
            None => Access::Offline,
            Some(EndCode::Pass(refusal)) => Access::after_pass_refusal(*refusal),
            Some(EndCode::Call(CallRefusal::SubjectExhausted)) => {
                match allowance.map(Allowance::shortfall) {
                    Some(Shortfall::Spent) => Access::AllowanceUsed,
                    Some(Shortfall::Held) => Access::AllowanceHeld,
                    Some(Shortfall::TooLarge) => Access::AllowanceTooSmall,
                    None => Access::AllowanceLacksRoom,
                }
            }
            Some(EndCode::Call(refusal)) => Access::after_call_refusal(*refusal),
            Some(
                EndCode::Answer(_)
                | EndCode::Product(_)
                | EndCode::InvalidAnswer
                | EndCode::AnswerTimeout
                | EndCode::ModelCallLimit
                | EndCode::HostFault,
            ) => Access::DidNotAnswer,
        }
    }

    // What a question asked now would meet, by what the service said is left. None where it could be answered.
    pub fn ahead(allowance: &Allowance) -> Option<Access> {
        let refusal = EndCode::Call(allowance.refusal()?);

        Some(Access::new(Some(&refusal), Some(allowance)))
    }

    fn after_pass_refusal(refusal: PassRefusal) -> Access {
        match refusal {
            PassRefusal::Unauthenticated
            | PassRefusal::InvalidInstallation
            | PassRefusal::DeviceBound => Access::SignIn,
            PassRefusal::ClientUpdateRequired => Access::Update,
            PassRefusal::AnonymousAiUnavailable | PassRefusal::NotFound => Access::SwitchedOff,
            PassRefusal::RateLimited => Access::Busy,
            PassRefusal::InvalidRequest
            | PassRefusal::Unavailable
            | PassRefusal::UntrustedOrigin
            | PassRefusal::UnsupportedMediaType
            | PassRefusal::Proxy
            | PassRefusal::Unreadable => Access::DidNotAnswer,
        }
    }

    fn after_call_refusal(refusal: CallRefusal) -> Access {
        match refusal {
            CallRefusal::SubjectExhausted => Access::AllowanceLacksRoom,
            CallRefusal::FreeDayExhausted => Access::DayUsed,
            CallRefusal::FreeMonthExhausted => Access::MonthUsed,
            CallRefusal::ConcurrencyExhausted => Access::PlacesTaken,
            CallRefusal::RateLimited | CallRefusal::Busy | CallRefusal::Paused => Access::Busy,
            CallRefusal::DeviceBound => Access::SignIn,
            CallRefusal::InvalidRequest
            | CallRefusal::ProviderRejected
            | CallRefusal::PassMissing
            | CallRefusal::PassSignature
            | CallRefusal::PassAudience
            | CallRefusal::PassMalformed
            | CallRefusal::PassExpired
            | CallRefusal::FundingRequired
            | CallRefusal::CallUnknown
            | CallRefusal::Conflict
            | CallRefusal::ResultGone
            | CallRefusal::PictureGone
            | CallRefusal::TooLarge
            | CallRefusal::AccountingUnavailable
            | CallRefusal::ProviderUnavailable => Access::DidNotAnswer,
        }
    }
}

// A running Coach message that no write has reached for half an hour is ended `interrupted`, by any device of the person's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AbandonedTurn;

impl AbandonedTurn {
    pub const AFTER_MS: u64 = 1_800_000;

    // Both moments are the server's, and none is known without a live connection to it. Then nothing is ended.
    pub fn is_one(server_now: Option<u64>, last_written_at: Option<u64>) -> bool {
        let age = server_now.zip(last_written_at).and_then(|(now, at)| now.checked_sub(at));
        age.is_some_and(|age| age >= AbandonedTurn::AFTER_MS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_is_abandoned_after_half_an_hour_of_the_servers_clock() {
        let judged = [
            AbandonedTurn::is_one(Some(1_800_000), Some(1)),
            AbandonedTurn::is_one(Some(1_800_001), Some(1)),
            AbandonedTurn::is_one(Some(1), Some(1_800_001)),
            AbandonedTurn::is_one(None, Some(1)),
            AbandonedTurn::is_one(Some(1_800_001), None),
        ];

        assert_eq!(judged, [false, true, false, false, false]);
    }

    #[test]
    fn each_refusal_says_what_a_person_can_do() {
        let passes = PassRefusal::ALL.map(|refusal| (refusal.code(), EndCode::Pass(refusal)));
        let calls = CallRefusal::ALL.map(|refusal| (refusal.code(), EndCode::Call(refusal)));
        let actionable = |(code, end): &(&'static str, EndCode)| {
            let access = Access::new(Some(end), None);
            (access != Access::DidNotAnswer).then_some((*code, access))
        };

        assert_eq!(
            passes.iter().filter_map(actionable).collect::<Vec<_>>(),
            [
                ("unauthenticated", Access::SignIn),
                ("invalid_installation", Access::SignIn),
                ("device_bound", Access::SignIn),
                ("client-update-required", Access::Update),
                ("anonymous_ai_unavailable", Access::SwitchedOff),
                ("rate_limited", Access::Busy),
                ("not-found", Access::SwitchedOff),
            ]
        );
        assert_eq!(
            calls.iter().filter_map(actionable).collect::<Vec<_>>(),
            [
                ("device_bound", Access::SignIn),
                ("subject_exhausted", Access::AllowanceLacksRoom),
                ("free_month_exhausted", Access::MonthUsed),
                ("free_day_exhausted", Access::DayUsed),
                ("concurrency_exhausted", Access::PlacesTaken),
                ("rate_limited", Access::Busy),
                ("busy", Access::Busy),
                ("paused", Access::Busy),
            ]
        );
        assert_eq!(Access::new(None, None), Access::Offline);
    }
}
