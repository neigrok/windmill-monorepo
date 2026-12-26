use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::registry::Registry;
use sync_core::id::{GestureId, RecordId, ScopeRef};
use sync_core::json::Json;
use sync_core::limits::{ByteCount, HOLD, PUSH_MAX_BYTES, STORED_MAX_DEPTH};
use sync_core::number::Number;
use sync_core::order_key::OrderKey;

use crate::clock::ClockReading;
use crate::errors::{BodyError, FrameFault, Malformed, MalformedReason, Stopped};
use crate::gestures::diff::Diff;
use crate::gestures::gesture::{ChangeKind, Gesture, SaidChange, SaidId};
use crate::gestures::ids::TakenIds;
use crate::given::Given;
use crate::identity::{IdKind, Minted};
use crate::instance::value::Instance;
use crate::model::device_row::DeviceRow;
use crate::model::head::Head;
use crate::model::notice::{Notice, NoticeContent};
use crate::model::outbox_entry::{EntryState, LocalId, OutboxEntry};
use crate::model::references::RecordName;
use crate::model::replica_meta::{Binding, Replicas};
use crate::model::scope_records::{KnownScope, SpentId};
use crate::outcome::{CommitAnswer, Decided, DecidedAnswer, LocalRefusal, StoreChange};
use crate::queue::value::Queue;
use crate::store::batch::Batch;
use crate::store::entity::Entity;
use crate::store::key::Table;
use crate::store::selection::{Direction, KeySet, Selection};
use crate::store::slice::{Found, SliceReader};
use crate::views::count::StoredCount;
use crate::views::list::ListDrop;
use crate::views::view::{Records, View, ViewKind, ViewPart, ViewSource};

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

// A product's gesture becomes entries of the queue: the changes of one scope, each under the id and at the place the gesture left to its scope, diffed against what is drawn, stamped once and enqueued in the replica's order, with the device rows of its product that it writes.
#[derive(Debug)]
pub struct Commit {
    planned: Option<Binding>,
    gesture: Gesture<SaidChange>,
    instance: Instance,
    moment: ClockReading,
    // The id its host minted for the gesture, where it has. One the gesture did not take is spent: a minted id is never offered twice.
    minted: Option<GestureId>,
    // The random bytes its host drew, of which each create that leaves its id to its type's mint reads its own.
    draws: Vec<u8>,
}

impl Commit {
    pub const NAME: &'static str = "commit";

    pub fn new(
        planned: Option<Binding>,
        gesture: Gesture<SaidChange>,
        instance: Instance,
        moment: ClockReading,
        minted: Option<GestureId>,
        draws: Vec<u8>,
    ) -> Self {
        Self {
            planned,
            gesture,
            instance,
            moment,
            minted,
            draws,
        }
    }

    // The same commit with an id its host minted for it since. It takes a gesture id and no other.
    pub(crate) fn with_minted(self, minted: Minted) -> Self {
        match minted {
            Minted::Gesture(gesture_id) => Self {
                minted: Some(gesture_id),
                ..self
            },
            Minted::Replica(_) | Minted::Actor(_) | Minted::ForkGuard(_) => self,
        }
    }

    // The same commit with more random bytes, which follow those it was given: the ids those minted stay as they are.
    pub(crate) fn with_draws(mut self, drawn: &[u8]) -> Self {
        self.draws.extend_from_slice(drawn);
        self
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

        let draws = given.take_draws()?;

        Ok(Self::new(planned, gesture, instance, moment, first, draws))
    }

    pub(crate) fn decide(
        &self,
        registry: &Registry,
        limits: &CommitLimits,
        reader: &mut SliceReader<'_>,
        batch: &mut Batch,
    ) -> Result<Decided, Stopped> {
        // The gate, as soon as the replicas are in: a gesture it turns away costs no further load.
        let actor = self.instance.actor().get();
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

        // A create that leaves its id to a label asks for the records and the spent ids of its type whose ids begin as every id its label derives does. For a label of Latin letters or digits those are the few ids that label gave, of a type of thousands. A label that holds none derives from its type's fallback, and they are then every id the fallback gave: in a tree whose titles are Russian, Bengali or Chinese, every step. So a beginning is asked once, however many labels of the gesture share it.
        let mut beginnings: BTreeMap<Box<str>, BTreeSet<Box<str>>> = BTreeMap::new();
        for change in self.gesture.changes() {
            let SaidId::Derived(stem) = change.id() else {
                continue;
            };
            let type_name = change.type_decl().name();

            beginnings.entry(type_name.into()).or_default().insert(stem.shared().into());
        }
        let spent_beginnings = beginnings.iter().flat_map(|(type_name, stems)| {
            stems.iter().map(move |stem| KeySet::spent_beginning(handle, scope, type_name, stem))
        });
        let spent_beginnings: Vec<Selection> = spent_beginnings.map(Selection::new).collect();
        let beginnings = ViewPart::Beginnings(beginnings);
        let beginning_source = ViewSource::read(reader, registry, handle, scope, &beginnings)?;
        let spent_beginnings = reader.select_all(&spent_beginnings);
        let beginning_writings = beginnings.writings(handle, scope);

        let writings: Vec<KeySet> = named
            .writings(handle, scope)
            .into_iter()
            .chain(governing_writings)
            .chain(beginning_writings)
            .collect();
        let queue = Queue::read(reader, registry, &writings)?;

        // A gesture that may grow a capped type asks for that type's count from its first load on, so that its cap is judged with the diff and no load follows it. A record comes to show by a create, a revive, a put that leaves it present, or a write of a record without a life, and by no other change.
        let may_grow = self.gesture.changes().iter().filter(|change| match change.kind() {
            ChangeKind::Create
            | ChangeKind::Revive
            | ChangeKind::Put { present: true }
            | ChangeKind::Write => change.type_decl().cap().is_some(),
            ChangeKind::Update
            | ChangeKind::Move
            | ChangeKind::Remove
            | ChangeKind::Put { present: false } => false,
        });
        let capped: BTreeSet<&str> = may_grow.map(|change| change.type_decl().name()).collect();
        let mut counts: BTreeMap<&str, Option<StoredCount>> = BTreeMap::new();
        for type_name in capped {
            let count = StoredCount::read(reader, registry, handle, scope, type_name)?;
            counts.insert(type_name, count);
        }

        // The birth a revive may need, the last entry of each state, whose orders the gesture's follow, and whatever carries the id its product gave.
        let revived =
            self.gesture.changes().iter().filter(|change| change.kind() == ChangeKind::Revive);
        let spent_keys = revived.filter_map(|change| match change.id() {
            SaidId::Given(id) => Some(SpentId::key(handle, scope, change.type_decl().name(), id)),
            SaidId::Derived(_) | SaidId::Minted(_) => None,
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
        let (Some(beginning_source), Some(spent_beginnings)) = (beginning_source, spent_beginnings)
        else {
            return Err(Stopped::Lacking);
        };

        // An id its product gave names one gesture on the device. No body that carries it is read: that it is carried is all the check asks.
        if carried.iter().any(|bodies| !bodies.is_empty()) {
            return Err(Malformed::new(MalformedReason::GestureTaken).into());
        }

        // What the gesture is diffed against, and the same of the record that governs its tree.
        let records = Records::new(registry, &source, &queue);
        let governing_records =
            governing_source.map(|source| Records::new(registry, &source, &queue));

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

        // The id each create left to its type. A derived one is the first its label derives that its scope neither draws nor spent, among the ids read for it above. A minted one is taken where its scope draws a record under it or spent it, which is asked by its name once it is minted: one that is taken is minted again, of the bytes that follow.
        let begun = View::new(registry, ViewKind::Drawn, &beginning_source, &queue);
        let begun = begun.records().iter().map(|record| record.name());
        let mut taken = begun.fold(TakenIds::new(), TakenIds::with);
        for body in spent_beginnings.into_iter().flatten() {
            let spent = SpentId::read(body, &[], registry)?;
            taken = taken.with(&RecordName::new(spent.type_name(), spent.id().clone()));
        }
        let names = loop {
            let names = taken.names(&self.gesture, &self.draws)?;

            let said = self.gesture.changes().iter().zip(&names);
            let minted = said.filter_map(|(change, name)| match change.id() {
                SaidId::Minted(_) => Some(name.clone()),
                SaidId::Given(_) | SaidId::Derived(_) => None,
            });
            let minted: BTreeSet<RecordName> = minted.collect();
            if minted.is_empty() {
                break names;
            }

            let minted_spent: Vec<Found<'_>> = minted
                .iter()
                .map(|name| reader.find(&SpentId::key(handle, scope, name.type_name(), name.id())))
                .collect();
            let minted_part = ViewPart::Named(minted.clone());
            let minted_source = ViewSource::read(reader, registry, handle, scope, &minted_part)?;
            let minted_writings = minted_part.writings(handle, scope);
            let minted_queue = Queue::read(reader, registry, &minted_writings)?;
            let lacking = minted_spent.contains(&Found::Lacking);
            let (Some(minted_source), Some(minted_queue), false) =
                (minted_source, minted_queue, lacking)
            else {
                return Err(Stopped::Lacking);
            };

            let drawn = View::new(registry, ViewKind::Drawn, &minted_source, &minted_queue);
            let drawn_names = drawn.records().iter().map(|record| record.name().clone());
            let spent = minted.iter().zip(&minted_spent);
            let spent = spent.filter(|(_, found)| matches!(found, Found::Body(_)));
            let spent_names = spent.map(|(name, _)| name.clone());
            let newly_taken: Vec<RecordName> = drawn_names.chain(spent_names).collect();
            if newly_taken.is_empty() {
                break names;
            }
            taken = newly_taken.iter().fold(taken, TakenIds::with);
        };

        // The place each anchor left to its list. The record a change is dropped below is one the gesture names, so every anchor is judged by what is in hand before any list is asked for the member that follows one.
        let mut drops = Vec::new();
        for (place, (change, name)) in self.gesture.changes().iter().zip(&names).enumerate() {
            let Some(anchor) = change.anchor() else {
                continue;
            };
            let drop = ListDrop::new(&records, name, anchor.field(), anchor.below());
            let drop = drop.map_err(|_| Malformed::at(MalformedReason::Anchor, place))?;
            drops.push((place, drop));
        }
        let keys = drops.iter().map(|(_, drop)| drop.key(reader, registry, handle, scope));
        let keys = keys.collect::<Result<Vec<Option<OrderKey>>, BodyError>>()?;
        let Some(keys) = keys.into_iter().collect::<Option<Vec<OrderKey>>>() else {
            return Err(Stopped::Lacking);
        };
        let mut places: Vec<Option<OrderKey>> = vec![None; names.len()];
        for ((place, _), key) in drops.iter().zip(keys) {
            places[*place] = Some(key);
        }

        let gesture = self.gesture.settled(names, places);
        let diff = Diff::new(registry, &gesture, &records, &spent_ids, stamp, head.now())?;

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
                    let value = value.clone();
                    let row = DeviceRow::new(handle.clone(), registry, product, row_key, value);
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

        // The law's refusal of a gesture that would grow a capped type past its cap in what is stored, which writes nothing and takes no id. A type the gesture does not grow is held to no cap, and of several past their caps the one the gesture writes first is said.
        let mut over_its_cap = None;
        for (type_decl, grown) in diff.growth(registry, &records) {
            let (Some(count), Some(cap)) = (counts.get(type_decl.name()), type_decl.cap()) else {
                unreachable!("a capped type grows by a change that asked for its count");
            };
            let Some(stored) = count else {
                return Err(Stopped::Lacking);
            };

            let past = stored.count().saturating_add(grown) > cap;
            if past && over_its_cap.is_none() {
                over_its_cap = Some(LocalRefusal::Cap {
                    type_name: type_decl.name().into(),
                    cap,
                });
            }
        }
        if let Some(cap) = over_its_cap {
            let refused = CommitAnswer::Refused(cap);
            return Ok(Decided::new().with_answer(DecidedAnswer::Commit(refused)));
        }

        // The gesture's id is the one its product gave, or one its host mints, which is unique on the device without a check. It is asked for last, so a gesture that is refused takes none.
        let Some(gesture_id) = given.or(self.minted.as_ref()) else {
            return Err(Stopped::LackingIds(vec![IdKind::Gesture]));
        };

        // The law's refusal of a gesture one intent of which would not fit a push alone. Nothing is enqueued and no clock moves: a notice holds what the gesture wrote, after the replica's last, under the gesture's id, which is spent. The last notice is asked for here, so a gesture that fits reads none, and by its place in the index alone, so one whose body does not decode still has the next after it.
        let intents = diff.intents(&gesture, gesture_id);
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

            let change = StoreChange::new().with_notice(scope);
            let refused = DecidedAnswer::Commit(CommitAnswer::Refused(LocalRefusal::TooLarge));
            return Ok(Decided::new().with_change(change).with_answer(refused));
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

        // What the gesture moved: each entry it queued with every record that entry draws, and each device row it named.
        let mut change = StoreChange::new();
        for entry in &entries {
            change = change.with_entry(entry.local_id());
            for (scope, delta) in entry.effects() {
                change = change.with_record(scope, delta.name());
            }
        }
        for (row_key, _) in self.gesture.device_rows() {
            change = change.with_row(product, row_key);
        }

        let committed = CommitAnswer::Committed {
            local_ids: entries.iter().map(|entry| entry.local_id().clone()).collect(),
            stamp,
        };
        Ok(Decided::new().with_change(change).with_answer(DecidedAnswer::Commit(committed)))
    }
}
