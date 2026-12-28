use sync_core::id::{GestureId, ReplicaId};

use crate::clock::ClockReading;
use crate::errors::FrameFault;
use crate::hooks::questions::HookAnswers;
use crate::instance::actor::EngineActor;
use crate::instance::value::Instance;
use crate::model::device_meta::ForkGuard;
use crate::store::key::Key;

// What a host gives a call beside its arguments: the instance of its tab, the clocks read once for the call, the gesture ids it minted for it, random bytes, and for the lifecycle the replica ids, actors and fork guards it minted. A request or a query takes from it what it reads, and what none of them took is a fault of the call: nothing a host hands over is passed by unread.
#[derive(Debug)]
pub struct Given {
    instance: Option<Instance>,
    moment: Option<ClockReading>,
    gesture_ids: Option<Vec<GestureId>>,
    draws: Option<Vec<u8>>,
    body: Option<Vec<u8>>,
    replica_ids: Option<Vec<ReplicaId>>,
    actors: Option<Vec<EngineActor>>,
    fork_guards: Option<Vec<ForkGuard>>,
    keyed_through: Option<Key>,
    hook_answers: Option<HookAnswers>,
}

impl Given {
    pub fn new(
        instance: Option<Instance>,
        moment: Option<ClockReading>,
        gesture_ids: Option<Vec<GestureId>>,
        draws: Option<Vec<u8>>,
    ) -> Self {
        Self {
            instance,
            moment,
            gesture_ids,
            draws,
            body: None,
            replica_ids: None,
            actors: None,
            fork_guards: None,
            keyed_through: None,
            hook_answers: None,
        }
    }

    // With the replica ids, the actors and the fork guards its host minted for a call of the lifecycle, each in the order it may take them.
    pub fn with_minted(
        self,
        replica_ids: Option<Vec<ReplicaId>>,
        actors: Option<Vec<EngineActor>>,
        fork_guards: Option<Vec<ForkGuard>>,
    ) -> Self {
        Self {
            replica_ids,
            actors,
            fork_guards,
            ..self
        }
    }

    // With the body of an answer of the server, as its bytes came.
    pub fn with_body(self, body: Option<Vec<u8>>) -> Self {
        Self { body, ..self }
    }

    // With the key the last turn of an engine start keyed the store through, which its host hands back as it was answered.
    pub fn with_keyed_through(self, keyed_through: Option<Key>) -> Self {
        Self {
            keyed_through,
            ..self
        }
    }

    // With what its products answered of the questions the call asked so far.
    pub fn with_hook_answers(self, hook_answers: Option<HookAnswers>) -> Self {
        Self {
            hook_answers,
            ..self
        }
    }

    // The instance, for a call that reads it. One handed none has not said whose tab asks.
    pub fn take_instance(&mut self) -> Result<Instance, FrameFault> {
        let missing = FrameFault::shape("args.instance", "the instance its host holds");
        self.instance.take().ok_or(missing)
    }

    // The clocks' reading, for a call that reads it. One handed none has not said when it was made.
    pub fn take_moment(&mut self) -> Result<ClockReading, FrameFault> {
        let missing = FrameFault::shape("args.moment", "the clocks' reading its host took");
        self.moment.take().ok_or(missing)
    }

    // The gesture ids its host minted, for a call that may name a gesture: none of them yet, where the host waits to be asked.
    pub fn take_gesture_ids(&mut self) -> Result<Vec<GestureId>, FrameFault> {
        let missing = FrameFault::shape(
            "args.gestureIds",
            "the gesture ids its host minted for it, which may be none",
        );
        self.gesture_ids.take().ok_or(missing)
    }

    // The random bytes its host drew, for a call that may mint a record's id: none of them yet, where the host waits to be asked.
    pub fn take_draws(&mut self) -> Result<Vec<u8>, FrameFault> {
        let missing = FrameFault::shape(
            "args.draws",
            "the random bytes its host drew for it, which may be none",
        );
        self.draws.take().ok_or(missing)
    }

    // The body of the server's answer, for a call that takes one in.
    pub fn take_body(&mut self) -> Result<Vec<u8>, FrameFault> {
        let missing = FrameFault::shape("args.body", "the bytes the server answered");
        self.body.take().ok_or(missing)
    }

    // The replica ids its host minted, for a call that may make or re-identify a replica: none where its host gave none and waits to be asked.
    pub fn take_replica_ids(&mut self) -> Vec<ReplicaId> {
        self.replica_ids.take().unwrap_or_default()
    }

    // The actors its host minted, for a call whose instance takes a new one.
    pub fn take_actors(&mut self) -> Vec<EngineActor> {
        self.actors.take().unwrap_or_default()
    }

    // The fork guards its host minted, for a call that may give the store a new one.
    pub fn take_fork_guards(&mut self) -> Vec<ForkGuard> {
        self.fork_guards.take().unwrap_or_default()
    }

    // The key a store that is keyed again was keyed through, for a call that goes on from it: none where it begins.
    pub fn take_keyed_through(&mut self) -> Option<Key> {
        self.keyed_through.take()
    }

    // What its products answered so far, for a call that may ask them: nothing where its host waits to be asked.
    pub fn take_hook_answers(&mut self) -> HookAnswers {
        self.hook_answers.take().unwrap_or_default()
    }

    // Whether the call read all it was given: the first member nobody took is at fault, at its own place.
    pub fn finish(self) -> Result<(), FrameFault> {
        if self.instance.is_some() {
            return Err(FrameFault::shape(
                "args.instance",
                "no instance: its call reads none",
            ));
        }
        if self.moment.is_some() {
            return Err(FrameFault::shape(
                "args.moment",
                "no moment: its call reads none",
            ));
        }
        if self.gesture_ids.is_some() {
            return Err(FrameFault::shape(
                "args.gestureIds",
                "no gesture ids: its call names no gesture",
            ));
        }
        if self.draws.is_some() {
            return Err(FrameFault::shape(
                "args.draws",
                "no random bytes: its call mints no id",
            ));
        }
        if self.body.is_some() {
            return Err(FrameFault::shape(
                "args.body",
                "no body: its call takes in no answer",
            ));
        }
        if self.replica_ids.is_some() {
            return Err(FrameFault::shape(
                "args.ids",
                "no replica ids: its call makes no replica and re-identifies none",
            ));
        }
        if self.actors.is_some() {
            return Err(FrameFault::shape(
                "args.actors",
                "no actors: its call gives no instance a new one",
            ));
        }
        if self.fork_guards.is_some() {
            return Err(FrameFault::shape(
                "args.forkGuards",
                "no fork guards: its call gives the store none",
            ));
        }
        if self.keyed_through.is_some() {
            return Err(FrameFault::shape(
                "args.keyedThrough",
                "no key: its call keys no store",
            ));
        }
        if self.hook_answers.is_some() {
            return Err(FrameFault::shape(
                "args.hookAnswers",
                "no answers: its call asks no product",
            ));
        }

        Ok(())
    }
}
