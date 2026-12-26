use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::stamp::Stamp;

use crate::errors::{BodyError, Refusal};
use crate::identity::IdKind;
use crate::instance::open::OpenScope;
use crate::instance::value::Instance;
use crate::model::device::Device;
use crate::model::head::Head;
use crate::model::outbox_entry::LocalId;
use crate::model::replica_meta::Binding;
use crate::store::batch::StoreWrite;
use crate::store::selection::Selection;
use crate::store::slice::Slice;
use crate::views::subscription_set::SubscriptionSet;
use crate::views::view::View;

// What one evaluation of a decision answers.
#[derive(Debug, PartialEq)]
pub enum Decision {
    Decided(Decided),
    // What the evaluation could not go on without, and the slice it read, which goes back with the answers added.
    Lacks(Lacks, Slice),
    Refused(Refusal),
    // A stored body no decision goes on past: its table and why, and nothing of the body. Nothing is written.
    Corrupt(BodyError),
}

// Everything a decision wants done. Its writes were held against the slice it read, which went with them.
#[derive(Debug, PartialEq)]
pub struct Decided {
    writes: Vec<StoreWrite>,
    answer: Option<DecidedAnswer>,
    instance: Option<Instance>,
    next: Next,
}

impl Decided {
    // A decision that wants nothing done, which each `with_` adds to.
    pub(crate) fn new() -> Self {
        Self {
            writes: Vec::new(),
            answer: None,
            instance: None,
            next: Next::new(),
        }
    }

    pub(crate) fn with_writes(self, writes: Vec<StoreWrite>) -> Self {
        Self { writes, ..self }
    }

    pub(crate) fn with_answer(self, answer: DecidedAnswer) -> Self {
        Self {
            answer: Some(answer),
            ..self
        }
    }

    pub(crate) fn with_instance(self, instance: Instance) -> Self {
        Self {
            instance: Some(instance),
            ..self
        }
    }

    pub(crate) fn with_next(self, next: Next) -> Self {
        Self { next, ..self }
    }

    // What a store that held the slice has to apply, in order.
    pub fn writes(&self) -> &[StoreWrite] {
        &self.writes
    }

    // What its request answers whoever asked; none where the request answers nothing.
    pub fn answer(&self) -> Option<&DecidedAnswer> {
        self.answer.as_ref()
    }

    // The instance to adopt once the writes are in; none where the request took none.
    pub fn instance(&self) -> Option<&Instance> {
        self.instance.as_ref()
    }

    pub fn next(&self) -> &Next {
        &self.next
    }
}

// What a decision answers whoever asked for it, of a closed list, each as the corpus's step of its request answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecidedAnswer {
    // The scope a subscribe named is known gone, which is final: it is held open and never pulled.
    Gone,
    Commit(CommitAnswer),
}

impl DecidedAnswer {
    pub fn canonical(&self) -> Canonical {
        match self {
            Self::Gone => Canonical::new(&Json::String("gone".into())),
            Self::Commit(answer) => answer.canonical(),
        }
    }
}

// What a commit answers: the receipt of a gesture it wrote, or the law's local refusal, which is a result and no failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommitAnswer {
    // The entries the gesture was enqueued as, in order, none where it wrote nothing, and its stamp.
    Committed {
        local_ids: Vec<LocalId>,
        stamp: Stamp,
    },
    Refused(LocalRefusal),
}

impl CommitAnswer {
    // The corpus's form of a commit's answer. `retired` names the held gestures a commit ended, which no commit ends yet.
    pub fn canonical(&self) -> Canonical {
        let answer = match self {
            Self::Committed { local_ids, stamp } => {
                let local_ids = local_ids.iter().map(|id| Json::String(id.text().into()));
                ObjectBuilder::new()
                    .json("localIds", Json::Array(local_ids.collect()))
                    .json("retired", Json::Array(Box::new([])))
                    .json("stamp", stamp.to_json())
            }
            Self::Refused(refusal) => ObjectBuilder::new().str("refused", refusal.code()),
        };
        Canonical::new(&answer.object())
    }
}

// Why a commit wrote nothing though its request was sound, of the law's closed list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalRefusal {
    // The scope is a tree, or an overlay of one, that the store knows gone or not found, or whose governing record is dead in what is stored.
    ScopeDead,
    // An intent of the gesture would not fit a push alone. A notice holds what the gesture wrote, and nothing else is written.
    TooLarge,
}

impl LocalRefusal {
    pub fn code(self) -> &'static str {
        match self {
            Self::ScopeDead => "scope-dead",
            Self::TooLarge => "too-large",
        }
    }
}

// What the engine does now, which a decision answers and a preparation too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Next {
    send: Vec<Outbound>,
}

impl Next {
    // Nothing to do.
    pub(crate) fn new() -> Self {
        Self { send: Vec::new() }
    }

    pub(crate) fn with_send(mut self, outbound: Outbound) -> Self {
        self.send.push(outbound);
        self
    }

    // What the host sends, in order.
    pub fn send(&self) -> &[Outbound] {
        &self.send
    }
}

// What a host sends for the engine, of a closed list: so far what its tab tells the other tabs of its store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outbound {
    // The scopes this tab holds open, in the order it opened them.
    Scopes(Vec<OpenScope>),
}

impl Outbound {
    // The post as the store's channel carries it, to which its host adds the id it posts under.
    pub fn canonical(&self) -> Canonical {
        match self {
            Self::Scopes(scopes) => {
                let scopes =
                    scopes.iter().map(|scope| Json::String(scope.scope().to_string().into()));
                let post = ObjectBuilder::new()
                    .json("scopes", Json::Array(scopes.collect()))
                    .str("type", "scopes");
                Canonical::new(&post.object())
            }
        }
    }
}

// What a preparation answers: the instance to adopt, and what the engine does now. It read no store and wrote none.
#[derive(Debug, PartialEq)]
pub struct Prepared {
    instance: Instance,
    next: Next,
}

impl Prepared {
    pub(crate) fn new(instance: Instance, next: Next) -> Self {
        Self { instance, next }
    }

    pub fn instance(&self) -> &Instance {
        &self.instance
    }

    pub fn next(&self) -> &Next {
        &self.next
    }
}

// What an evaluation could not go on without: every selection of the level it reached, so that one load brings them all, or an id its host mints, asked for once every row is in.
#[derive(Debug, PartialEq)]
pub struct Lacks {
    rows: Vec<Selection>,
    ids: Vec<IdKind>,
}

impl Lacks {
    pub(crate) fn new(rows: Vec<Selection>) -> Self {
        Self {
            rows,
            ids: Vec::new(),
        }
    }

    pub(crate) fn with_id(mut self, kind: IdKind) -> Self {
        self.ids.push(kind);
        self
    }

    pub fn rows(&self) -> &[Selection] {
        &self.rows
    }

    // The ids its host mints and hands the same call again with, one of each kind named.
    pub fn ids(&self) -> &[IdKind] {
        &self.ids
    }
}

// What one evaluation of a query answers. A read has no writes and no slice to give back: it borrowed the one it read.
#[derive(Debug)]
pub enum Reading {
    Answered(Answer),
    Lacks(Lacks),
    // The gate of a write turned away, as a decision is: nothing was to be written, and its caller hears the code.
    Refused(Refusal),
    // A stored body no reading goes on past: its table and why, and nothing of the body.
    Corrupt(BodyError),
}

// What a call answers its caller.
#[derive(Debug)]
pub enum Answer {
    Device(Box<Device>),
    View(View),
    Subscriptions(SubscriptionSet),
    // None in a store of no active replica.
    Binding(Option<Binding>),
    Head(Box<Head>),
}

impl Answer {
    // The answer as it leaves the library: the corpus's canonical device, what the corpus's step of the query answers, or the form of a value no step answers.
    pub fn canonical(&self) -> Canonical {
        match self {
            Self::Device(device) => device.canonical(),
            Self::View(view) => view.canonical(),
            Self::Subscriptions(set) => set.canonical(),
            Self::Binding(Some(binding)) => Canonical::new(&binding.to_json()),
            Self::Binding(None) => Canonical::new(&Json::Null),
            Self::Head(head) => head.canonical(),
        }
    }
}
