use std::sync::{Arc, Mutex, PoisonError};

use device_ai::doors::DoorFault;
use device_ai::passes::{PassDesk, PassNumber};
use device_ai::service::{Ask, ServiceHeard};
use device_ai::wire::allowance::Allowance;
use device_ai::wire::answer::{Awaited, CallAnswer};
use device_ai::wire::request::{CallRequest, Method};

// What a request to the service is made of, but for its pass.
#[derive(Clone, PartialEq, Eq)]
pub struct SentCall {
    method: Method,
    path: String,
    content_type: &'static str,
    body: Vec<u8>,
}

impl SentCall {
    fn new(request: &CallRequest<'_>) -> SentCall {
        let body = request.body();

        SentCall {
            method: request.method(),
            path: request.path().to_owned(),
            content_type: body.map_or("", |body| body.content_type()),
            body: body.map_or(Vec::new(), |body| body.bytes().to_vec()),
        }
    }

    pub fn method(&self) -> Method {
        self.method
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn content_type(&self) -> &'static str {
        self.content_type
    }

    pub fn body(&self) -> &[u8] {
        &self.body
    }
}

// What an ask needs of the phone.
#[derive(Clone, PartialEq, Eq)]
pub enum LineNeed {
    // A pass is found, and `expired` is the one that the service would not take any more.
    Pass { expired: Option<PassNumber> },
    Sends(SentCall),
}

// Between what is asked of the AI service and the bytes that go and come: the request of an ask, the pass it went under, and its answer as it is read. When to ask again is no matter of its own.
pub struct ServiceLine {
    label: Box<str>,
    passes: Arc<Mutex<PassDesk>>,
    // The pass that the last request went under.
    pass: Option<PassNumber>,
    awaited: Option<Awaited>,
    answer: Option<CallAnswer>,
}

impl ServiceLine {
    // The label tells the service what the caller is doing, for its own figures.
    pub fn new(label: &str, passes: Arc<Mutex<PassDesk>>) -> ServiceLine {
        ServiceLine {
            label: label.into(),
            passes,
            pass: None,
            awaited: None,
            answer: None,
        }
    }

    pub fn need(&mut self, ask: Ask<'_>) -> LineNeed {
        let request = match ask {
            Ask::Pass { is_renewed } => {
                return LineNeed::Pass {
                    expired: self.pass.filter(|_| is_renewed),
                };
            }
            Ask::Words(words) => CallRequest::words(words, &self.label),
            Ask::Picture(picture) => CallRequest::picture(picture),
            Ask::Answer { call, after } => CallRequest::answer(call, after),
        };

        self.awaited = Some(request.awaited().clone());
        self.answer = None;
        LineNeed::Sends(SentCall::new(&request))
    }

    // The pass that was found, or why there is none.
    pub fn hear_pass(&mut self, found: Result<PassNumber, DoorFault>) -> ServiceHeard {
        match found {
            Ok(number) => {
                self.pass = Some(number);
                ServiceHeard::PassReady
            }
            Err(DoorFault::Refused(refusal)) => ServiceHeard::PassRefused(refusal),
            Err(DoorFault::Lost) => ServiceHeard::Lost,
        }
    }

    // An answer has begun, by its status and the kind of its body.
    pub fn begin_answer(&mut self, status: u16, content_type: &str) {
        let awaited = self.awaited.as_ref();
        self.answer = awaited.map(|awaited| CallAnswer::new(awaited, status, content_type));
    }

    // What the next bytes of the answer say, or none where no answer has begun.
    pub fn hear_bytes(&mut self, bytes: &[u8]) -> Option<Vec<ServiceHeard>> {
        let heard = self.answer.as_mut()?.hear(bytes);
        self.forget_spent_pass(&heard);

        Some(heard)
    }

    // The answer has ended or broken off, or none has begun.
    pub fn end_answer(&mut self) -> Option<ServiceHeard> {
        let heard = match &mut self.answer {
            Some(answer) => answer.end(),
            None => Some(ServiceHeard::Lost),
        };
        self.forget_spent_pass(heard.as_slice());

        heard
    }

    // Whether nothing more of the answer is to be listened to.
    pub fn is_over(&self) -> bool {
        self.answer.as_ref().is_none_or(CallAnswer::is_over)
    }

    // What the service said is left, where its last answer told it.
    pub fn allowance(&self) -> Option<Allowance> {
        self.answer.as_ref()?.allowance()
    }

    // A pass says what its person had left as it was signed, so whoever asks next gets a new one.
    fn forget_spent_pass(&self, heard: &[ServiceHeard]) {
        let is_spent = heard.iter().any(|heard| match heard {
            ServiceHeard::Refused(refusal) => refusal.is_spent(),
            ServiceHeard::PassReady
            | ServiceHeard::PassRefused(_)
            | ServiceHeard::PictureKept
            | ServiceHeard::Event(_)
            | ServiceHeard::Lost
            | ServiceHeard::Unreadable => false,
        });

        if is_spent {
            self.passes.lock().unwrap_or_else(PoisonError::into_inner).forget();
        }
    }
}
