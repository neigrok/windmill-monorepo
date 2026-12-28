use std::collections::VecDeque;
use std::rc::Rc;

use device_kit::syncing::orders::{Question, Request};
use sync_core::clock::EpochMs;
use sync_core::codes::ErrorCode;
use sync_server::envelope::Answer;
use sync_server::ports::store::Epoch;

use crate::service::Service;

// What becomes of one request on its way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    Answered,
    // It ends before the service heard it.
    Lost,
    // The service heard it and answered, and the line broke before the answer came.
    AnswerLost,
    // Nothing comes, and nothing says so.
    Silent,
    // Its answer takes so many milliseconds.
    Late(u64),
    // The service answers that it does not serve this one, and why.
    Refused(ErrorCode),
    // And that answer takes so many milliseconds.
    RefusedLate(ErrorCode, u64),
    // What stands before the service answers in its place that it is not there.
    BadGateway,
    // A network that wants a person to sign in to it answers in the service's place.
    SignInPage,
}

// What a phone is told of a request, and how long after it was sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Answer {
        after: u64,
        status: u16,
        body: Vec<u8>,
    },
    None {
        after: u64,
    },
    Never,
}

// The way from a phone to one service. Each request takes the next fate that was laid down for its kind, a pull or what is sent, and the last one goes on for every request after.
pub struct Line {
    service: Rc<dyn Service>,
    fates: VecDeque<Fate>,
    pull_fates: VecDeque<Fate>,
    sent: Vec<Request>,
}

impl Line {
    // How long an answer takes where nothing else is laid down.
    const ROUND_TRIP: u64 = 100;

    pub fn new(service: Rc<dyn Service>) -> Line {
        Line {
            service,
            fates: VecDeque::from([Fate::Answered]),
            pull_fates: VecDeque::from([Fate::Answered]),
            sent: vec![],
        }
    }

    // Another service stands at its end from now on.
    pub fn reach(&mut self, service: &Rc<dyn Service>) {
        self.service = service.clone();
    }

    pub fn lay_down(&mut self, fates: &[Fate]) {
        self.fates = fates.iter().copied().collect();
    }

    pub fn lay_down_for_pulls(&mut self, fates: &[Fate]) {
        self.pull_fates = fates.iter().copied().collect();
    }

    // Every request that was made, in order.
    pub fn sent(&self) -> &[Request] {
        &self.sent
    }

    pub fn carry(&mut self, request: &Request, server_now: u64) -> Reply {
        self.sent.push(request.clone());
        let after = Line::ROUND_TRIP;

        let fates = match request.question() {
            Question::Hello | Question::Push(_) => &mut self.fates,
            Question::Pull(_) => &mut self.pull_fates,
        };
        let fate = match fates.len() {
            1 => fates.front().copied(),
            _ => fates.pop_front(),
        };
        let answered = |after: u64| {
            let (status, body) = self.service.answer(request, server_now);
            Reply::Answer {
                after,
                status,
                body,
            }
        };
        let refused = |code: ErrorCode, after: u64| {
            let epoch = Epoch::new("ep-1").unwrap();
            let server_now = EpochMs::new(server_now).unwrap();
            let refused = match code {
                // Of who asks it says something only once it knows them.
                ErrorCode::ReplicaForeign | ErrorCode::ReplicaForked | ErrorCode::Gap => {
                    Answer::error(code, Some(request.account()), &epoch, server_now)
                }
                ErrorCode::Malformed
                | ErrorCode::Unauthenticated
                | ErrorCode::AccountMismatch
                | ErrorCode::RequestTooLarge
                | ErrorCode::UpgradeRequired
                | ErrorCode::Unavailable => Answer::refused(code, &epoch, server_now),
            };
            Reply::Answer {
                after,
                status: refused.status().get(),
                body: refused.body().as_str().as_bytes().to_vec(),
            }
        };
        match fate.unwrap() {
            Fate::Answered => answered(after),
            Fate::Late(after) => answered(after),
            Fate::Lost => Reply::None { after },
            Fate::AnswerLost => {
                answered(after);
                Reply::None { after }
            }
            Fate::Silent => Reply::Never,
            Fate::Refused(code) => refused(code, after),
            Fate::RefusedLate(code, after) => refused(code, after),
            Fate::BadGateway => Reply::Answer {
                after,
                status: 502,
                body: b"<!doctype html><title>Bad gateway</title>".to_vec(),
            },
            Fate::SignInPage => Reply::Answer {
                after,
                status: 200,
                body: b"<!doctype html><title>Welcome to the Big Hotel</title>".to_vec(),
            },
        }
    }
}
