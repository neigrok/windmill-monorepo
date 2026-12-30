use device_account::account_call::AccountAnswer;
use device_account::event_queue::EventSource;
use device_ai::passes::PassNumber;
use device_app::talk::answer::{TalkAnswer, TalkFeel, TalkSentence};
use device_app::talk::answers::PlanAnswer;
use device_app::talk::orders::{
    LineLoss, Listening, MicrophoneStop, RequestNumber, TalkHeard, TalkOrder, TalkRequest,
    TalkShown, TalkTold,
};
use device_app::turn::Turn;
use device_journal::talk::passage::{ShownPage, Utf16Range};
use device_journal::talk::pause_rule::Loudness;
use device_journal::talk::step::{TakePhase, TalkPhase};

use crate::ai_call::CallRequest;
use crate::ai_passes::PassUseIo;
use crate::device::Device;
use crate::events::AppBuild;
use crate::turn::TurnOut;

#[uniffi::export]
impl Device {
    // Tells Talk one thing that happened, in the phone's zone as it is now. What it orders is done at once, in its order, and what came of that is told here again.
    pub fn hear_talk(&self, heard: TalkHeardIn, zone: &str) -> TalkTurnOut {
        let (told, turn) = heard.tell(|heard| self.0.hear_talk(heard, zone));

        TalkTurnOut::new(told, &turn)
    }

    // Keeps what Talk told of itself since it was asked last.
    pub fn record_talk(&self, build: AppBuild) -> TurnOut {
        TurnOut::from(&self.0.record_talk(&EventSource::from(build)))
    }
}

// What stopped the microphone, but for the app itself.
#[derive(Clone, Copy, uniffi::Enum)]
#[uniffi(name = "MicrophoneStop")]
pub enum MicrophoneStopIn {
    Taken,
    Gone,
    Failed,
}

#[derive(Clone, Copy, uniffi::Enum)]
#[uniffi(name = "LineLoss")]
pub enum LineLossIn {
    Closed,
    // The service answered no ping.
    Unanswered,
    Broken,
}

// What happens to Talk. A number is the one that its order named the request by.
#[derive(uniffi::Enum)]
#[uniffi(name = "TalkHeard")]
pub enum TalkHeardIn {
    // Talk is touched, and what was typed is saved.
    Pressed {
        is_microphone_allowed: bool,
    },
    Held,
    Locked,
    // The person ends it, or the room is left.
    Ended,
    LeftFront,
    MicrophoneAnswered {
        is_allowed: bool,
    },
    MicrophoneStopped {
        stop: MicrophoneStopIn,
    },
    // A tenth of a second of sound: 24,000 samples a second of 16 bits each, the lower byte first.
    Frame {
        sound: Vec<u8>,
    },
    // The code of why there is no pass, or none where no answer came.
    NoPass {
        number: u64,
        refusal: Option<String>,
    },
    // With neither status nor body where no answer came.
    Read {
        number: u64,
        pass: u64,
        status: Option<u16>,
        body: Vec<u8>,
    },
    PlanRead {
        number: u64,
        status: Option<u16>,
        body: Vec<u8>,
    },
    // By the status that the door answered with, or by none.
    Unopened {
        number: u64,
        pass: u64,
        status: Option<u16>,
    },
    Said {
        number: u64,
        text: String,
    },
    // What was given out last has left the phone.
    Sent {
        number: u64,
    },
    Lost {
        number: u64,
        loss: LineLossIn,
    },
    // The journal's room is open, or its pages have changed.
    RoomOpened,
    // The person has read the answer, or goes on without it.
    Dismissed,
    // The time that was given last is up, or the phone's clock was set.
    Woke,
}

impl TalkHeardIn {
    fn tell<A>(self, hear: impl FnOnce(TalkHeard<'_>) -> A) -> A {
        match self {
            TalkHeardIn::Pressed {
                is_microphone_allowed,
            } => hear(TalkHeard::Pressed {
                is_microphone_allowed,
            }),
            TalkHeardIn::Held => hear(TalkHeard::Held),
            TalkHeardIn::Locked => hear(TalkHeard::Locked),
            TalkHeardIn::Ended => hear(TalkHeard::Ended),
            TalkHeardIn::LeftFront => hear(TalkHeard::LeftFront),
            TalkHeardIn::MicrophoneAnswered { is_allowed } => {
                hear(TalkHeard::MicrophoneAnswered { is_allowed })
            }
            TalkHeardIn::MicrophoneStopped { stop } => {
                hear(TalkHeard::MicrophoneStopped(match stop {
                    MicrophoneStopIn::Taken => MicrophoneStop::Taken,
                    MicrophoneStopIn::Gone => MicrophoneStop::Gone,
                    MicrophoneStopIn::Failed => MicrophoneStop::Failed,
                }))
            }
            TalkHeardIn::Frame { sound } => hear(TalkHeard::Frame(sound)),
            TalkHeardIn::NoPass { number, refusal } => hear(TalkHeard::NoPass {
                number: RequestNumber::new(number),
                fault: CallRequest::lacking_pass(refusal),
            }),
            TalkHeardIn::Read {
                number,
                pass,
                status,
                body,
            } => hear(TalkHeard::Read {
                number: RequestNumber::new(number),
                pass: PassNumber::new(pass),
                answer: status.map(|status| (status, body.as_slice())),
            }),
            TalkHeardIn::PlanRead {
                number,
                status,
                body,
            } => {
                let answer = status.map(|status| (status, body.as_slice()));
                hear(TalkHeard::PlanRead {
                    number: RequestNumber::new(number),
                    answer: PlanAnswer::new(AccountAnswer::new(answer)),
                })
            }
            TalkHeardIn::Unopened {
                number,
                pass,
                status,
            } => hear(TalkHeard::Unopened {
                number: RequestNumber::new(number),
                pass: PassNumber::new(pass),
                status,
            }),
            TalkHeardIn::Said { number, text } => hear(TalkHeard::Said {
                number: RequestNumber::new(number),
                text: &text,
            }),
            TalkHeardIn::Sent { number } => hear(TalkHeard::Sent(RequestNumber::new(number))),
            TalkHeardIn::Lost { number, loss } => hear(TalkHeard::Lost {
                number: RequestNumber::new(number),
                loss: match loss {
                    LineLossIn::Closed => LineLoss::Closed,
                    LineLossIn::Unanswered => LineLoss::Unanswered,
                    LineLossIn::Broken => LineLoss::Broken,
                },
            }),
            TalkHeardIn::RoomOpened => hear(TalkHeard::RoomOpened),
            TalkHeardIn::Dismissed => hear(TalkHeard::Dismissed),
            TalkHeardIn::Woke => hear(TalkHeard::Woke),
        }
    }
}

// One request to the AI service. `expired` is the number of the pass that it would not take any more.
#[derive(uniffi::Record)]
#[uniffi(name = "TalkRequest")]
pub struct TalkRequestOut {
    pub number: u64,
    pub usage: PassUseIo,
    pub path: String,
    pub expired: Option<u64>,
}

impl From<TalkRequest> for TalkRequestOut {
    fn from(request: TalkRequest) -> Self {
        TalkRequestOut {
            number: request.number().value(),
            usage: PassUseIo::from(request.usage()),
            path: request.path().to_owned(),
            expired: request.expired().map(PassNumber::value),
        }
    }
}

#[derive(uniffi::Enum)]
#[uniffi(name = "TalkOrder")]
pub enum TalkOrderOut {
    AskMicrophone,
    OpenMicrophone,
    CloseMicrophone,
    // By the credential of this account.
    ReadPlan { number: u64, account: String },
    Read { request: TalkRequestOut },
    OpenDoor { request: TalkRequestOut },
    // Over the door of this number. The next is ordered once this one is told to have left.
    SendSound { number: u64, sound: Vec<u8> },
    SendWord { number: u64, word: String },
    // Of the request or the door of this number.
    LetGo { number: u64 },
    LetGoOfAll,
}

impl From<TalkOrder> for TalkOrderOut {
    fn from(order: TalkOrder) -> Self {
        match order {
            TalkOrder::AskMicrophone => TalkOrderOut::AskMicrophone,
            TalkOrder::OpenMicrophone => TalkOrderOut::OpenMicrophone,
            TalkOrder::CloseMicrophone => TalkOrderOut::CloseMicrophone,
            TalkOrder::ReadPlan { number, account } => TalkOrderOut::ReadPlan {
                number: number.value(),
                account: account.as_str().to_owned(),
            },
            TalkOrder::Read(request) => TalkOrderOut::Read {
                request: request.into(),
            },
            TalkOrder::OpenDoor(request) => TalkOrderOut::OpenDoor {
                request: request.into(),
            },
            TalkOrder::SendSound { number, sound } => TalkOrderOut::SendSound {
                number: number.value(),
                sound,
            },
            TalkOrder::SendWord { number, word } => TalkOrderOut::SendWord {
                number: number.value(),
                word: word.to_owned(),
            },
            TalkOrder::LetGo(number) => TalkOrderOut::LetGo {
                number: number.value(),
            },
            TalkOrder::LetGoOfAll => TalkOrderOut::LetGoOfAll,
        }
    }
}

#[derive(uniffi::Enum)]
#[uniffi(name = "TalkPhase")]
pub enum TalkPhaseOut {
    Connecting,
    Listening,
    // The connection went, and a new one is not there yet.
    Bridging,
    // The last words are on their way.
    Ending,
    Ended,
    // The words of a take that was cut off are on their way.
    Recovering,
    Recovered,
}

impl From<TalkPhase> for TalkPhaseOut {
    fn from(phase: TalkPhase) -> Self {
        match phase {
            TalkPhase::Take(TakePhase::Connecting) => TalkPhaseOut::Connecting,
            TalkPhase::Take(TakePhase::Listening) => TalkPhaseOut::Listening,
            TalkPhase::Take(TakePhase::Bridging) => TalkPhaseOut::Bridging,
            TalkPhase::Take(TakePhase::Ending) => TalkPhaseOut::Ending,
            TalkPhase::Take(TakePhase::Ended) => TalkPhaseOut::Ended,
            TalkPhase::Recovering => TalkPhaseOut::Recovering,
            TalkPhase::Recovered => TalkPhaseOut::Recovered,
        }
    }
}

// A place in a text, counted as Kotlin counts.
#[derive(uniffi::Record)]
#[uniffi(name = "SpokenRange")]
pub struct SpokenRangeOut {
    pub start: u32,
    pub end: u32,
}

impl From<Utf16Range> for SpokenRangeOut {
    fn from(range: Utf16Range) -> Self {
        SpokenRangeOut {
            start: u32::try_from(range.start()).unwrap_or(u32::MAX),
            end: u32::try_from(range.end()).unwrap_or(u32::MAX),
        }
    }
}

// Today's page while Talk writes on it.
#[derive(uniffi::Record)]
#[uniffi(name = "SpokenPage")]
pub struct SpokenPageOut {
    pub text: String,
    // Without a word that may still change.
    pub saved: String,
    // Words that may still change.
    pub unsettled: Vec<SpokenRangeOut>,
    // All that Talk wrote.
    pub passage: Option<SpokenRangeOut>,
}

impl From<ShownPage> for SpokenPageOut {
    fn from(page: ShownPage) -> Self {
        SpokenPageOut {
            text: page.text().as_str().to_owned(),
            saved: page.saved().as_str().to_owned(),
            unsettled: page.unsettled().iter().copied().map(SpokenRangeOut::from).collect(),
            passage: page.passage().map(SpokenRangeOut::from),
        }
    }
}

// What the room says of Talk in one sentence.
#[derive(uniffi::Enum)]
#[uniffi(name = "TalkSentence")]
pub enum TalkSentenceOut {
    NeedsConnection,
    NeedsUpdate,
    PartOfWindmillOne,
    PeriodUnpaid,
    // Until then, where the service said it.
    AllowanceUsed { returns_at_ms: Option<u64> },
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

impl From<TalkSentence> for TalkSentenceOut {
    fn from(sentence: TalkSentence) -> Self {
        match sentence {
            TalkSentence::NeedsConnection => TalkSentenceOut::NeedsConnection,
            TalkSentence::NeedsUpdate => TalkSentenceOut::NeedsUpdate,
            TalkSentence::PartOfWindmillOne => TalkSentenceOut::PartOfWindmillOne,
            TalkSentence::PeriodUnpaid => TalkSentenceOut::PeriodUnpaid,
            TalkSentence::AllowanceUsed { returns_at } => TalkSentenceOut::AllowanceUsed {
                returns_at_ms: returns_at,
            },
            TalkSentence::MicrophoneOff => TalkSentenceOut::MicrophoneOff,
            TalkSentence::OtherRequestRuns => TalkSentenceOut::OtherRequestRuns,
            TalkSentence::Busy => TalkSentenceOut::Busy,
            TalkSentence::NotAvailable => TalkSentenceOut::NotAvailable,
            TalkSentence::PageIsFull => TalkSentenceOut::PageIsFull,
            TalkSentence::StartsAfterMidnight => TalkSentenceOut::StartsAfterMidnight,
            TalkSentence::LongestTake => TalkSentenceOut::LongestTake,
            TalkSentence::DayEnds => TalkSentenceOut::DayEnds,
            TalkSentence::LeftWindmill => TalkSentenceOut::LeftWindmill,
            TalkSentence::MicrophoneTaken => TalkSentenceOut::MicrophoneTaken,
            TalkSentence::MicrophoneGone => TalkSentenceOut::MicrophoneGone,
            TalkSentence::MicrophoneLost => TalkSentenceOut::MicrophoneLost,
            TalkSentence::WordsDidNotFit => TalkSentenceOut::WordsDidNotFit,
            TalkSentence::NoWordsHeard => TalkSentenceOut::NoWordsHeard,
            TalkSentence::ConnectionLost => TalkSentenceOut::ConnectionLost,
            TalkSentence::Stopped => TalkSentenceOut::Stopped,
        }
    }
}

// What a press, or the take that came of it, leaves for its person.
#[derive(uniffi::Enum)]
#[uniffi(name = "TalkAnswer")]
pub enum TalkAnswerOut {
    // The question that has to be answered first, which stands in the place of a sentence.
    AsksToSignIn,
    AsksToTurnOn,
    // The words that were added are lit, and nothing is said.
    Added,
    Says {
        sentence: TalkSentenceOut,
        is_lit: bool,
    },
}

impl From<TalkAnswer> for TalkAnswerOut {
    fn from(answer: TalkAnswer) -> Self {
        match answer {
            TalkAnswer::AsksToSignIn => TalkAnswerOut::AsksToSignIn,
            TalkAnswer::AsksToTurnOn => TalkAnswerOut::AsksToTurnOn,
            TalkAnswer::Added => TalkAnswerOut::Added,
            TalkAnswer::Says { sentence, is_lit } => TalkAnswerOut::Says {
                sentence: sentence.into(),
                is_lit,
            },
        }
    }
}

// What a hand feels of Talk. Nothing is heard.
#[derive(uniffi::Enum)]
#[uniffi(name = "TalkFeel")]
pub enum TalkFeelOut {
    // A press that has to be looked into before anything listens.
    Pressed,
    MicrophoneOpened,
    Locked,
    PersonEnded,
    EndedItself,
    Refused,
}

impl From<TalkFeel> for TalkFeelOut {
    fn from(feel: TalkFeel) -> Self {
        match feel {
            TalkFeel::Pressed => TalkFeelOut::Pressed,
            TalkFeel::MicrophoneOpened => TalkFeelOut::MicrophoneOpened,
            TalkFeel::Locked => TalkFeelOut::Locked,
            TalkFeel::PersonEnded => TalkFeelOut::PersonEnded,
            TalkFeel::EndedItself => TalkFeelOut::EndedItself,
            TalkFeel::Refused => TalkFeelOut::Refused,
        }
    }
}

// An open microphone, by the clock that counts sleep.
#[derive(uniffi::Record)]
#[uniffi(name = "TalkListening")]
pub struct TalkListeningOut {
    pub since_ms: u64,
    // From then on a person is told what is left, and no longer how long they have talked.
    pub last_minute_at_ms: u64,
    pub ends_at_ms: u64,
    // Of the last sound, in hundredths of all that is drawn, and how many there were, so that two alike are told apart.
    pub loudness: u8,
    pub sounds: u64,
}

impl From<Listening> for TalkListeningOut {
    fn from(listening: Listening) -> Self {
        TalkListeningOut {
            since_ms: listening.since(),
            last_minute_at_ms: listening.last_minute_at(),
            ends_at_ms: listening.ends_at(),
            loudness: listening.loudness().map_or(0, Loudness::hundredths),
            sounds: listening.sounds(),
        }
    }
}

// What the room shows of Talk.
#[derive(uniffi::Record)]
#[uniffi(name = "TalkShown")]
pub struct TalkShownOut {
    pub phase: Option<TalkPhaseOut>,
    // A press is being looked into.
    pub is_checking: bool,
    // While the microphone is open.
    pub listening: Option<TalkListeningOut>,
    pub page: Option<SpokenPageOut>,
    // What the last press came to, until the person has read it.
    pub answer: Option<TalkAnswerOut>,
}

impl From<TalkShown> for TalkShownOut {
    fn from(shown: TalkShown) -> Self {
        TalkShownOut {
            phase: shown.phase.map(TalkPhaseOut::from),
            is_checking: shown.is_checking,
            listening: shown.listening.map(TalkListeningOut::from),
            page: shown.page.map(SpokenPageOut::from),
            answer: shown.answer.map(TalkAnswerOut::from),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "TalkTurn")]
pub struct TalkTurnOut {
    pub orders: Vec<TalkOrderOut>,
    // In how many milliseconds Talk is woken though nothing happens. It takes the place of the one before.
    pub wakes_after_ms: Option<u64>,
    pub shown: TalkShownOut,
    // What a hand feels of it, once.
    pub feel: Option<TalkFeelOut>,
    // Whether words may still come, for which the phone stays at work though nobody looks.
    pub is_under_way: bool,
    // Whether there is something to record.
    pub has_events: bool,
    pub turn: TurnOut,
}

impl TalkTurnOut {
    fn new(told: TalkTold, turn: &Turn) -> TalkTurnOut {
        TalkTurnOut {
            orders: told.orders.into_iter().map(TalkOrderOut::from).collect(),
            wakes_after_ms: told.wakes_after,
            shown: told.shown.into(),
            feel: told.feel.map(TalkFeelOut::from),
            is_under_way: told.is_under_way,
            has_events: told.has_events,
            turn: TurnOut::from(turn),
        }
    }
}
