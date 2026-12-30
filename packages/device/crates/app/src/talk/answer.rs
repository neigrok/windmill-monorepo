use device_ai::live::LiveCode;
use device_journal::talk::take::EndCause;

use crate::talk::orders::MicrophoneStop;
use crate::talk::refusal::TalkRefusal;

// What the room says of Talk in one sentence: why a press came to nothing, or why a take ended by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TalkSentence {
    NeedsConnection,
    NeedsUpdate,
    PartOfWindmillOne,
    PeriodUnpaid,
    // Until then, where the service said it.
    AllowanceUsed { returns_at: Option<u64> },
    MicrophoneOff,
    OtherRequestRuns,
    Busy,
    NotAvailable,
    // Both at the press.
    PageIsFull,
    StartsAfterMidnight,
    LongestTake,
    DayEnds,
    LeftWindmill,
    MicrophoneTaken,
    MicrophoneGone,
    MicrophoneLost,
    WordsDidNotFit,
    NoWordsHeard,
    ConnectionLost,
    Stopped,
}

// What a press, or the take that came of it, leaves for its person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TalkAnswer {
    // The question that has to be answered first, which stands in the place of a sentence.
    AsksToSignIn,
    AsksToTurnOn,
    // The words that were added are lit, and nothing is said.
    Added,
    Says {
        sentence: TalkSentence,
        is_lit: bool,
    },
}

// What a hand feels of Talk. Nothing is heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TalkFeel {
    // A press that has to be looked into before anything listens.
    Pressed,
    MicrophoneOpened,
    Locked,
    PersonEnded,
    EndedItself,
    Refused,
}

impl TalkAnswer {
    pub fn to_refusal(refusal: TalkRefusal) -> TalkAnswer {
        let sentence = match refusal {
            TalkRefusal::SignedOut => return TalkAnswer::AsksToSignIn,
            TalkRefusal::NotTurnedOn => return TalkAnswer::AsksToTurnOn,
            TalkRefusal::Offline => TalkSentence::NeedsConnection,
            TalkRefusal::UpdateRequired => TalkSentence::NeedsUpdate,
            TalkRefusal::NoWindmillOne => TalkSentence::PartOfWindmillOne,
            TalkRefusal::NotFunded => TalkSentence::PeriodUnpaid,
            TalkRefusal::AllowanceUsed { returns_at } => TalkSentence::AllowanceUsed { returns_at },
            TalkRefusal::Microphone => TalkSentence::MicrophoneOff,
            TalkRefusal::AnotherRequest => TalkSentence::OtherRequestRuns,
            TalkRefusal::Busy => TalkSentence::Busy,
            TalkRefusal::Off | TalkRefusal::Defect => TalkSentence::NotAvailable,
        };

        TalkAnswer::Says {
            sentence,
            is_lit: false,
        }
    }

    // Another page of this app opens instead, so nothing is felt.
    pub fn is_question(self) -> bool {
        match self {
            TalkAnswer::AsksToSignIn | TalkAnswer::AsksToTurnOn => true,
            TalkAnswer::Added | TalkAnswer::Says { .. } => false,
        }
    }

    pub fn says_day_ended(self) -> bool {
        match self {
            TalkAnswer::Says { sentence, .. } => sentence == TalkSentence::DayEnds,
            TalkAnswer::AsksToSignIn | TalkAnswer::AsksToTurnOn | TalkAnswer::Added => false,
        }
    }
}

impl TalkSentence {
    // The service ended it.
    fn at_cut(code: Option<LiveCode>, refusal: Option<TalkRefusal>) -> TalkSentence {
        match refusal {
            Some(TalkRefusal::AllowanceUsed { returns_at }) => {
                TalkSentence::AllowanceUsed { returns_at }
            }
            Some(TalkRefusal::NotFunded) => TalkSentence::PeriodUnpaid,
            Some(TalkRefusal::Off | TalkRefusal::Defect) => TalkSentence::NotAvailable,
            Some(TalkRefusal::Busy) => TalkSentence::Busy,
            Some(
                TalkRefusal::SignedOut
                | TalkRefusal::Offline
                | TalkRefusal::UpdateRequired
                | TalkRefusal::NoWindmillOne
                | TalkRefusal::NotTurnedOn
                | TalkRefusal::Microphone
                | TalkRefusal::AnotherRequest,
            ) => TalkSentence::Stopped,
            None if code == Some(LiveCode::Idle) => TalkSentence::NoWordsHeard,
            None => TalkSentence::Stopped,
        }
    }
}

// How a take ended that nobody refused.
#[derive(Clone, Copy, Debug)]
pub struct EndedTake {
    pub cause: EndCause,
    pub code: Option<LiveCode>,
    // What that code is, where it is a refusal.
    pub refusal: Option<TalkRefusal>,
    pub stop: Option<MicrophoneStop>,
    pub has_started: bool,
    // Words of a take stand on the page. Those over a take that never started are another's.
    pub has_added: bool,
}

impl EndedTake {
    // None where the person ended a take that wrote nothing.
    pub fn answer(self) -> Option<TalkAnswer> {
        let sentence = match self.cause {
            EndCause::Person => return self.has_added.then_some(TalkAnswer::Added),
            EndCause::PageFull if !self.has_started => TalkSentence::PageIsFull,
            EndCause::DayEnd if !self.has_started => TalkSentence::StartsAfterMidnight,
            EndCause::PageFull => TalkSentence::WordsDidNotFit,
            EndCause::DayEnd => TalkSentence::DayEnds,
            EndCause::Limit => TalkSentence::LongestTake,
            EndCause::LeftFront => TalkSentence::LeftWindmill,
            EndCause::Microphone => match self.stop {
                Some(MicrophoneStop::Gone) => TalkSentence::MicrophoneGone,
                Some(MicrophoneStop::Taken | MicrophoneStop::Failed) | None => {
                    TalkSentence::MicrophoneTaken
                }
            },
            EndCause::Capture => TalkSentence::MicrophoneLost,
            EndCause::Bridge => TalkSentence::ConnectionLost,
            EndCause::Defect => TalkSentence::NotAvailable,
            EndCause::Refused | EndCause::Service => TalkSentence::at_cut(self.code, self.refusal),
        };

        Some(TalkAnswer::Says {
            sentence,
            is_lit: self.has_added && self.has_started,
        })
    }

    // What a person ended was felt as they did, and nobody holds a phone that was left.
    pub fn feel(self) -> Option<TalkFeel> {
        match self.cause {
            EndCause::Person | EndCause::LeftFront => None,
            EndCause::DayEnd | EndCause::PageFull if !self.has_started => Some(TalkFeel::Refused),
            EndCause::DayEnd
            | EndCause::PageFull
            | EndCause::Refused
            | EndCause::Limit
            | EndCause::Microphone
            | EndCause::Capture
            | EndCause::Service
            | EndCause::Bridge
            | EndCause::Defect => Some(TalkFeel::EndedItself),
        }
    }
}

#[cfg(test)]
mod tests {
    use device_ai::refusals::CallRefusal;

    use super::*;

    fn ended(cause: EndCause) -> EndedTake {
        EndedTake {
            cause,
            code: None,
            refusal: None,
            stop: None,
            has_started: true,
            has_added: false,
        }
    }

    fn sentence(ended: EndedTake) -> TalkSentence {
        match ended.answer() {
            Some(TalkAnswer::Says { sentence, .. }) => sentence,
            answer => panic!("no sentence: {answer:?}"),
        }
    }

    #[test]
    fn each_end_that_nobody_asked_for_has_its_own_sentence() {
        let causes = [
            EndCause::Limit,
            EndCause::DayEnd,
            EndCause::LeftFront,
            EndCause::Microphone,
            EndCause::Capture,
            EndCause::PageFull,
            EndCause::Bridge,
            EndCause::Defect,
        ];
        assert_eq!(
            causes.map(|cause| sentence(ended(cause))),
            [
                TalkSentence::LongestTake,
                TalkSentence::DayEnds,
                TalkSentence::LeftWindmill,
                TalkSentence::MicrophoneTaken,
                TalkSentence::MicrophoneLost,
                TalkSentence::WordsDidNotFit,
                TalkSentence::ConnectionLost,
                TalkSentence::NotAvailable,
            ]
        );

        let gone = EndedTake {
            stop: Some(MicrophoneStop::Gone),
            ..ended(EndCause::Microphone)
        };
        assert_eq!(sentence(gone), TalkSentence::MicrophoneGone);
        let at_the_press = [EndCause::PageFull, EndCause::DayEnd].map(|cause| EndedTake {
            has_started: false,
            ..ended(cause)
        });
        assert_eq!(
            at_the_press.map(sentence),
            [TalkSentence::PageIsFull, TalkSentence::StartsAfterMidnight]
        );
        assert_eq!(
            at_the_press.map(EndedTake::feel),
            [Some(TalkFeel::Refused); 2]
        );
    }

    #[test]
    fn what_the_service_cut_is_told_by_its_code() {
        let codes = [
            LiveCode::Refused(CallRefusal::SubjectExhausted),
            LiveCode::Refused(CallRefusal::FundingRequired),
            LiveCode::Refused(CallRefusal::RateLimited),
            LiveCode::Restarting,
            LiveCode::Unreadable,
            LiveCode::Idle,
            LiveCode::SessionLimit,
            LiveCode::Offline,
        ];

        let told = codes.map(|code| {
            sentence(EndedTake {
                code: Some(code),
                refusal: TalkRefusal::at_end(code, None),
                ..ended(EndCause::Service)
            })
        });
        assert_eq!(
            told,
            [
                TalkSentence::AllowanceUsed { returns_at: None },
                TalkSentence::PeriodUnpaid,
                TalkSentence::Busy,
                TalkSentence::NotAvailable,
                TalkSentence::NotAvailable,
                TalkSentence::NoWordsHeard,
                TalkSentence::Stopped,
                TalkSentence::Stopped,
            ]
        );
    }

    #[test]
    fn a_person_who_stops_is_told_nothing_and_sees_what_was_added() {
        let stopped = ended(EndCause::Person);
        assert_eq!(stopped.answer(), None);
        assert_eq!(stopped.feel(), None);

        let with_words = EndedTake {
            has_added: true,
            ..stopped
        };
        assert_eq!(with_words.answer(), Some(TalkAnswer::Added));

        // The words of the take before are not lit for one that never began.
        let is_lit = [true, false].map(|has_started| {
            let answer = EndedTake {
                cause: EndCause::Capture,
                has_started,
                ..with_words
            };
            answer.answer()
        });
        assert_eq!(
            is_lit,
            [true, false].map(|is_lit| Some(TalkAnswer::Says {
                sentence: TalkSentence::MicrophoneLost,
                is_lit
            }))
        );
    }
}
