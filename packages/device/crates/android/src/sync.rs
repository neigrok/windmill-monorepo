use std::sync::Arc;

use device_app::turn::{Lane, LaneOrder};
use device_kit::syncing::awaits::Awaits;
use device_kit::syncing::orders::{AskId, Heard, Order, Request, Socket, SocketId, Speaker};
use sync_replica::clock::ClockReading;

use crate::turn::TurnOut;

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "LaneName")]
pub enum LaneIo {
    Journal,
    Gym,
    Roadmap,
}

impl From<Lane> for LaneIo {
    fn from(lane: Lane) -> Self {
        match lane {
            Lane::Journal => LaneIo::Journal,
            Lane::Gym => LaneIo::Gym,
            Lane::Roadmap => LaneIo::Roadmap,
        }
    }
}

impl From<LaneIo> for Lane {
    fn from(lane: LaneIo) -> Self {
        match lane {
            LaneIo::Journal => Lane::Journal,
            LaneIo::Gym => Lane::Gym,
            LaneIo::Roadmap => Lane::Roadmap,
        }
    }
}

// What the rest of a store waits for, where not all that its service holds of it is here.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "Awaits")]
pub enum AwaitsOut {
    // It comes by itself.
    Answers,
    Network,
    // The session of its account has ended.
    SignIn,
    // The service has no more answers for this version of the app.
    Update,
}

impl From<Awaits> for AwaitsOut {
    fn from(awaits: Awaits) -> Self {
        match awaits {
            Awaits::Answers => AwaitsOut::Answers,
            Awaits::Network => AwaitsOut::Network,
            Awaits::SignIn => AwaitsOut::SignIn,
            Awaits::Update => AwaitsOut::Update,
        }
    }
}

// The phone's two clocks at one instant, read here and handed back with an answer.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "Moment")]
pub struct MomentIo {
    pub wall: u64,
    pub since_boot: u64,
    pub boot: String,
}

impl From<ClockReading> for MomentIo {
    fn from(moment: ClockReading) -> Self {
        MomentIo {
            wall: moment.wall(),
            since_boot: moment.mono(),
            boot: moment.boot().to_owned(),
        }
    }
}

impl From<MomentIo> for ClockReading {
    fn from(moment: MomentIo) -> Self {
        ClockReading::new(moment.wall, moment.since_boot, &moment.boot)
    }
}

// As whom a service is asked: with the credential of an account, or with none, where it shows what its owner lets everybody see.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "Speaker")]
pub enum SpeakerOut {
    Nobody,
    Account { id: String },
}

impl From<&Speaker> for SpeakerOut {
    fn from(speaker: &Speaker) -> Self {
        match speaker {
            Speaker::Nobody => SpeakerOut::Nobody,
            Speaker::Account(account) => SpeakerOut::Account {
                id: account.as_str().to_owned(),
            },
        }
    }
}

// One request, whole but for the credential, which is the speaker's. One with a body is posted, and one without is got.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "SyncRequest")]
pub struct RequestOut {
    pub ask: u64,
    pub path: String,
    pub speaker: SpeakerOut,
    // What the header `Sync-Schema` says.
    pub schema: u64,
    pub body: Option<String>,
    // An answer that is longer than so many bytes is no answer.
    pub longest_answer: u64,
}

impl RequestOut {
    pub fn new(lane: Lane, request: &Request) -> RequestOut {
        RequestOut {
            ask: request.ask().number(),
            path: format!("/{}{}", lane.product(), request.path()),
            speaker: SpeakerOut::from(request.speaker()),
            schema: request.schema(),
            body: request.body().map(str::to_owned),
            longest_answer: u64::try_from(request.longest_answer().get()).unwrap_or(u64::MAX),
        }
    }
}

// The socket by which a service tells of a change as it is made, whole but for the credential, which is the account's.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
#[uniffi(name = "SyncSocket")]
pub struct SocketOut {
    pub socket: u64,
    pub path: String,
    pub account: String,
}

impl SocketOut {
    fn new(lane: Lane, socket: &Socket) -> SocketOut {
        SocketOut {
            socket: socket.id().number(),
            path: format!("/{}{}", lane.product(), socket.path()),
            account: socket.account().as_str().to_owned(),
        }
    }
}

// What is to be done for a lane, by whoever decides nothing of it. A lane has one timer: a new `WakeAfter` takes the place of the one before it, and `Rest` ends it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
#[uniffi(name = "Order")]
pub enum OrderOut {
    Send {
        lane: LaneIo,
        request: RequestOut,
    },
    // Nobody waits for this answer any more.
    GiveUp {
        lane: LaneIo,
        ask: u64,
    },
    WakeAfter {
        lane: LaneIo,
        millis: u64,
    },
    Rest {
        lane: LaneIo,
    },
    OpenLive {
        lane: LaneIo,
        socket: SocketOut,
    },
    SendLive {
        lane: LaneIo,
        socket: u64,
        text: String,
    },
    // Nothing more of it is said to the lane, not even that it ended.
    CloseLive {
        lane: LaneIo,
        socket: u64,
    },
}

impl From<&LaneOrder> for OrderOut {
    fn from(ordered: &LaneOrder) -> Self {
        let lane = LaneIo::from(ordered.lane());
        match ordered.order() {
            Order::Send(request) => OrderOut::Send {
                lane,
                request: RequestOut::new(ordered.lane(), request),
            },
            Order::GiveUp(ask) => OrderOut::GiveUp {
                lane,
                ask: ask.number(),
            },
            Order::WakeAfter(after) => OrderOut::WakeAfter {
                lane,
                millis: u64::try_from(after.as_millis()).unwrap_or(u64::MAX),
            },
            Order::Rest => OrderOut::Rest { lane },
            Order::OpenLive(socket) => OrderOut::OpenLive {
                lane,
                socket: SocketOut::new(ordered.lane(), socket),
            },
            Order::SendLive { socket, text } => OrderOut::SendLive {
                lane,
                socket: socket.number(),
                text: text.to_string(),
            },
            Order::CloseLive(socket) => OrderOut::CloseLive {
                lane,
                socket: socket.number(),
            },
        }
    }
}

// An answer as it was read, which stays here until it is said to its lane.
#[derive(uniffi::Object)]
#[uniffi(name = "Received")]
pub struct ReceivedIo(pub(crate) Heard);

#[derive(uniffi::Record)]
#[uniffi(name = "Receiving")]
pub struct ReceivedOut {
    pub received: Arc<ReceivedIo>,
    pub turn: TurnOut,
}

// What came to a lane from outside.
#[derive(uniffi::Enum)]
#[uniffi(name = "Heard")]
pub enum HeardIn {
    // An answer that was read before it is said.
    Received { received: Arc<ReceivedIo> },
    NoAnswer { ask: u64 },
    LiveOpened { socket: u64 },
    LiveMessage { socket: u64, text: String },
    // It did not open, or it ended.
    LiveEnded { socket: u64 },
    Woke,
    InFront,
    Behind,
    NetworkBack,
    NetworkGone,
}

impl From<HeardIn> for Heard {
    fn from(heard: HeardIn) -> Self {
        match heard {
            HeardIn::Received { received } => received.0.clone(),
            HeardIn::NoAnswer { ask } => Heard::NoAnswer(AskId::new(ask)),
            HeardIn::LiveOpened { socket } => Heard::LiveOpened(SocketId::new(socket)),
            HeardIn::LiveMessage { socket, text } => Heard::LiveMessage {
                socket: SocketId::new(socket),
                bytes: text.into_bytes(),
            },
            HeardIn::LiveEnded { socket } => Heard::LiveEnded(SocketId::new(socket)),
            HeardIn::Woke => Heard::Woke,
            HeardIn::InFront => Heard::InFront,
            HeardIn::Behind => Heard::Behind,
            HeardIn::NetworkBack => Heard::NetworkBack,
            HeardIn::NetworkGone => Heard::NetworkGone,
        }
    }
}
