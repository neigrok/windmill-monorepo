use std::collections::BTreeSet;

use sync_core::declarations::registry::Registry;
use sync_core::id::{GestureId, RecordId, ScopeRef};
use sync_core::json::Json;
use sync_core::limits::{ByteCount, HOLD, PUSH_MAX_BYTES, STORED_MAX_DEPTH};
use sync_core::number::Number;

use crate::clock::ClockReading;
use crate::errors::{FrameFault, Malformed, MalformedReason, Stopped};
use crate::gestures::diff::Diff;
use crate::gestures::gesture::{ChangeKind, Gesture};
use crate::given::Given;
use crate::identity::IdKind;
use crate::instance::value::Instance;
use crate::model::device_row::DeviceRow;
use crate::model::head::Head;
use crate::model::notice::{Notice, NoticeContent};
use crate::model::outbox_entry::{EntryState, LocalId, OutboxEntry};
use crate::model::references::RecordName;
use crate::model::replica_meta::{Binding, Replicas};
use crate::model::scope_records::{KnownScope, SpentId};
use crate::outcome::{CommitAnswer, Decided, DecidedAnswer, LocalRefusal};
use crate::queue::value::Queue;
use crate::store::batch::Batch;
use crate::store::entity::Entity;
use crate::store::key::Table;
use crate::store::selection::{Direction, KeySet, Selection};
use crate::store::slice::{Found, SliceReader};
use crate::views::view::{Records, ViewPart, ViewSource};

// The bounds a commit holds a gesture to, each its constant unless a corpus vector shrinks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommitLimits {
    push_max_bytes: ByteCount,
}

impl CommitLimits {
    pub fn new() -> Self {
        Self {
            push_max_bytes: PUSH_MAX_BYTES,
        }
    }

    pub fn with_push_max_bytes(self, push_max_bytes: ByteCount) -> Self {
        Self { push_max_bytes }
    }

    // The most bytes a push that carries one intent alone may be.
    pub fn push_max_bytes(&self) -> ByteCount {
        self.push_max_bytes
    }
}

impl Default for CommitLimits {
    fn default() -> Self {
        Self::new()
    }
}

// A product's gesture becomes entries of the queue: the changes of one scope, diffed against what is drawn, stamped once and enqueued in the replica's order, with the device rows of its product that it writes.
#[derive(Debug)]
pub struct Commit {
    planned: Option<Binding>,
    gesture: Gesture,
    instance: Instance,
    moment: ClockReading,
    // The id its host minted for the gesture, where it has. One the gesture did not take is spent: a minted id is never offered twice.
    minted: Option<GestureId>,
}

impl Commit {
    pub const NAME: &'static str = "commit";

    pub fn new(
        planned: Option<Binding>,
        gesture: Gesture,
        instance: Instance,
        moment: ClockReading,
        minted: Option<GestureId>,
    ) -> Self {
        Self {
            planned,
            gesture,
            instance,
            moment,
            minted,
        }
    }

    // The arguments of the corpus's step, the scope, the changes and the opts, and the binding the gesture was planned under, as the query for it answered it. It takes the instance, whose actor stamps the gesture, the clocks read once for it, and the gesture id its host minted, of which a commit takes one.
    pub fn decode(registry: &Registry, args: &Json, given: &mut Given) -> Result<Self, FrameFault> {
        let instance = given.take_instance()?;
        let read = ["binding", "changes", "opts", "scope"];
        let members = args.as_object().filter(|members| members.holds_only(&read));
        let members = members.ok_or(FrameFault::shape(
            "args",
            "a binding, a scope, changes and opts",
        ))?;

        let planned = Binding::planned(members.get("binding"))?;
        let gesture = Gesture::decode(
            registry,
            members.get("scope"),
            members.get("changes"),
            members.get("opts"),
        )?;
        let moment = given.take_moment()?;

        let mut minted = given.take_gesture_ids()?.into_iter();
        let first = minted.next();
        if minted.next().is_some() {
            return Err(FrameFault::shape(
                "args.gestureIds",
                "one gesture id at most: a commit names one gesture",
            ));
        }

        Ok(Self::new(planned, gesture, instance, moment, first))
    }

    pub(crate) fn decide(
        &self,
        registry: &Registry,
        limits: &CommitLimits,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        // The gate, as soon as the replicas are in: a gesture it turns away costs no further load.
        let actor = *self.instance.actor();
        let head = match Replicas::read(reader, registry)? {
            Some(replicas) => {
                let head = Head::new(&replicas, self.planned.as_ref(), actor, &self.moment);
                Some(head.map_err(Stopped::Refused)?)
            }
            None => None,
        };
        // Everything else is asked under the binding the gesture was planned under, which is the active replica's once the gate is passed, so the first load brings it with the replicas.
        let Some(planned) = &self.planned else {
            return Err(Stopped::Lacking);
        };
        let handle = planned.handle();
        let scope = self.gesture.scope();

        // What the replica knows of a tree's scope, and of the tree an overlay lies over. A product's own scope is refused by nothing a replica knows.
        let tree = match scope {
            ScopeRef::Tree(tree) | ScopeRef::Overlay(tree) => Some(tree),
            ScopeRef::Product(_) | ScopeRef::Device(_) => None,
        };
        let known_scopes = tree.map(|tree| [scope.clone(), ScopeRef::Tree(tree.clone())]);
        let known_keys: BTreeSet<_> =
            known_scopes.iter().flatten().map(|scope| KnownScope::key(handle, scope)).collect();
        let known: Vec<Found<'_>> = known_keys.iter().map(|key| reader.find(key)).collect();

        // The records the gesture names in its scope, and the record that governs its tree, in the product's scope where that record lives. One reading of the queue holds what is queued for all of them.
        let named = ViewPart::Named(self.gesture.names());
        let source = ViewSource::read(reader, registry, handle, scope, &named)?;
        let governing = tree.zip(registry.governor()).map(|(tree, governor)| {
            let governor = registry.type_decl_by_id(governor);
            let name = RecordName::new(governor.name(), RecordId::named(tree.as_str()));
            (
                ScopeRef::Product(self.gesture.product().clone()),
                ViewPart::Named(BTreeSet::from([name.clone()])),
                name,
            )
        });
        let governing_source = match &governing {
            Some((product_scope, part, _)) => {
                ViewSource::read(reader, registry, handle, product_scope, part)?.map(Some)
            }
            None => Some(None),
        };
        let governing_writings = governing
            .iter()
            .flat_map(|(product_scope, part, _)| part.writings(handle, product_scope));
        let writings: Vec<KeySet> =
            named.writings(handle, scope).into_iter().chain(governing_writings).collect();
        let queue = Queue::read(reader, registry, &writings)?;

        // The birth a revive may need, the last entry of each state, whose orders the gesture's follow, and whatever carries the id its product gave.
        let revived =
            self.gesture.changes().iter().filter(|change| change.kind() == ChangeKind::Revive);
        let spent_keys = revived.map(|change| {
            let name = change.name();
            SpentId::key(handle, scope, name.type_name(), name.id())
        });
        let spent: Vec<Found<'_>> = spent_keys.map(|key| reader.find(&key)).collect();
        let last_standings = EntryState::ALL.map(|state| {
            let standing = KeySet::standing(handle, state.name());
            Selection::first(standing, 1, Direction::Descending)
        });
        let last_standings = reader.select_all(&last_standings);
        let carried = match self.gesture.gesture_id() {
            Some(given) => {
                let holders = Table::gesture_holders().map(|table| {
                    Selection::first(KeySet::gesture(table, given), 1, Direction::Ascending)
                });
                reader.select_all(&holders)
            }
            None => Some(Vec::new()),
        };

        let lacking = known.iter().chain(&spent).any(|found| *found == Found::Lacking);
        let (Some(head), Some(source), Some(governing_source), Some(queue), false) =
            (head, source, governing_source, queue, lacking)
        else {
            return Err(Stopped::Lacking);
        };
        let (Some(last_standings), Some(carried)) = (last_standings, carried) else {
            return Err(Stopped::Lacking);
        };

        // An id its product gave names one gesture on the device. No body that carries it is read: that it is carried is all the check asks.
        if carried.iter().any(|bodies| !bodies.is_empty()) {
            return Err(Malformed::new(MalformedReason::GestureTaken).into());
        }

        // What the gesture is diffed against, and the same of the record that governs its tree.
        let records = Records::new(registry, source, &queue);
        let governing_records =
            governing_source.map(|source| Records::new(registry, source, &queue));

        // The law's local refusal, which writes nothing: the scope is known gone or not found, or the record that governs its tree is dead in what is stored.
        let known_dead = known.iter().any(|found| matches!(found, Found::Body(_)));
        let governed_dead =
            governing.iter().zip(&governing_records).any(|((_, _, name), records)| {
                records.stored(name).is_some_and(|record| !record.is_alive())
            });
        if known_dead || governed_dead {
            let refused = CommitAnswer::Refused(LocalRefusal::ScopeDead);
            return Ok(Decided::new().with_answer(DecidedAnswer::Commit(refused)));
        }

        let no_stamp = Malformed::new(MalformedReason::Clock);
        let stamp = head.stamp().map_err(|_| no_stamp)?;

        let mut spent_ids = Vec::new();
        for found in spent {
            match found {
                Found::Body(body) => spent_ids.push(SpentId::read(body, &[], registry)?),
                Found::Absent => {}
                Found::Lacking => unreachable!("a lacking key ended the evaluation above"),
            }
        }
        let diff = Diff::new(
            registry,
            &self.gesture,
            &records,
            &spent_ids,
            stamp,
            head.now(),
        )?;

        // No store and no wire takes U+0000, in a value or in the id the product gave: every string is judged before any depth, as the law orders them. Then no store holds a written delta nested past what the deepest form of it leaves.
        if let Some(nul) = diff.nul() {
            return Err(nul.into());
        }
        let given = self.gesture.gesture_id();
        if given.is_some_and(|given| given.as_str().contains('\0')) {
            return Err(Malformed::new(MalformedReason::Nul).into());
        }
        if let Some(too_deep) = diff.too_deep() {
            return Err(too_deep.into());
        }

        // The device rows the gesture names: a value is a row to put, and a row named without one is deleted by its key. A row is stored as it is written, so it nests no deeper than a store holds, and is judged with the deltas, before the gesture takes an id.
        let product = self.gesture.product().as_str();
        let mut rows = Vec::new();
        let mut deleted_rows = BTreeSet::new();
        for (row_key, value) in self.gesture.device_rows() {
            match value {
                Some(value) => {
                    let row = DeviceRow::new(handle.clone(), product, row_key, value.clone());
                    rows.push(row);
                }
                None => {
                    deleted_rows.insert(DeviceRow::key(handle, product, row_key));
                }
            }
        }
        if rows.iter().any(|row| row.depth() > STORED_MAX_DEPTH) {
            return Err(Malformed::new(MalformedReason::TooDeep).into());
        }

        // The gesture's id is the one its product gave, or one its host mints, which is unique on the device without a check. It is asked for last, so a gesture that is refused takes none.
        let Some(gesture_id) = given.or(self.minted.as_ref()) else {
            return Err(Stopped::LackingId(IdKind::Gesture));
        };

        // The law's refusal of a gesture one intent of which would not fit a push alone. Nothing is enqueued and no clock moves: a notice holds what the gesture wrote, after the replica's last, under the gesture's id, which is spent. The last notice is asked for here, so a gesture that fits reads none, and by its place in the index alone, so one whose body does not decode still has the next after it.
        let intents = diff.intents(&self.gesture, gesture_id);
        let widest = intents.iter().map(|intent| head.widest_alone(intent)).max();
        if widest.is_some_and(|widest| widest > limits.push_max_bytes()) {
            let last_notice = Selection::first(KeySet::notices(handle), 1, Direction::Descending);
            let Some(last_met_at) = reader.met_at(&last_notice) else {
                return Err(Stopped::Lacking);
            };
            let position = match last_met_at.first() {
                Some(last_met_at) => Notice::met_position(last_met_at)? + 1,
                None => 0,
            };

            let notice = Notice::refused(
                handle.clone(),
                position,
                &LocalId::new(gesture_id.clone(), 0),
                scope.clone(),
                LocalRefusal::TooLarge.code(),
                NoticeContent::new(diff.deltas()),
                self.moment.wall(),
            );
            batch.put(&notice);

            let refused = CommitAnswer::Refused(LocalRefusal::TooLarge);
            return Ok(Decided::new().with_answer(DecidedAnswer::Commit(refused)));
        }

        // Each intent is one entry, numbered after the last the replica committed and held until its deadline where the gesture holds. A hold ends by the device's own clock, which its timer reads: what the replica knows of the server's moves the stamp and never the deadline.
        let mut last_order = 0;
        for standing in last_standings.into_iter().flatten() {
            last_order = last_order.max(OutboxEntry::standing_order(standing)?);
        }
        let hold = u64::try_from(HOLD.as_millis()).unwrap_or(u64::MAX);
        let deadline = self.moment.wall().saturating_add(hold).min(Number::MAX_SAFE_COUNT);
        let held_until = self.gesture.hold().then_some(deadline);

        let mut entries = Vec::new();
        for (index, intent) in (0..).zip(intents) {
            let base_texts = diff.base_texts(&intent);
            let entry = OutboxEntry::committed(
                head.handle().clone(),
                head.lineage(),
                intent,
                index,
                stamp,
                last_order + 1 + index,
                held_until,
            );
            let entry = entry.with_base_texts(base_texts);
            entries.push(entry);
        }

        // The clock moves with every gesture that is accepted, with one that writes nothing too, and its device rows are written with it.
        for entry in &entries {
            batch.put(entry);
        }
        for row in &rows {
            batch.put(row);
        }
        if !deleted_rows.is_empty() {
            batch.delete(KeySet::keys(deleted_rows));
        }
        batch.put(&head.accepted(&stamp));

        let committed = CommitAnswer::Committed {
            local_ids: entries.iter().map(|entry| entry.local_id().clone()).collect(),
            stamp,
        };
        Ok(Decided::new().with_answer(DecidedAnswer::Commit(committed)))
    }
}
