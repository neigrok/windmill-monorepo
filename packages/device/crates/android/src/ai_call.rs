use std::sync::Arc;

use device_ai::asking::NoAnswer;
use device_ai::doors::DoorFault;
use device_ai::passes::PassNumber;
use device_ai::refusals::PassRefusal;
use device_ai::service::Stop;
use device_ai::wire::request::Method;
use device_ai::words::Words;
use device_app::ai_call::{self, CallNext, CallOver};
use device_app::service_line::SentCall;

use crate::ai_answers::AiFeatureIo;
use crate::ai_passes::PassUseIo;
use crate::device::Device;
use crate::turn::TurnOut;

#[uniffi::export]
impl Device {
    // A question to the AI service, whose body is made. Coach's turns take the place of this with android.md's step 27.
    pub fn begin_ai_call(
        &self,
        usage: PassUseIo,
        feature: AiFeatureIo,
        label: &str,
        body: String,
    ) -> BegunCallOut {
        let Some(usage) = usage.read() else {
            return BegunCallOut {
                call: None,
                turn: TurnOut::from(&PassUseIo::unread()),
            };
        };
        let (call, turn) = self.0.begin_ai_call(usage, feature.into(), label, Words::new(body));

        BegunCallOut {
            call: call.map(|call| Arc::new(AiCall(call))),
            turn: TurnOut::from(&turn),
        }
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "BegunCall")]
pub struct BegunCallOut {
    pub call: Option<Arc<AiCall>>,
    pub turn: TurnOut,
}

// One question to the AI service and its answer. It says what to do now, and hears what came of that.
#[derive(uniffi::Object)]
pub struct AiCall(ai_call::AiCall);

#[uniffi::export]
impl AiCall {
    // Whether whoever asked is still the one the phone is used by.
    pub fn is_seated(&self) -> bool {
        self.0.is_seated()
    }

    pub fn next(&self) -> NextInCallOut {
        let (next, left_millis) = self.0.next();

        NextInCallOut {
            next: match next {
                CallNext::NeedsPass { expired } => CallNextOut::NeedsPass {
                    usage: PassUseIo::from(self.0.usage()),
                    expired: expired.map(PassNumber::value),
                },
                CallNext::Sends(sent) => CallNextOut::Sends {
                    request: Arc::new(CallRequest::new(sent)),
                },
                CallNext::Waits => CallNextOut::Waits,
                CallNext::Over(over) => CallNextOut::Over { over: over.into() },
            },
            left_millis,
        }
    }

    // The number of the pass that was found, or the code of why there is none, or neither where no answer came.
    pub fn hear_pass(&self, number: Option<u64>, refusal: Option<String>) -> TurnOut {
        TurnOut::from(&self.0.hear_pass(CallRequest::found_pass(number, refusal)))
    }

    pub fn begin_answer(&self, status: u16, content_type: &str) {
        self.0.begin_answer(status, content_type);
    }

    pub fn hear_bytes(&self, bytes: Vec<u8>) -> HeardBytesOut {
        let (words, is_over, turn) = self.0.hear_bytes(&bytes);

        HeardBytesOut {
            words: words.as_str().to_owned(),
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
}

#[derive(uniffi::Record)]
#[uniffi(name = "NextInCall")]
pub struct NextInCallOut {
    pub next: CallNextOut,
    // The longest it takes, or waits, before the call is woken.
    pub left_millis: u64,
}

#[derive(uniffi::Enum)]
#[uniffi(name = "CallNext")]
pub enum CallNextOut {
    NeedsPass {
        usage: PassUseIo,
        expired: Option<u64>,
    },
    Sends {
        request: Arc<CallRequest>,
    },
    Waits,
    Over {
        over: CallOverOut,
    },
}

#[derive(uniffi::Enum)]
#[uniffi(name = "CallOver")]
pub enum CallOverOut {
    // The answer is whole.
    Answered { stop: CallStopOut },
    // The code of what went wrong at the service, or of why it did not answer.
    Failed { code: String },
    Refused { code: String },
    PassRefused { code: String },
    Offline,
    TimedOut,
    Unreadable,
    TurnedOff,
}

impl From<CallOver> for CallOverOut {
    fn from(over: CallOver) -> Self {
        match over {
            CallOver::Answered(end) => CallOverOut::Answered {
                stop: end.stop().into(),
            },
            CallOver::Failed(failure) => CallOverOut::Failed {
                code: failure.code().to_owned(),
            },
            CallOver::NoAnswer(NoAnswer::Refused(refusal)) => CallOverOut::Refused {
                code: refusal.code().to_owned(),
            },
            CallOver::NoAnswer(NoAnswer::PassRefused(refusal)) => CallOverOut::PassRefused {
                code: refusal.code().to_owned(),
            },
            CallOver::NoAnswer(NoAnswer::Offline) => CallOverOut::Offline,
            CallOver::NoAnswer(NoAnswer::TimedOut) => CallOverOut::TimedOut,
            CallOver::NoAnswer(NoAnswer::Unreadable) => CallOverOut::Unreadable,
            CallOver::TurnedOff => CallOverOut::TurnedOff,
        }
    }
}

#[derive(uniffi::Enum)]
#[uniffi(name = "CallStop")]
pub enum CallStopOut {
    Completed,
    ToolCalls,
    Truncated,
    Declined,
}

impl From<Stop> for CallStopOut {
    fn from(stop: Stop) -> Self {
        match stop {
            Stop::Completed => CallStopOut::Completed,
            Stop::ToolCalls => CallStopOut::ToolCalls,
            Stop::Truncated => CallStopOut::Truncated,
            Stop::Declined => CallStopOut::Declined,
        }
    }
}

// What came of some bytes of an answer. Its words are a model's, so whoever holds it prints it nowhere.
#[derive(uniffi::Record)]
#[uniffi(name = "HeardBytes")]
pub struct HeardBytesOut {
    pub words: String,
    // Nothing more of this answer is listened to.
    pub is_over: bool,
    pub turn: TurnOut,
}

// One request to the service, but for its pass. It may hold what a person wrote, so it is no record, which prints what it holds.
#[derive(uniffi::Object)]
pub struct CallRequest(SentCall);

impl CallRequest {
    pub(crate) fn new(sent: SentCall) -> CallRequest {
        CallRequest(sent)
    }

    // The pass a request goes under, as the phone says it: a number, or the code of why there is none, or neither where no answer came.
    pub(crate) fn found_pass(
        number: Option<u64>,
        refusal: Option<String>,
    ) -> Result<PassNumber, DoorFault> {
        match (number, refusal) {
            (Some(number), _) => Ok(PassNumber::new(number)),
            (None, refusal) => Err(CallRequest::lacking_pass(refusal)),
        }
    }

    // Why there is no pass, by its code, or by none where no answer came.
    pub(crate) fn lacking_pass(refusal: Option<String>) -> DoorFault {
        match refusal {
            Some(code) => {
                let refusal = PassRefusal::new(&code).unwrap_or(PassRefusal::Unreadable);
                DoorFault::Refused(refusal)
            }
            None => DoorFault::Lost,
        }
    }
}

#[uniffi::export]
impl CallRequest {
    // Whether it brings something, by PUT, or only gets an answer.
    pub fn is_put(&self) -> bool {
        match self.0.method() {
            Method::Put => true,
            Method::Get => false,
        }
    }

    pub fn path(&self) -> String {
        self.0.path().to_owned()
    }

    pub fn content_type(&self) -> String {
        self.0.content_type().to_owned()
    }

    pub fn body(&self) -> Vec<u8> {
        self.0.body().to_vec()
    }
}
