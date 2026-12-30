use std::time::Duration;

use sync_core::id::AccountId;
use sync_core::jcs::Canonical;
use sync_core::limits::{ByteCount, HELLO_RESPONSE_MAX_BYTES, SCOPED_RESPONSE_MAX_BYTES};
use sync_replica::model::replica_meta::Binding;
use sync_replica::outcome::{Decided, Telemetry};
use sync_replica::puller::pull_answer::PullAnswer;
use sync_replica::sender::server_answer::ServerAnswer;

use crate::errors::StoreError;

// The number one store gave a request, by which its answer is told from one that nobody waits for any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AskId(u64);

impl AskId {
    pub fn new(number: u64) -> AskId {
        AskId(number)
    }

    pub fn number(self) -> u64 {
        self.0
    }
}

// The number one store gave a socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SocketId(u64);

impl SocketId {
    pub fn new(number: u64) -> SocketId {
        SocketId(number)
    }

    pub fn number(self) -> u64 {
        self.0
    }
}

// As whom a service is asked. Where nobody is signed in it shows what its owner lets everybody see, and takes nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Speaker {
    Nobody,
    Account(AccountId),
}

impl Speaker {
    pub fn new(binding: &Binding) -> Speaker {
        match binding.account() {
            Some(account) => Speaker::Account(account.clone()),
            None => Speaker::Nobody,
        }
    }

    pub fn account(&self) -> Option<&AccountId> {
        match self {
            Speaker::Nobody => None,
            Speaker::Account(account) => Some(account),
        }
    }
}

// The socket by which a service tells of a change as it is made, whole but for the credential. It is kept for an account alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Socket {
    id: SocketId,
    account: AccountId,
    schema: u64,
}

impl Socket {
    pub fn new(id: SocketId, account: AccountId, schema: u64) -> Socket {
        Socket {
            id,
            account,
            schema,
        }
    }

    pub fn id(&self) -> SocketId {
        self.id
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    // Where the door stands, below the path its product's service is served at. A browser may set no header there, so the version of the registry goes in the path.
    pub fn path(&self) -> String {
        format!("/v1/sync/live?schema={}", self.schema)
    }
}

// What a request asks of its product's service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Question {
    Hello,
    Push(Canonical),
    Pull(Canonical),
}

// One request, whole but for the credential, which goes by the name of the account it is made as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    ask: AskId,
    question: Question,
    speaker: Speaker,
    schema: u64,
}

impl Request {
    pub fn new(ask: AskId, question: Question, speaker: Speaker, schema: u64) -> Request {
        Request {
            ask,
            question,
            speaker,
            schema,
        }
    }

    pub fn ask(&self) -> AskId {
        self.ask
    }

    pub fn question(&self) -> &Question {
        &self.question
    }

    pub fn speaker(&self) -> &Speaker {
        &self.speaker
    }

    // The version of the registry, which goes in the header `Sync-Schema`.
    pub fn schema(&self) -> u64 {
        self.schema
    }

    // Where the door stands, below the path its product's service is served at.
    pub fn path(&self) -> &'static str {
        match &self.question {
            Question::Hello => "/v1/sync/hello",
            Question::Push(_) => "/v1/sync/push",
            Question::Pull(_) => "/v1/sync/pull",
        }
    }

    // A request with a body is posted, and one without is got.
    pub fn body(&self) -> Option<&str> {
        match &self.question {
            Question::Hello => None,
            Question::Push(body) | Question::Pull(body) => Some(body.as_str()),
        }
    }

    // How much of an answer is read. One that is longer is no answer of the service's.
    pub fn longest_answer(&self) -> ByteCount {
        match &self.question {
            Question::Hello => HELLO_RESPONSE_MAX_BYTES,
            Question::Push(_) | Question::Pull(_) => SCOPED_RESPONSE_MAX_BYTES,
        }
    }
}

// What a store tells whoever carries its orders out, who decides nothing. A store has one timer: each `WakeAfter` takes the place of the one before it, and `Rest` ends it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    Send(Request),
    // Nobody waits for this answer any more.
    GiveUp(AskId),
    WakeAfter(Duration),
    Rest,
    OpenLive(Socket),
    SendLive { socket: SocketId, text: Box<str> },
    // One that is closed says nothing more, and its end is no news.
    CloseLive(SocketId),
}

// What came to a store from outside.
#[derive(Clone, Debug)]
pub enum Heard {
    // To a hello or to a push.
    Answered { ask: AskId, answer: ServerAnswer },
    Pulled { ask: AskId, answer: PullAnswer },
    NoAnswer(AskId),
    LiveOpened(SocketId),
    LiveMessage { socket: SocketId, bytes: Vec<u8> },
    // It did not open, or it ended.
    LiveEnded(SocketId),
    // The timer that was ordered fired.
    Woke,
    // The app came to the front, or its process began there.
    InFront,
    // The app left the front.
    Behind,
    NetworkBack,
    // The phone has no network any more.
    NetworkGone,
}

// What came of one step of a store.
#[derive(Debug, Default)]
pub struct Stepped {
    orders: Vec<Order>,
    has_more: bool,
    has_changed: bool,
    told: Vec<Telemetry>,
    failures: Vec<StoreError>,
}

impl Stepped {
    pub fn orders(&self) -> &[Order] {
        &self.orders
    }

    // Whether another step is to be made at once. The orders of the last of them are whole.
    pub fn has_more(&self) -> bool {
        self.has_more
    }

    // Whether what is shown of the store is to be read again.
    pub fn has_changed(&self) -> bool {
        self.has_changed
    }

    pub fn told(&self) -> &[Telemetry] {
        &self.told
    }

    // What went wrong and is made good later by the store itself.
    pub fn failures(&self) -> &[StoreError] {
        &self.failures
    }

    pub fn with_order(mut self, order: Order) -> Stepped {
        self.orders.push(order);
        self
    }

    pub fn with_more(self) -> Stepped {
        Stepped {
            has_more: true,
            ..self
        }
    }

    pub fn with_failure(mut self, failure: StoreError) -> Stepped {
        self.failures.push(failure);
        self
    }

    pub fn with_change(self) -> Stepped {
        Stepped {
            has_changed: true,
            ..self
        }
    }

    pub fn with_told(mut self, told: &[Telemetry]) -> Stepped {
        self.told.extend_from_slice(told);
        self
    }

    // What the two of them have to say, as one.
    pub fn followed_by(mut self, next: Stepped) -> Stepped {
        self.orders.extend(next.orders);
        self.told.extend(next.told);
        self.failures.extend(next.failures);

        Stepped {
            has_more: self.has_more || next.has_more,
            has_changed: self.has_changed || next.has_changed,
            ..self
        }
    }

    pub(crate) fn with_turn(self, decided: &Decided) -> Stepped {
        let stepped = self.with_told(decided.telemetry());

        // Where the end of a first pull brought no record, a screen still learns that this is all there is.
        let has_moved = decided.change().is_some() || !decided.arrived().is_empty();
        if has_moved || decided.replaces_active_replica() {
            return stepped.with_change();
        }
        stepped
    }
}
