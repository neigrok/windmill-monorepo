use std::collections::VecDeque;
use std::mem;
use std::rc::Rc;

use device_kit::syncing::orders::{Question, Request, Socket, SocketId};
use sync_core::clock::EpochMs;
use sync_core::codes::ErrorCode;
use sync_server::envelope::Answer;
use sync_server::ports::store::Epoch;

use crate::service::{LiveService, Service};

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
    // Or that it is asked too often.
    TooManyRequests,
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

// What becomes of a socket that a phone opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocketFate {
    Opens,
    Refused,
    // Nothing comes, and nothing says so.
    Silent,
}

// One socket that is open, by the number its store gave it and the one its service did.
struct Connected {
    socket: SocketId,
    served: u64,
    // Nothing passes any more, and nobody was told.
    is_mute: bool,
}

// The way from a phone to one service. Each request takes the next fate that was laid down for its kind, a pull or what is sent, and the last one goes on for every request after.
pub struct Line {
    service: Rc<dyn Service>,
    fates: VecDeque<Fate>,
    pull_fates: VecDeque<Fate>,
    sent: Vec<Request>,
    socket_fate: SocketFate,
    connected: Vec<Connected>,
    // What was done with sockets and said over them by the phone, in order.
    said: Vec<String>,
}

impl Line {
    // How long an answer takes where nothing else is laid down.
    pub const ROUND_TRIP: u64 = 100;

    pub fn new(service: Rc<dyn Service>) -> Line {
        Line {
            service,
            fates: VecDeque::from([Fate::Answered]),
            pull_fates: VecDeque::from([Fate::Answered]),
            sent: vec![],
            socket_fate: SocketFate::Opens,
            connected: vec![],
            said: vec![],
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

    pub fn lay_down_for_sockets(&mut self, fate: SocketFate) {
        self.socket_fate = fate;
    }

    // Whether the socket opens, or none where nobody is ever told.
    pub fn connect(&mut self, socket: &Socket, server_now: u64) -> Option<bool> {
        self.said.push(format!("opens as {}", socket.account().as_str()));

        // It is opened in the version that the requests are made in.
        let asked = self.sent.last().unwrap();
        assert_eq!(
            socket.path(),
            format!("/v1/sync/live?schema={}", asked.schema())
        );

        let served = match self.socket_fate {
            SocketFate::Opens => self.service.live().and_then(|live| live.open(socket, server_now)),
            SocketFate::Refused => None,
            SocketFate::Silent => return None,
        };
        if let Some(served) = served {
            self.connected.push(Connected {
                socket: socket.id(),
                served,
                is_mute: false,
            });
        }
        Some(served.is_some())
    }

    pub fn say(&mut self, socket: SocketId, text: &str) {
        self.said.push(text.to_owned());

        let connected = self.connected.iter().find(|connected| connected.socket == socket);
        if let Some(connected) = connected.filter(|connected| !connected.is_mute) {
            self.sockets().hear(connected.served, text);
        }
    }

    pub fn hang_up(&mut self, socket: SocketId) {
        self.said.push(String::from("closes"));

        let live = self.service.live();
        for connected in self.connected.extract_if(.., |connected| connected.socket == socket) {
            live.unwrap().hang_up(connected.served);
        }
    }

    // Of a service that opened one of them.
    fn sockets(&self) -> &dyn LiveService {
        self.service.live().unwrap()
    }

    // What comes over the sockets: a text of one, or none where it ended.
    pub fn brought(&mut self) -> Vec<(SocketId, Option<String>)> {
        let mut brought = vec![];
        for connected in self.connected.iter().filter(|connected| !connected.is_mute) {
            match self.sockets().says(connected.served) {
                Some(texts) => {
                    let texts = texts.into_iter().map(|text| (connected.socket, Some(text)));
                    brought.extend(texts);
                }
                None => brought.push((connected.socket, None)),
            }
        }

        let ended = brought.iter().filter(|(_, text)| text.is_none());
        let ended: Vec<SocketId> = ended.map(|(socket, _)| *socket).collect();
        self.connected.retain(|connected| !ended.contains(&connected.socket));
        brought
    }

    // Every socket breaks, and the phone hears of it.
    pub fn break_sockets(&mut self) {
        for connected in &self.connected {
            self.sockets().hang_up(connected.served);
        }
    }

    // Nothing passes over the sockets that are open, and nobody is told.
    pub fn mute_sockets(&mut self) {
        for connected in &mut self.connected {
            connected.is_mute = true;
        }
    }

    // The sockets that are open, by the numbers their store gave them.
    pub fn open_sockets(&self) -> Vec<SocketId> {
        self.connected.iter().map(|connected| connected.socket).collect()
    }

    // What the phone did with its sockets and said over them since this was last asked.
    pub fn take_said(&mut self) -> Vec<String> {
        mem::take(&mut self.said)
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
                    Answer::error(code, request.speaker().account(), &epoch, server_now)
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
            Fate::TooManyRequests => Reply::Answer {
                after,
                status: 429,
                body: b"<!doctype html><title>Too many requests</title>".to_vec(),
            },
            Fate::SignInPage => Reply::Answer {
                after,
                status: 200,
                body: b"<!doctype html><title>Welcome to the Big Hotel</title>".to_vec(),
            },
        }
    }
}
