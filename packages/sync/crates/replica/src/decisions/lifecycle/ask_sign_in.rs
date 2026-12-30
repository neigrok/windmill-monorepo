use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::ProductName;
use sync_core::json::Json;

use crate::errors::{FrameFault, Refusal, Stopped};
use crate::given::Given;
use crate::hooks::questions::{AskedHooks, HookAnswer, HookAnswers, Hooks};
use crate::lineage::offered_work::OfferedWork;
use crate::lineage::pending_work::PendingWork;
use crate::model::device_meta::DeviceMeta;
use crate::model::replica_meta::{ReplicaState, Replicas};
use crate::outcome::{Decided, DecidedAnswer, SignedIn, StoreChange};
use crate::queue::ending::Ending;
use crate::queue::value::Queue;
use crate::store::batch::Batch;
use crate::store::key::Table;
use crate::store::selection::KeySet;
use crate::store::slice::SliceReader;

// What a sign-in would ask of a store nobody is signed in to, which binds nothing and remembers nothing: a host of several stores puts one question for all of them before any binds. Every hold ends before it is counted, as at a sign-in.
#[derive(Clone, Debug)]
pub struct AskSignIn {
    holds_records: BTreeSet<ProductName>,
    hook_answers: HookAnswers,
}

impl AskSignIn {
    pub const NAME: &'static str = "askSignIn";

    // The products the account holds records in, as a hello said: work made in any other joins it unasked.
    pub fn new(holds_records: BTreeSet<ProductName>) -> Self {
        Self {
            holds_records,
            hook_answers: HookAnswers::default(),
        }
    }

    // The same question with what the products answered of their device rows, so far or since.
    pub fn with_hook_answers(self, hook_answers: HookAnswers) -> Self {
        Self {
            hook_answers,
            ..self
        }
    }

    pub(crate) fn with_hook_answer(self, answer: HookAnswer) -> Self {
        let hook_answers = self.hook_answers.with(answer);
        Self {
            hook_answers,
            ..self
        }
    }

    // The arguments of the corpus's step.
    pub fn decode(args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let members = args.as_object().filter(|args| args.holds_only(&["holdsRecords"]));
        let whether = "whether the account holds records, by product, and nothing else";
        let no_products = || FrameFault::shape("args.holdsRecords", whether);
        let products = members.and_then(|members| members.get("holdsRecords"));
        let products = products.and_then(Json::as_object).ok_or_else(no_products)?;

        let mut holds_records = BTreeSet::new();
        for (product, holds) in products.members() {
            let product = ProductName::new(product).map_err(|_| no_products())?;
            if holds.as_bool().ok_or_else(no_products)? {
                holds_records.insert(product);
            }
        }

        Ok(Self::new(holds_records).with_hook_answers(given.take_hook_answers()))
    }

    pub(crate) fn decide(
        &self,
        registry: &Registry,
        hooks: &Hooks,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let device = DeviceMeta::find(reader, registry)?;
        let replicas = Replicas::read(reader, registry)?;
        let (Some(device), Some(replicas)) = (device, replicas) else {
            return Err(Stopped::Lacking);
        };

        if device.sign_out().is_some() {
            return Err(Stopped::Refused(Refusal::SignOutOpen));
        }
        let active = replicas.active().ok_or(Stopped::Refused(Refusal::NotWritable))?;
        let anon = match active.state() {
            ReplicaState::Anon => active,
            ReplicaState::Bound(_) => return Err(Stopped::Refused(Refusal::SignedIn)),
            ReplicaState::Dormant(_) => unreachable!("a dormant replica is never the active one"),
        };

        let queued = [KeySet::replica(Table::OutboxEntry, anon.handle())];
        let queued = Queue::read(reader, registry, &queued, &Ending::none())?;
        let hooks = AskedHooks::new(hooks, &self.hook_answers);
        let pending = PendingWork::read(reader, registry, hooks, anon.handle())?;
        let offered = OfferedWork::new(queued.ok_or(Stopped::Lacking)?.entries(), pending);
        for entry in offered.entries() {
            batch.put(entry);
        }

        let due = offered.questions(registry, &self.holds_records);
        let answer = DecidedAnswer::SignedIn(SignedIn::waiting(due));
        let released = offered.held().iter().fold(StoreChange::new(), StoreChange::with_entry);
        Ok(Decided::new().with_change(released).with_answer(answer))
    }
}
