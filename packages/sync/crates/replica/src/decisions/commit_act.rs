use sync_core::declarations::registry::Registry;
use sync_core::id::{GestureId, ScopeRef};
use sync_core::json::Json;

use crate::clock::ClockReading;
use crate::decisions::commit::{Commit, SegmentPlace, Written};
use crate::errors::{FrameFault, Malformed, MalformedReason, Stopped};
use crate::gestures::act::Act;
use crate::gestures::gesture::{Gesture, SaidChange};
use crate::given::Given;
use crate::identity::Minted;
use crate::instance::value::Instance;
use crate::limits::Limits;
use crate::model::head::Head;
use crate::model::outbox_entry::{EntryState, OutboxEntry};
use crate::model::references::RecordName;
use crate::model::replica_meta::{Binding, Replicas};
use crate::outcome::{
    ActAnswer, ActReceipt, ActRefusal, CommitAnswer, Decided, DecidedAnswer, SegmentReceipt,
    StoreChange, Telemetry,
};
use crate::store::batch::Batch;
use crate::store::selection::{Direction, KeySet, Selection};
use crate::store::slice::{Slice, SliceReader};
use crate::views::governor::Governor;

// An act committed whole: each of its gestures as a segment, in order, over what those before it leave, under one gesture id, one hold and one count of entries. Its segments are staged on the slice and never in a store, so one that is refused leaves nothing to take back. A reader takes the same value with the gestures there are so far.
#[derive(Clone, Debug)]
pub struct CommitAct {
    planned: Option<Binding>,
    act: Act,
    instance: Instance,
    moment: ClockReading,
    // The id its host minted for the act, where it has and its product gave none.
    minted: Option<GestureId>,
    // The random bytes its host drew, which its segments read one after another.
    draws: Vec<u8>,
}

// What the segments of an act came to: all of them staged, or the local refusal of one.
#[derive(Debug)]
pub(crate) enum Staged {
    Segments(Box<StagedSegments>),
    Refused(ActRefusal),
}

// The segments of an act as they would leave the store: the slice with their writes on it, none where nothing was written, the writes themselves, and what each came to.
#[derive(Debug, Default)]
pub(crate) struct StagedSegments {
    slice: Option<Slice>,
    batch: Batch,
    change: StoreChange,
    telemetry: Vec<Telemetry>,
    gesture_id: Option<GestureId>,
    receipts: Vec<SegmentReceipt>,
    entries: u64,
}

impl StagedSegments {
    // The slice as the segments leave it, for what is read through them.
    pub(crate) fn into_slice(self) -> Option<Slice> {
        self.slice
    }
}

impl CommitAct {
    pub const NAME: &'static str = "commitAct";

    pub fn new(
        planned: Option<Binding>,
        act: Act,
        instance: Instance,
        moment: ClockReading,
        minted: Option<GestureId>,
        draws: Vec<u8>,
    ) -> Self {
        Self {
            planned,
            act,
            instance,
            moment,
            minted,
            draws,
        }
    }

    // Its arguments: the act's own, and the binding it was planned under, as the query for it answered it. It takes what a commit takes of its host.
    pub fn decode(registry: &Registry, args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let instance = given.take_instance()?;
        let read = ["binding", "gestureId", "gestures", "given", "hold"];
        let members = args.as_object().filter(|members| members.holds_only(&read));
        let members = members.ok_or(FrameFault::shape(
            "args",
            "a binding, whether the act holds, its id, the ids given and its gestures",
        ))?;

        let planned = Binding::planned(members.get("binding"))?;
        let act = Act::decode(registry, members)?;
        let moment = given.take_moment()?;

        let mut minted = given.take_gesture_ids()?.into_iter();
        let first = minted.next();
        if minted.next().is_some() {
            return Err(FrameFault::shape(
                "args.gestureIds",
                "one gesture id at most: an act is one gesture",
            ));
        }
        let draws = given.take_draws()?;

        Ok(Self::new(planned, act, instance, moment, first, draws))
    }

    // The same act once its product was given an id, and once it returned one more gesture.
    pub fn with_given(self, scope: ScopeRef, name: RecordName) -> Self {
        let act = self.act.with_given(scope, name);
        Self { act, ..self }
    }

    pub fn with_gesture(self, gesture: Gesture<SaidChange>) -> Result<Self, FrameFault> {
        let act = self.act.with_gesture(gesture)?;
        Ok(Self { act, ..self })
    }

    pub fn act(&self) -> &Act {
        &self.act
    }

    pub fn draws(&self) -> &[u8] {
        &self.draws
    }

    // The same act with an id its host minted for it since. It takes a gesture id and no other.
    pub(crate) fn with_minted(self, minted: Minted) -> Self {
        match minted {
            Minted::Gesture(gesture_id) => Self {
                minted: Some(gesture_id),
                ..self
            },
            Minted::Replica(_) | Minted::Actor(_) | Minted::ForkGuard(_) => self,
        }
    }

    // The same act with more random bytes, which follow those it was given.
    pub fn with_draws(mut self, drawn: &[u8]) -> Self {
        self.draws.extend_from_slice(drawn);
        self
    }

    pub(crate) fn decide(
        &self,
        registry: &Registry,
        limits: &Limits,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        let staged = match self.staged(registry, limits, reader)? {
            Staged::Segments(staged) => *staged,
            Staged::Refused(refusal) => {
                let refused = DecidedAnswer::Act(ActAnswer::Refused(refusal));
                return Ok(Decided::new().with_answer(refused));
            }
        };
        // An act of no gesture, or none of whose segments wrote anything, answers nothing and leaves the clock where it stood.
        let Some(gesture_id) = staged.gesture_id else {
            return Ok(Decided::new());
        };

        let holds = self.act.hold() && staged.entries > 0;
        let release_at = holds.then(|| self.moment.hold_ends());
        let receipt = ActReceipt::new(gesture_id, staged.receipts, release_at);

        batch.append(staged.batch);
        let decided = Decided::new().with_change(staged.change).with_telemetry(staged.telemetry);
        Ok(decided.with_answer(DecidedAnswer::Act(ActAnswer::Committed(receipt))))
    }

    // Its segments in order, each a commit over the slice the ones before it are staged on.
    pub(crate) fn staged(
        &self,
        registry: &Registry,
        limits: &Limits,
        reader: &mut SliceReader<'_>,
    ) -> Result<Staged, Stopped> {
        // The gate, which an act of no gesture passes too.
        let Some(replicas) = Replicas::read(reader, registry)? else {
            return Err(Stopped::Lacking);
        };
        let actor = self.instance.actor().get();
        let head = Head::new(&replicas, self.planned.as_ref(), actor, &self.moment);
        let head = head.map_err(Stopped::Refused)?;
        let handle = head.handle();
        if self.act.gestures().is_empty() {
            return Ok(Staged::Segments(Box::default()));
        }

        // The last order there is before the first segment: every entry of the act is numbered from it, whatever a segment ends.
        let last_standings = EntryState::ALL.map(|state| {
            let standing = KeySet::standing(handle, state.name());
            Selection::first(standing, 1, Direction::Descending)
        });
        let last_standings = reader.select_all(&last_standings);
        let mut last_order = 0;
        for standing in last_standings.iter().flatten().copied().flatten() {
            last_order = last_order.max(OutboxEntry::standing_order(standing)?);
        }

        // Which segments write a scope that is yet to be born and that an id was given in: the record that governs it has to stand before the first of them.
        let mut awaiting = Vec::new();
        for gesture in self.act.gestures() {
            let governor = Governor::new(registry, gesture.product(), gesture.scope());
            let is_given_in = self.act.given().iter().any(|(scope, _)| scope == gesture.scope());
            let awaits_birth = match governor.filter(|_| is_given_in) {
                Some(governor) => {
                    let awaits_birth = governor.awaits_birth(reader, registry, handle)?;
                    awaits_birth.map(|awaits_birth| awaits_birth.then_some(governor))
                }
                None => Some(None),
            };
            awaiting.push(awaits_birth);
        }
        let awaiting: Option<Vec<Option<Governor>>> = awaiting.into_iter().collect();

        // A segment that lacks a body ends the act there, and those after it are still asked what they read, over what is staged so far, so that one load brings it all.
        let mut is_lacking = last_standings.is_none() || awaiting.is_none();
        let awaiting = awaiting.unwrap_or_else(|| vec![None; self.act.gestures().len()]);
        let mut staged = StagedSegments::default();
        let mut drawn = 0;
        for (segment, (gesture, awaiting)) in self.act.gestures().iter().zip(awaiting).enumerate() {
            let slice = staged.slice.as_ref().unwrap_or(reader.slice());
            let mut segment_reader = SliceReader::new(slice);
            let mut segment_batch = Batch::new();

            let governing = match &awaiting {
                Some(governor) => governor.read(&mut segment_reader, registry, handle)?,
                None => None,
            };
            let is_unborn = awaiting.is_some_and(|governor| {
                let record = governing.as_ref().and_then(|records| records.drawn(governor.name()));
                !record.is_some_and(|record| record.is_alive())
            });

            // The id the act's product gave it is held against the device's by the first segment. Those after it find it in the entries of the first.
            let given = self.act.gesture_id().filter(|_| segment == 0);
            let named = self.act.gesture_id().or(self.minted.as_ref());
            let commit = Commit::new(
                self.planned.clone(),
                gesture.clone().with_gesture_id(given.cloned()),
                self.instance.clone(),
                self.moment.clone(),
                named.cloned(),
                self.draws.get(drawn..).unwrap_or_default().to_vec(),
            );
            let place = SegmentPlace::new(staged.entries, last_order);
            let written = commit.write(
                registry,
                limits,
                Some(place),
                &mut segment_reader,
                &mut segment_batch,
            );

            let lacks = segment_reader.into_lacks();
            is_lacking = is_lacking || !lacks.is_empty();
            reader.lack(lacks);
            if is_lacking {
                continue;
            }
            if is_unborn {
                let unborn = Malformed::new(MalformedReason::Unborn);
                return Err(unborn.in_segment(segment).into());
            }

            let written = written.map_err(|stopped| stopped.in_segment(segment, drawn))?;
            let Written {
                answer,
                change,
                telemetry,
                drawn: read,
            } = written;
            drawn += read;
            let (ids, local_ids, retired, superseded, stamp) = match answer {
                CommitAnswer::Committed {
                    ids,
                    local_ids,
                    retired,
                    superseded,
                    stamp,
                } => (ids, local_ids, retired, superseded, stamp),
                CommitAnswer::Refused(refusal) => {
                    return Ok(Staged::Refused(ActRefusal::new(segment, refusal)));
                }
            };

            // A segment that queued nothing, ended nothing, wrote no device row and let go of no notice leaves the clock to the next, and has no stamp.
            let has_written = !local_ids.is_empty()
                || !retired.is_empty()
                || !superseded.is_empty()
                || !gesture.device_rows().is_empty()
                || !gesture.let_go().is_empty();
            if has_written {
                staged.slice = Some(slice.after(&segment_batch.writes()));
                staged.batch.append(segment_batch);
                staged.change = staged.change.joined(change);
                staged.telemetry.extend(telemetry);
                staged.entries += local_ids.len() as u64;
                staged.gesture_id = named.cloned();
            }
            staged.receipts.push(SegmentReceipt::new(
                gesture.scope().clone(),
                ids,
                local_ids,
                retired,
                superseded,
                has_written.then_some(stamp),
            ));
        }
        if is_lacking {
            return Err(Stopped::Lacking);
        }

        Ok(Staged::Segments(Box::new(staged)))
    }
}
