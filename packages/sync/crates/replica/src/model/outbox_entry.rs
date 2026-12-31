use std::collections::{BTreeMap, BTreeSet};

use sync_core::declarations::commands::{CommandDecl, EngineCommand};
use sync_core::declarations::identity::IdSpace;
use sync_core::declarations::leaves::Role;
use sync_core::declarations::registry::Registry;
use sync_core::digest::PayloadDigest;
use sync_core::errors::RecordError;
use sync_core::id::{AccountId, GestureId, RecordId, ScopeRef, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::{CanonicalWalk, Json, Object, ObjectBuilder};
use sync_core::receipt::{EffectReceipt, RowReceipt};
use sync_core::seq::Seq;
use sync_core::stamp::Stamp;
use sync_core::versions::{Slot, SlotVersion};

use crate::errors::{BodyError, BodyFault, KeyError};
use crate::model::intent::{Cmd, Guard, Intent, RecordDelta, ScopedPrediction};
use crate::model::references::{Mapping, RecordMap, RecordName, Reference};
use crate::model::write_target::WriteTarget;
use crate::store::body::{Body, Members};
use crate::store::entity::{Bodies, Entity, Stored, StoredRecord};
use crate::store::key::{Handle, Key, KeyPart, SearchKey, Table};

// An intent's name on its device: its gesture's id and its place among that gesture's intents, from 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalId {
    gesture: GestureId,
    index: u64,
}

impl LocalId {
    pub fn new(gesture: GestureId, index: u64) -> Self {
        Self { gesture, index }
    }

    pub fn parse(text: &str) -> Option<Self> {
        let (gesture, index) = text.rsplit_once('/')?;
        // An index is written one way, so that a local id read is the text it came from.
        let digits = !index.is_empty() && index.bytes().all(|byte| byte.is_ascii_digit());
        let written_once = index == "0" || !index.starts_with('0');
        let index = index.parse().ok().filter(|_| digits && written_once)?;

        Some(Self::new(GestureId::new(gesture), index))
    }

    pub fn gesture(&self) -> &GestureId {
        &self.gesture
    }

    pub fn text(&self) -> String {
        format!("{}/{}", self.gesture.as_str(), self.index)
    }
}

// Whose work an entry is: an account's, or nobody's yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lineage {
    Anon,
    Account(AccountId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryOutcome {
    Undone,
    Resolved,
    Refused,
    Discarded,
}

impl EntryOutcome {
    pub const ALL: [Self; 4] = [Self::Undone, Self::Resolved, Self::Refused, Self::Discarded];

    pub fn name(self) -> &'static str {
        match self {
            Self::Undone => "undone",
            Self::Resolved => "resolved",
            Self::Refused => "refused",
            Self::Discarded => "discarded",
        }
    }
}

// An entry that left the outbox, as the corpus lists it: its local id, how it ended and by which event, and for an orphan the refusal whose notice holds its content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndedEntry {
    local_id: LocalId,
    outcome: EntryOutcome,
    event: IntentEvent,
    orphan_of: Option<Box<str>>,
}

impl EndedEntry {
    pub fn local_id(&self) -> &LocalId {
        &self.local_id
    }

    pub fn to_json(&self) -> Json {
        let ended = ObjectBuilder::new()
            .str("localId", &self.local_id.text())
            .str("outcome", self.outcome.name())
            .str("event", self.event.name());

        match &self.orphan_of {
            Some(orphan_of) => ended.str("orphanOf", orphan_of).object(),
            None => ended.object(),
        }
    }
}

// What a fold takes out of an entry: the deltas at these places in its intent, whether its command goes, with what it predicted, and the guards at these places in its intent, which go only where what the fold starts from is replaced.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntryPart {
    deltas: BTreeSet<usize>,
    cmd: bool,
    guards: BTreeSet<usize>,
}

impl EntryPart {
    pub fn new(deltas: BTreeSet<usize>, cmd: bool, guards: BTreeSet<usize>) -> Self {
        Self {
            deltas,
            cmd,
            guards,
        }
    }

    pub fn deltas(&self) -> &BTreeSet<usize> {
        &self.deltas
    }

    pub fn cmd(&self) -> bool {
        self.cmd
    }

    pub fn guards(&self) -> &BTreeSet<usize> {
        &self.guards
    }

    // Whether it takes nothing out.
    pub fn is_none(&self) -> bool {
        self.deltas.is_empty() && !self.cmd && self.guards.is_empty()
    }
}

// Where a delta stands in its entry: among those its gesture wrote, those its command predicted in its own scope, or those of one of its scoped predictions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeltaPlace {
    Written(usize),
    Predicted(usize),
    Scoped { prediction: usize, delta: usize },
}

// Where an entry is after an event: still queued in a state, or out of the outbox with an outcome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryPlace {
    Queued(EntryState),
    Ended(EntryOutcome),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntentEvent {
    Commit,
    Release,
    Undo,
    Retire,
    Number,
    Outgrown,
    SilentFold,
    Fold,
    TargetMerged,
    Ok,
    Recover,
    Refuse,
    Transport,
    Reidentify,
    Return,
    Rewind,
    Vacate,
    Resolve,
    Epoch,
    Discard,
}

impl IntentEvent {
    pub const ALL: [Self; 20] = [
        Self::Commit,
        Self::Release,
        Self::Undo,
        Self::Retire,
        Self::Number,
        Self::Outgrown,
        Self::SilentFold,
        Self::Fold,
        Self::TargetMerged,
        Self::Ok,
        Self::Recover,
        Self::Refuse,
        Self::Transport,
        Self::Reidentify,
        Self::Return,
        Self::Rewind,
        Self::Vacate,
        Self::Resolve,
        Self::Epoch,
        Self::Discard,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Commit => "commit",
            Self::Release => "release",
            Self::Undo => "undo",
            Self::Retire => "retire",
            Self::Number => "number",
            Self::Outgrown => "outgrown",
            Self::SilentFold => "silent-fold",
            Self::Fold => "fold",
            Self::TargetMerged => "target-merged",
            Self::Ok => "ok",
            Self::Recover => "recover",
            Self::Refuse => "refuse",
            Self::Transport => "transport",
            Self::Reidentify => "reidentify",
            Self::Return => "return",
            Self::Rewind => "rewind",
            Self::Vacate => "vacate",
            Self::Resolve => "resolve",
            Self::Epoch => "epoch",
            Self::Discard => "discard",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryState {
    Held,
    Ready,
    Sent,
    Acked,
}

impl EntryState {
    pub const ALL: [Self; 4] = [Self::Held, Self::Ready, Self::Sent, Self::Acked];

    pub fn name(self) -> &'static str {
        match self {
            Self::Held => "held",
            Self::Ready => "ready",
            Self::Sent => "sent",
            Self::Acked => "acked",
        }
    }

    // The intent machine: where an event may take an entry, the default first, from none for an intent not yet enqueued.
    pub fn targets(from: Option<Self>, event: IntentEvent) -> &'static [EntryPlace] {
        use EntryOutcome::{Discarded, Refused, Resolved, Undone};
        use EntryPlace::{Ended, Queued};
        use EntryState::{Acked, Held, Ready, Sent};

        match event {
            IntentEvent::Commit => match from {
                None => &[Queued(Held), Queued(Ready)],
                Some(Held | Ready | Sent | Acked) => &[],
            },
            IntentEvent::Release => match from {
                Some(Held) => &[Queued(Ready)],
                None | Some(Ready | Sent | Acked) => &[],
            },
            IntentEvent::Undo | IntentEvent::Retire => match from {
                Some(Held) => &[Ended(Undone)],
                None | Some(Ready | Sent | Acked) => &[],
            },
            IntentEvent::Number => match from {
                Some(Ready) => &[Queued(Sent)],
                None | Some(Held | Sent | Acked) => &[],
            },
            IntentEvent::Outgrown => match from {
                Some(Ready) => &[Ended(Refused)],
                None | Some(Held | Sent | Acked) => &[],
            },
            IntentEvent::Vacate => match from {
                Some(Ready) => &[Ended(Resolved)],
                None | Some(Held | Sent | Acked) => &[],
            },
            IntentEvent::SilentFold => match from {
                Some(Held | Ready) => &[Ended(Undone)],
                None | Some(Sent | Acked) => &[],
            },
            IntentEvent::Fold | IntentEvent::TargetMerged => match from {
                Some(Held | Ready) => &[Ended(Refused)],
                None | Some(Sent | Acked) => &[],
            },
            IntentEvent::Ok => match from {
                Some(Sent) => &[Queued(Acked)],
                None | Some(Held | Ready | Acked) => &[],
            },
            IntentEvent::Recover
            | IntentEvent::Reidentify
            | IntentEvent::Return
            | IntentEvent::Rewind => match from {
                Some(Sent) => &[Queued(Ready)],
                None | Some(Held | Ready | Acked) => &[],
            },
            IntentEvent::Refuse => match from {
                Some(Sent) => &[Ended(Refused)],
                None | Some(Held | Ready | Acked) => &[],
            },
            IntentEvent::Transport => match from {
                Some(Sent) => &[Queued(Sent)],
                None | Some(Held | Ready | Acked) => &[],
            },
            IntentEvent::Resolve => match from {
                Some(Acked) => &[Ended(Resolved)],
                None | Some(Held | Ready | Sent) => &[],
            },
            IntentEvent::Epoch => match from {
                Some(Acked) => &[Queued(Ready)],
                None | Some(Held | Ready | Sent) => &[],
            },
            IntentEvent::Discard => match from {
                Some(Held | Ready | Sent | Acked) => &[Ended(Discarded)],
                None => &[],
            },
        }
    }
}

// One intent in the outbox, kept as two bodies: its standing, which each step changes, and its writing, which few do.
#[derive(Clone, Debug, PartialEq)]
pub struct OutboxEntry {
    handle: Handle,
    local_id: LocalId,
    // Its writing: what the gesture wrote, and what the server accepted of it.
    intent: Intent,
    stamp: Stamp,
    predict: Option<Vec<RecordDelta>>,
    predictions: Option<Vec<ScopedPrediction>>,
    // The texts its deltas were edited from, each under `jcs([type, id, field])`.
    base_texts: Option<Object>,
    // The records its command was held to, where an answer or a restore bound them.
    write_targets: Option<Vec<WriteTarget>>,
    accepted_effects: Option<Vec<EffectReceipt>>,
    inverse_of: Option<Box<str>>,
    // Its standing: where it is in the queue, and what its answer was.
    state: EntryState,
    commit_order: u64,
    lineage: Lineage,
    n: Option<u64>,
    digest: Option<Box<str>>,
    release_at: u64,
    result_seq: Option<u64>,
    result_epoch: Option<Box<str>>,
    orphan_of: Option<Box<str>>,
}

impl OutboxEntry {
    const TABLE: Table = Table::OutboxEntry;
    const HALVES: [&str; 2] = ["standing", "writing"];
    const WRITING: [&str; 8] = [
        "intent",
        "stamp",
        "predict",
        "predictions",
        "baseTexts",
        "writeTargets",
        "acceptedEffects",
        "inverseOf",
    ];
    const STANDING: [&str; 10] = [
        "state",
        "commitOrder",
        "lineage",
        "n",
        "digest",
        "releaseAt",
        "resultSeq",
        "resultEpoch",
        "orphanOf",
        "predictions",
    ];
    // What the law's form repeats of the entry's key and intent.
    const REPEATED: [&str; 3] = ["localId", "gestureId", "scope"];

    // When a held entry's hold ends, by the search key a walk of the holds met it at: no body is read for it.
    pub fn met_release_at(met_at: &SearchKey) -> Result<u64, BodyError> {
        match met_at.parts()[..] {
            [_, _, KeyPart::Number(release_at)] => Ok(release_at),
            [..] => {
                let names = "a deadline, which the search key of a held entry ends with";
                Err(KeyError::new(Self::TABLE, 2, names).into())
            }
        }
    }

    // The record an entry draws, with the scope that record lives in, by the search key a walk of the queue's index met the entry at. No body is read for it, so the records the queue draws are named before any entry is whole.
    pub fn met_drawing(met_at: &SearchKey) -> Result<(RecordName, ScopeRef), BodyError> {
        let names = "a record's type, its id and the scope it lives in, which the search key of a record an entry draws ends with";
        let [
            _,
            _,
            KeyPart::Text(type_name),
            KeyPart::Text(id),
            KeyPart::Text(scope),
        ] = &met_at.parts()[..]
        else {
            return Err(KeyError::new(Self::TABLE, 2, names).into());
        };

        let id = Json::parse(id.as_bytes()).ok().and_then(|id| RecordId::new(&id).ok());
        let (Some(id), Ok(scope)) = (id, ScopeRef::new(scope)) else {
            return Err(KeyError::new(Self::TABLE, 3, names).into());
        };

        Ok((RecordName::new(type_name, id), scope))
    }

    // The scope an entry writes, by the search key a walk of the queue's index met the entry at. No body is read for it.
    pub fn met_writing(met_at: &SearchKey) -> Result<ScopeRef, BodyError> {
        let scope = "the scope an entry writes, which the search key of one ends with";
        let [_, _, KeyPart::Text(written)] = &met_at.parts()[..] else {
            return Err(KeyError::new(Self::TABLE, 2, scope).into());
        };
        ScopeRef::new(written).map_err(|_| KeyError::new(Self::TABLE, 2, scope).into())
    }

    // The keys of an entry's two bodies, which begin alike as no other key does: its standing's, then its writing's.
    pub fn keys(handle: &Handle, local_id: &LocalId) -> [Key; 2] {
        let local_id = local_id.text();
        Self::HALVES.map(|half| {
            let parts = [handle.as_str(), &local_id, half].map(KeyPart::text);
            Key::new(Self::TABLE, &parts)
        })
    }

    // The keys of the entry one of its bodies belongs to, by that body's key: its standing's, then its writing's. A key that is neither of the two is the key of no entry's body, whatever handle and local id it begins with: so a body met under its key is always one of the pair answered for it.
    pub fn pair(half: &Key) -> Result<[Key; 2], KeyError> {
        let handle = half.handle()?;
        let local_id = half.text(1, "a local id")?;
        if LocalId::parse(&local_id).is_none() {
            return Err(KeyError::new(Self::TABLE, 1, "a local id"));
        }

        let pair = Self::HALVES.map(|name| {
            let parts = [handle.as_str(), &local_id, name].map(KeyPart::text);
            Key::new(Self::TABLE, &parts)
        });
        if !pair.contains(half) {
            let ends_the_key = "standing or writing, with no part after it";
            return Err(KeyError::new(Self::TABLE, 2, ends_the_key));
        }

        Ok(pair)
    }

    // An entry a commit enqueues: its gesture's intent of that index, at the gesture's stamp, next in the replica's order. It is held until a deadline, or ready at once.
    pub fn committed(
        handle: Handle,
        lineage: Lineage,
        intent: Intent,
        index: u64,
        stamp: Stamp,
        commit_order: u64,
        held_until: Option<u64>,
    ) -> Self {
        let state = match held_until {
            Some(_) => EntryState::Held,
            None => EntryState::Ready,
        };

        Self {
            handle,
            local_id: LocalId::new(intent.gesture().clone(), index),
            intent,
            stamp,
            predict: None,
            predictions: None,
            base_texts: None,
            write_targets: None,
            accepted_effects: None,
            inverse_of: None,
            state,
            commit_order,
            lineage,
            n: None,
            digest: None,
            release_at: held_until.unwrap_or(0),
            result_seq: None,
            result_epoch: None,
            orphan_of: None,
        }
    }

    // The entry with the texts its deltas were edited from, which a commit that edits a text keeps beside them.
    pub fn with_base_texts(self, base_texts: Option<Object>) -> Self {
        Self { base_texts, ..self }
    }

    // The entry with what its command predicts in its own scope, which is drawn until the command's answer is in and never sent.
    pub fn with_predict(self, predicted: &[RecordDelta]) -> Self {
        let predict = Some(predicted.to_vec()).filter(|predicted| !predicted.is_empty());
        Self { predict, ..self }
    }

    // The entry with what its command predicts scope by scope, where it writes in several.
    pub fn with_projected(self, projected: Option<&[ScopedPrediction]>) -> Self {
        Self {
            predictions: projected.map(<[ScopedPrediction]>::to_vec),
            ..self
        }
    }

    pub fn with_predictions(self, predictions: Vec<ScopedPrediction>) -> Self {
        Self {
            predictions: self.predictions.is_some().then_some(predictions),
            ..self
        }
    }

    // The entry once its replica's server is in another epoch: one answered under any other goes again, bound to the records its command made of the ids it was called with, so that the server makes the same ones. Any other stands as it was.
    pub fn in_epoch(self, epoch: &str) -> Self {
        match self.state {
            EntryState::Acked => {}
            EntryState::Held | EntryState::Ready | EntryState::Sent => return self,
        }
        if self.result_epoch.as_deref() == Some(epoch) {
            return self;
        }

        let write_targets = match (&self.write_targets, self.intent.cmd()) {
            (None, Some(cmd)) => Some(self.bound_targets(cmd)),
            (Some(_), Some(_) | None) | (None, None) => self.write_targets,
        };
        let predictions = self
            .predictions
            .map(|predictions| predictions.into_iter().map(ScopedPrediction::unanswered).collect());
        Self {
            state: EntryState::Ready,
            n: None,
            digest: None,
            result_seq: None,
            result_epoch: None,
            write_targets,
            predictions,
            ..self
        }
    }

    // What an answered command's targets are bound to: each record it predicted that alone of its type is told from what the command names, by the id it was called with, a creation's before any other's.
    fn bound_targets(&self, cmd: &Cmd) -> Vec<WriteTarget> {
        let predicted = self.predict();
        let targets = predicted.iter().filter_map(|delta| {
            let type_name = delta.name().type_name();
            let alone = predicted.iter().filter(|other| other.name().type_name() == type_name);
            let called = |role: Role| {
                let called = cmd.touched().iter().filter(move |called| called.role() == role);
                called.filter(|called| called.name().type_name() == type_name)
            };

            let role = match called(Role::Creation).next() {
                Some(_) => Role::Creation,
                None => Role::Ordinary,
            };
            let sources: Vec<&Reference> = called(role).collect();
            let ([source], 1) = (sources.as_slice(), alone.count()) else {
                return None;
            };

            let id = delta.name().id().clone();
            Some(WriteTarget::new(
                source.name().clone(),
                id,
                delta.stamp(&Slot::Born),
            ))
        });
        targets.collect()
    }

    // The entry as the sender numbers it: sent, under the number and the digest of the intent it goes as.
    pub fn numbered(self, n: u64, digest: &PayloadDigest) -> Self {
        Self {
            state: EntryState::Sent,
            n: Some(n),
            digest: Some(digest.to_string().into()),
            ..self
        }
    }

    // The entry once the server holds what it sent, at the seq its scope had then and under the epoch it answered in.
    pub fn acked(self, seq: u64, epoch: &str) -> Self {
        Self {
            state: EntryState::Acked,
            result_seq: Some(seq),
            result_epoch: Some(epoch.into()),
            ..self
        }
    }

    // The entry whose content the notice of a refused one holds, by that one's local id, or with none once it is refused as its own.
    pub fn with_orphan_of(self, origin: Option<Box<str>>) -> Self {
        Self {
            orphan_of: origin,
            ..self
        }
    }

    // The entry under another stamp of its gesture, as a recovery of the clock gives it one.
    pub fn restamped(self, stamp: Stamp) -> Self {
        Self { stamp, ..self }
    }

    // The entry with each text its gesture edited based on the text it was edited from.
    pub fn with_text_bases(self) -> Self {
        let mut entry = self;
        for (place, delta) in entry.intent.written().to_vec().into_iter().enumerate() {
            let mut held = BTreeMap::new();
            for (field, _) in delta.texts() {
                let text = entry.base_text(delta.name(), field).cloned();
                held.extend(text.map(|text| (Box::from(field), text)));
            }
            entry = entry.with_delta(DeltaPlace::Written(place), delta.with_text_bases(&held));
        }

        entry
    }

    // The text a field of a record was edited from, where the entry keeps it.
    fn base_text(&self, name: &RecordName, field: &str) -> Option<&Json> {
        let key = Self::base_text_key(name, &Json::String(field.into()));
        self.base_texts.as_ref()?.get(&key)
    }

    fn base_text_key(name: &RecordName, field: &Json) -> Box<str> {
        let key = [
            Json::String(name.type_name().into()),
            name.id().to_json(),
            field.clone(),
        ];
        Canonical::new(&Json::Array(key.into())).as_str().into()
    }

    // The delta at one of its places, in its scope.
    pub fn delta(&self, place: DeltaPlace) -> Option<(&ScopeRef, &RecordDelta)> {
        let own_scope = self.intent.scope();
        match place {
            DeltaPlace::Written(place) => {
                self.intent.written().get(place).map(|delta| (own_scope, delta))
            }
            DeltaPlace::Predicted(place) => {
                self.predict().get(place).map(|delta| (own_scope, delta))
            }
            DeltaPlace::Scoped { prediction, delta } => {
                let prediction = self.predictions().get(prediction)?;
                prediction.deltas().get(delta).map(|delta| (prediction.scope(), delta))
            }
        }
    }

    // The entry with another delta at one of its places.
    pub fn with_delta(self, place: DeltaPlace, delta: RecordDelta) -> Self {
        match place {
            DeltaPlace::Written(place) => Self {
                intent: self.intent.with_delta(place, delta),
                ..self
            },
            DeltaPlace::Predicted(place) => {
                let mut predict = self.predict;
                let held = predict.as_mut().and_then(|predict| predict.get_mut(place));
                if let Some(held) = held {
                    *held = delta;
                }
                Self { predict, ..self }
            }
            DeltaPlace::Scoped {
                prediction,
                delta: place,
            } => {
                let mut predictions = self.predictions;
                let held = predictions.as_mut().and_then(|held| held.get_mut(prediction));
                if let Some(held) = held {
                    *held = held.clone().with_delta(place, delta);
                }
                Self {
                    predictions,
                    ..self
                }
            }
        }
    }

    // The entry as a write map renames everything it names, in one step: what its gesture wrote and guards, what its command calls and predicted, what the server accepted, and the scopes of all of it. `replayed` are the mappings of a command that was answered before: an argument that names a record by the id this entry's own command called it by then names what that record now resolves to.
    pub fn renamed(
        self,
        registry: &Registry,
        map: &RecordMap,
        replayed: &[Mapping],
    ) -> Result<Self, BodyError> {
        let own_scope = self.intent.scope().clone();
        let is_global = |name: &RecordName| {
            let declared = registry.type_decl(name.type_name());
            declared.is_some_and(|declared| declared.identity().space() == IdSpace::Global)
        };

        let targets = self.write_targets.clone().unwrap_or_default();
        let mut recalled = BTreeMap::new();
        for mapping in replayed {
            if !is_global(mapping.from()) && map.scope(mapping.scope()) != map.scope(&own_scope) {
                continue;
            }
            for target in targets.iter().filter(|target| target.name() == *mapping.from()) {
                recalled.insert(target.source().clone(), mapping.id().clone());
            }
        }
        let called = self.intent.cmd().into_iter().flat_map(Cmd::touched);
        let called: BTreeSet<RecordName> = called.map(|called| called.name().clone()).collect();
        let targets = targets.into_iter().map(|target| {
            let renamed =
                |name: &RecordName| map.renamed_id(&own_scope, name).unwrap_or(name.id()).clone();
            let source = target.source();
            let source_id = match recalled.get(source).filter(|_| called.contains(source)) {
                Some(id) => id.clone(),
                None => renamed(source),
            };
            let source = RecordName::new(source.type_name(), source_id);
            WriteTarget::new(source, renamed(&target.name()), target.born())
        });
        let targets: Vec<WriteTarget> = targets.collect();
        let write_targets = self.write_targets.is_some().then_some(targets);

        let base_texts = self.base_texts.as_ref().map(|texts| {
            let texts = texts.members().iter().map(|(key, text)| {
                let named = Json::parse(key.as_bytes()).ok();
                let named = named.as_ref().and_then(Json::as_array);
                let Some([type_name, id, field]) = named else {
                    return (key.clone(), text.clone());
                };
                let (Some(type_name), Ok(id)) = (type_name.as_str(), RecordId::new(id)) else {
                    return (key.clone(), text.clone());
                };

                let name = RecordName::new(type_name, id);
                let name = map.renamed_name(registry, &own_scope, &name);
                (Self::base_text_key(&name, field), text.clone())
            });
            Object::new(texts.collect())
        });

        // What it predicted is renamed in the scope it was predicted in, before the entry's own scope moves.
        let entry = self.predictions_renamed(registry, map)?;
        let intent = entry.intent.clone().renamed(registry, map, recalled);
        let entry = Self {
            intent: intent.map_err(|error| BodyError::record(Self::TABLE, error))?,
            base_texts,
            write_targets,
            ..entry
        };
        Ok(match map.moves_scopes() {
            true => entry.with_predictions_merged(),
            false => entry,
        })
    }

    // The entry with what its command predicted and what the server accepted of it renamed, and nothing it sent: an answered command's own intent stands as it went.
    pub fn predictions_renamed(
        self,
        registry: &Registry,
        map: &RecordMap,
    ) -> Result<Self, BodyError> {
        let error = |error: RecordError| BodyError::record(Self::TABLE, error);
        let own_scope = self.intent.scope();
        let predict = match &self.predict {
            Some(predict) => {
                let predict = predict.iter().map(|delta| delta.renamed(registry, own_scope, map));
                Some(predict.collect::<Result<Vec<RecordDelta>, RecordError>>().map_err(error)?)
            }
            None => None,
        };
        let predictions = match self.predictions {
            Some(predictions) => {
                let predictions = predictions.into_iter();
                let predictions = predictions.map(|prediction| prediction.renamed(registry, map));
                let predictions: Result<Vec<ScopedPrediction>, RecordError> = predictions.collect();
                Some(predictions.map_err(error)?)
            }
            None => None,
        };
        let accepted_effects = self.accepted_effects.map(|effects| {
            let effects = effects.into_iter().map(|effect| {
                let rows = effect.rows().iter().map(|row| {
                    let name = RecordName::new(row.type_name(), row.id().clone());
                    let name = map.renamed_name(registry, effect.scope(), &name);
                    row.clone().with_id(name.id().clone())
                });
                let rows = rows.collect();
                let scope = map.scope(effect.scope());
                effect.renamed(scope, rows)
            });
            effects.collect()
        });

        Ok(Self {
            predict,
            predictions,
            accepted_effects,
            ..self
        })
    }

    // The entry with one prediction for each scope: its own scope's first, though it holds nothing there, then the others by their names. Two that came to name one scope are one.
    pub fn with_predictions_merged(self) -> Self {
        let Some(predictions) = self.predictions else {
            return self;
        };

        let own_scope = self.intent.scope();
        let mut merged: Vec<ScopedPrediction> = Vec::new();
        for prediction in predictions {
            let held = merged.iter().position(|held| held.scope() == prediction.scope());
            match held {
                Some(place) => {
                    let held = merged.remove(place);
                    merged.insert(place, held.joined(prediction));
                }
                None => merged.push(prediction),
            }
        }
        if merged.iter().all(|prediction| prediction.scope() != own_scope) {
            merged.push(ScopedPrediction::empty(own_scope.clone()));
        }
        merged.sort_by_key(|prediction| {
            let scope = prediction.scope();
            (scope != own_scope, scope.to_string())
        });

        Self {
            predictions: Some(merged),
            ..self
        }
    }

    // The entry with what the server's receipt accepted of it, scope by scope: each prediction answered at its scope's seq, and one for each scope the command turned out to write that it had predicted nothing in.
    pub fn with_receipt(self, effects: Vec<EffectReceipt>) -> Self {
        let mut predictions = self.predictions.unwrap_or_default();
        for effect in &effects {
            if predictions.iter().all(|held| held.scope() != effect.scope()) {
                predictions.push(ScopedPrediction::empty(effect.scope().clone()));
            }
        }
        let answered = predictions.into_iter().map(|prediction| {
            let effect = effects.iter().find(|effect| effect.scope() == prediction.scope());
            match effect {
                Some(effect) => prediction.answered(effect.seq().map(Seq::get)),
                None => prediction,
            }
        });

        let predictions = Some(answered.collect());
        let entry = Self {
            predictions,
            accepted_effects: Some(effects),
            ..self
        };
        entry.with_predictions_merged()
    }

    // The entry whose receipt says nothing that can be read: the server holds its write, so nothing it predicted is drawn any longer but in a joined scope, whose next pull says what is there.
    pub fn without_receipt(self, joined: &[ScopeRef]) -> Self {
        let predictions = self.predictions.map(|predictions| {
            let answered = predictions.into_iter().map(|prediction| {
                let seq = joined.contains(prediction.scope()).then_some(0);
                prediction.answered(seq)
            });
            answered.collect()
        });
        Self {
            predictions,
            ..self
        }
    }

    // The scopes its command's answer joined to another governing record's: those a target of a governing type governs whose id moved.
    pub fn joined_scopes(&self, registry: &Registry) -> Vec<ScopeRef> {
        let joined = self.write_targets().unwrap_or_default().iter().filter(|target| {
            let declared = registry.type_decl(target.source().type_name());
            target.is_joined() && declared.is_some_and(|declared| declared.governs())
        });
        let trees = joined.filter_map(|target| TreeId::new(target.id().text()?.as_ref()).ok());
        trees.flat_map(|tree| [ScopeRef::Tree(tree.clone()), ScopeRef::Overlay(tree)]).collect()
    }

    // The records its answered command predicted creating in a scope its answer joined to another governing record's, which no receipt gave a birth: the server made none of them, so the births they were predicted with name nothing it holds, until a pull of that scope shows which does.
    pub fn joined_births(&self, registry: &Registry) -> Vec<(ScopeRef, RecordName, Stamp)> {
        match self.state {
            EntryState::Acked if self.is_scoped() => {}
            EntryState::Held | EntryState::Ready | EntryState::Sent | EntryState::Acked => {
                return Vec::new();
            }
        }

        let joined = self.joined_scopes(registry);
        let uncovered = self.uncovered().into_iter();
        let uncovered = uncovered.filter(|prediction| joined.contains(prediction.scope()));
        let born = uncovered.flat_map(|prediction| {
            let mut effects = self.accepted_effects.iter().flatten();
            let effect = effects.find(|effect| effect.scope() == prediction.scope());
            let predicted = prediction.deltas().iter().filter(|delta| delta.creates());
            predicted.filter_map(move |delta| {
                let name = delta.name();
                let row = effect.and_then(|effect| effect.row(name.type_name(), name.id()));
                let stamped = row.is_some_and(|row| {
                    row.slots().iter().any(|version| version.slot() == Slot::Born)
                });
                let born = delta.stamp(&Slot::Born).filter(|_| !stamped)?;
                Some((prediction.scope().clone(), name.clone(), born))
            })
        });
        born.collect()
    }

    // The records its command was held to; none of an entry no answer and no restore bound.
    pub fn write_targets(&self) -> Option<&[WriteTarget]> {
        self.write_targets.as_deref()
    }

    pub fn with_write_targets(self, targets: Vec<WriteTarget>) -> Self {
        Self {
            write_targets: Some(targets),
            ..self
        }
    }

    // What the server accepted of it, scope by scope, as its last receipt said.
    pub fn accepted_effects(&self) -> &[EffectReceipt] {
        self.accepted_effects.as_deref().unwrap_or_default()
    }

    // The entry with its guards on a field of a record at the stamp that field's own write took, where they held the one it had.
    pub fn with_guards_moved(self, name: &RecordName, field: &str, from: Stamp, to: Stamp) -> Self {
        let guards = self.intent.guards().iter().map(|guard| {
            let follows =
                guard.name() == name && guard.field() == field && guard.stamp() == Some(&from);
            match follows {
                true => guard.clone().restamped(to),
                false => guard.clone(),
            }
        });
        let guards = guards.collect();
        Self {
            intent: self.intent.with_guards(guards),
            ..self
        }
    }

    // The entry once its hold is released: ready, with the deadline it was held until. One that is not held stands as it was, as the intent machine has no release from any other state.
    pub fn released(self) -> Self {
        match self.state {
            EntryState::Held => Self {
                state: EntryState::Ready,
                ..self
            },
            EntryState::Ready | EntryState::Sent | EntryState::Acked => self,
        }
    }

    // The entry once its replica is re-identified: one that was sent is ready again, without the number and the digest it went under, which the sender gives it anew. Any other stands as it was.
    pub fn reidentified(self) -> Self {
        match self.state {
            EntryState::Sent => Self {
                state: EntryState::Ready,
                n: None,
                digest: None,
                result_seq: None,
                result_epoch: None,
                ..self
            },
            EntryState::Held | EntryState::Ready | EntryState::Acked => self,
        }
    }

    // The entry once it is an account's own work: bound where it stands, or moved.
    pub fn owned_by(self, account: AccountId) -> Self {
        Self {
            lineage: Lineage::Account(account),
            ..self
        }
    }

    // The entry in another replica's queue, at a place of its own there. Its ids and its stamps stand, by which a server that saw it knows it.
    pub fn moved_to(self, handle: Handle, commit_order: u64) -> Self {
        Self {
            handle,
            commit_order,
            ..self
        }
    }

    // The place in its replica's order that a standing holds, read from that half alone: the next entry's order needs no writing.
    pub fn standing_order(standing: &Body) -> Result<u64, BodyError> {
        let standing = standing.json()?;
        let stands = Members::new(Self::TABLE, "standing", &standing, &Self::STANDING)?;
        stands.count("commitOrder")
    }

    // An entry not yet stored, from the law's form of it: both halves in one object.
    pub fn new(handle: Handle, registry: &Registry, entry: &Json) -> Result<Self, BodyError> {
        let names = [&Self::WRITING[..], &Self::STANDING[..], &Self::REPEATED[..]].concat();
        let members = Members::new(Self::TABLE, "entry", entry, &names)?;
        let local_id = LocalId::parse(members.text("localId")?);
        let local_id =
            local_id.ok_or_else(|| members.not_a("localId", "a gesture id and an index"))?;

        let entry = Self::read_halves(handle, local_id, registry, &members, &members)?;
        if entry.local_id.gesture() != entry.intent.gesture() {
            return Err(members.not_a("localId", "its intent's gesture id and an index"));
        }

        Ok(entry)
    }

    fn read_halves(
        handle: Handle,
        local_id: LocalId,
        registry: &Registry,
        written: &Members<'_>,
        stands: &Members<'_>,
    ) -> Result<Self, BodyError> {
        let table = Self::TABLE;
        let intent = Intent::decode(table, registry, written.required("intent")?)?;
        let stamp = Stamp::decode(written.required("stamp")?);
        let predict = match written.optional_items("predict")? {
            Some(deltas) => Some(Intent::deltas(table, registry, intent.scope(), deltas)?),
            None => None,
        };
        let predictions = match written.optional_items("predictions")? {
            Some(predictions) => {
                let standings = stands.optional_items("predictions")?.unwrap_or_default();
                if standings.len() != predictions.len() {
                    return Err(
                        stands.not_a("predictions", "one standing for each prediction written")
                    );
                }
                let pairs = predictions.iter().zip(standings);
                let predictions = pairs.map(|(prediction, standing)| {
                    ScopedPrediction::decode(table, registry, prediction, standing)
                });
                Some(predictions.collect::<Result<Vec<ScopedPrediction>, BodyError>>()?)
            }
            None => None,
        };

        let write_targets = match written.optional_items("writeTargets")? {
            Some(targets) => {
                let targets = targets.iter().map(|target| WriteTarget::decode(table, target));
                Some(targets.collect::<Result<Vec<WriteTarget>, BodyError>>()?)
            }
            None => None,
        };

        let state = stands.text("state")?;
        let state = EntryState::ALL.into_iter().find(|known| known.name() == state);
        let lineage = match stands.text("lineage")? {
            "anon" => Lineage::Anon,
            account => {
                let account = AccountId::new(account);
                Lineage::Account(
                    account.map_err(|_| stands.not_a("lineage", "an account id or anon"))?,
                )
            }
        };

        Ok(Self {
            handle,
            local_id,
            intent,
            stamp: stamp.map_err(|_| written.not_a("stamp", "a stamp"))?,
            predict,
            predictions,
            base_texts: written.optional_object("baseTexts")?.cloned(),
            write_targets,
            accepted_effects: written.optional_receipts("acceptedEffects")?,
            inverse_of: written.optional_text("inverseOf")?.map(Box::from),
            state: state.ok_or_else(|| stands.not_a("state", "held, ready, sent or acked"))?,
            commit_order: stands.count("commitOrder")?,
            lineage,
            n: stands.optional_count("n")?,
            digest: stands.optional_text("digest")?.map(Box::from),
            release_at: stands.count("releaseAt")?,
            result_seq: stands.optional_count("resultSeq")?,
            result_epoch: stands.optional_text("resultEpoch")?.map(Box::from),
            orphan_of: stands.optional_text("orphanOf")?.map(Box::from),
        })
    }

    // An entry from its two bodies, each read as a tree.
    fn read_trees(
        handle: Handle,
        local_id: LocalId,
        registry: &Registry,
        writing: &Body,
        standing: &Body,
    ) -> Result<Self, BodyError> {
        let standing = standing.json()?;
        let writing = writing.json()?;
        let stands = Members::new(Self::TABLE, "standing", &standing, &Self::STANDING)?;
        let written = Members::new(Self::TABLE, "writing", &writing, &Self::WRITING)?;

        Self::read_halves(handle, local_id, registry, &written, &stands)
    }

    // The same without a tree of either: an entry that a gesture's deltas alone made, as almost every one is. None of any other, which `read_trees` reads or refuses.
    fn read_texts(
        handle: &Handle,
        local_id: &LocalId,
        registry: &Registry,
        writing: &Body,
        standing: &Body,
    ) -> Option<Self> {
        let mut writing = CanonicalWalk::new(writing.bytes())?;
        writing.sign(b'{')?;
        writing.member("intent")?;
        let intent = Intent::read(registry, &mut writing)?;
        writing.member("stamp")?;
        let stamp = Stamp::read(&mut writing)?;
        writing.sign(b'}')?;
        writing.end()?;

        let mut standing = CanonicalWalk::new(standing.bytes())?;
        standing.sign(b'{')?;
        standing.member("commitOrder")?;
        let commit_order = standing.count()?;
        let digest = standing.optional_text("digest")?;
        standing.member("lineage")?;
        let lineage = match standing.plain_text()? {
            "anon" => Lineage::Anon,
            account => Lineage::Account(AccountId::new(account).ok()?),
        };
        let n = standing.optional_count("n")?;
        let orphan_of = standing.optional_text("orphanOf")?;
        standing.member("releaseAt")?;
        let release_at = standing.count()?;
        let result_epoch = standing.optional_text("resultEpoch")?;
        let result_seq = standing.optional_count("resultSeq")?;
        standing.member("state")?;
        let state = standing.plain_text()?;
        let state = EntryState::ALL.into_iter().find(|known| known.name() == state)?;
        standing.sign(b'}')?;
        standing.end()?;

        Some(Self {
            handle: handle.clone(),
            local_id: local_id.clone(),
            intent,
            stamp,
            predict: None,
            predictions: None,
            base_texts: None,
            write_targets: None,
            accepted_effects: None,
            inverse_of: None,
            state,
            commit_order,
            lineage,
            n,
            digest,
            release_at,
            result_seq,
            result_epoch,
            orphan_of,
        })
    }

    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    pub fn local_id(&self) -> &LocalId {
        &self.local_id
    }

    pub fn state(&self) -> EntryState {
        self.state
    }

    // Whether the entry was never sent: held or ready, and under no number. A supersede takes a gesture whose entries all are, so what reads the queue for one and what replaces it ask this one question.
    pub fn is_unsent(&self) -> bool {
        match self.state {
            EntryState::Held | EntryState::Ready => self.n.is_none(),
            EntryState::Sent | EntryState::Acked => false,
        }
    }

    pub fn commit_order(&self) -> u64 {
        self.commit_order
    }

    // The number it was sent under; none of one that waits to be sent.
    pub fn n(&self) -> Option<u64> {
        self.n
    }

    // The refused entry whose notice holds this one's content, by its local id; none of an entry that is no orphan.
    pub fn orphan_of(&self) -> Option<&str> {
        self.orphan_of.as_deref()
    }

    pub fn result_seq(&self) -> Option<u64> {
        self.result_seq
    }

    // The epoch the server answered it in; none of one no answer reached.
    pub fn result_epoch(&self) -> Option<&str> {
        self.result_epoch.as_deref()
    }

    // Whether a view draws the same of it as of the form it had before: its content, what the server accepted of that, which of its predictions no cursor covers yet, and whether it lost its answer, which a cursor may have covered.
    pub fn draws_as(&self, other: &Self) -> bool {
        self.intent == other.intent
            && (self.result_seq.is_some() || other.result_seq.is_none())
            && self.predict == other.predict
            && self.accepted_effects == other.accepted_effects
            && self.uncovered() == other.uncovered()
    }

    // Whether its command predicted in scopes of their own, which its answer then versions by a receipt.
    pub fn is_scoped(&self) -> bool {
        self.predictions.is_some()
    }

    pub fn intent(&self) -> &Intent {
        &self.intent
    }

    // The stamp its gesture wrote at.
    pub fn stamp(&self) -> Stamp {
        self.stamp
    }

    // The device time its hold ends at; 0 of an entry that was never held.
    pub fn release_at(&self) -> u64 {
        self.release_at
    }

    // The inverse request whose slot it is, by that request's id; none of an entry no Undo reserved.
    pub fn inverse_of(&self) -> Option<&str> {
        self.inverse_of.as_deref()
    }

    // What a command predicted in its own scope, where it predicted for no other.
    pub fn predict(&self) -> &[RecordDelta] {
        self.predict.as_deref().unwrap_or_default()
    }

    // A command's predictions, each in its own scope; none of an entry that is no opted command's.
    pub fn predictions(&self) -> &[ScopedPrediction] {
        self.predictions.as_deref().unwrap_or_default()
    }

    // Everything its command predicted, each delta in its scope: its scoped predictions, or without them what it predicted in its own scope.
    pub fn predicted(&self) -> Vec<(&ScopeRef, &RecordDelta)> {
        let Some(predictions) = &self.predictions else {
            let own_scope = self.intent.scope();
            return self.predict().iter().map(|delta| (own_scope, delta)).collect();
        };

        let scoped = predictions.iter().flat_map(|prediction| {
            prediction.deltas().iter().map(move |delta| (prediction.scope(), delta))
        });
        scoped.collect()
    }

    // Everything it wrote and predicted, each delta in its scope, whether or not a cursor covers it: what the law's dependents are read from, where `drawn` is what a view folds. With scoped predictions its own deltas stand in the prediction of its own scope, and nowhere without one.
    pub fn effects(&self) -> Vec<(&ScopeRef, &RecordDelta)> {
        let placed = self.placed_effects().into_iter();
        placed.map(|(_, scope, delta)| (scope, delta)).collect()
    }

    // The same deltas, each with its place in the entry, by which it is put back changed.
    pub fn placed_effects(&self) -> Vec<(DeltaPlace, &ScopeRef, &RecordDelta)> {
        let own_scope = self.intent.scope();
        let written = self.intent.written().iter().enumerate();
        let written = written.map(|(place, delta)| (DeltaPlace::Written(place), own_scope, delta));
        let Some(predictions) = &self.predictions else {
            let predicted = self.predict().iter().enumerate();
            let predicted =
                predicted.map(|(place, delta)| (DeltaPlace::Predicted(place), own_scope, delta));
            return written.chain(predicted).collect();
        };

        let mut effects = Vec::new();
        for (prediction, scoped) in predictions.iter().enumerate() {
            if scoped.scope() == own_scope {
                effects.extend(written.clone());
            }

            let deltas = scoped.deltas().iter().enumerate();
            effects.extend(deltas.map(|(delta, held)| {
                let place = DeltaPlace::Scoped { prediction, delta };
                (place, scoped.scope(), held)
            }));
        }

        effects
    }

    // Every stamp the entry carries: its own, and those of everything it wrote and predicted.
    pub fn stamps(&self) -> Vec<Stamp> {
        let effects = self.effects().into_iter();
        let written = effects.flat_map(|(_, delta)| delta.stamps());
        [self.stamp].into_iter().chain(written).collect()
    }

    // What an Undo offer names of the entry in a scope; none where the entry draws nothing there while it is pending. Without scoped predictions it draws in its own scope, and the offer names what it wrote; with them it draws in the scope of each prediction no cursor covers yet, and the offer names what it draws there.
    pub fn offered(&self, scope: &ScopeRef) -> Option<Vec<&RecordName>> {
        if self.predictions.is_none() {
            let written = self.intent.written().iter().map(RecordDelta::name);
            return (self.intent.scope() == scope).then(|| written.collect());
        }

        let draws = self.uncovered().iter().any(|prediction| prediction.scope() == scope);
        draws.then(|| self.drawn(scope).into_iter().map(|(delta, _)| delta.name()).collect())
    }

    // The entry as an event ends it; none where the intent machine has no end for the event from the entry's state.
    pub fn ended(&self, event: IntentEvent) -> Option<EndedEntry> {
        match EntryState::targets(Some(self.state), event).first()? {
            EntryPlace::Ended(outcome) => Some(EndedEntry {
                local_id: self.local_id.clone(),
                outcome: *outcome,
                event,
                orphan_of: self.orphan_of.clone(),
            }),
            EntryPlace::Queued(_) => None,
        }
    }

    // The entry as a fold leaves it: without a part of its intent, and without what a command that goes predicted and what the server accepted of it.
    pub fn without(self, part: &EntryPart) -> Self {
        let intent = self.intent.without(part.deltas(), part.cmd(), part.guards());
        if !part.cmd() {
            return Self { intent, ..self };
        }

        Self {
            intent,
            predict: None,
            predictions: None,
            accepted_effects: None,
            ..self
        }
    }

    // The entry as a retire of records of a scope ends it: a held entry of the scope that runs no command of its own and whose deltas, of which it has one at least, are each the death of a record named. None of any other.
    pub fn retired(
        &self,
        registry: &Registry,
        scope: &ScopeRef,
        names: &BTreeSet<RecordName>,
    ) -> Option<EndedEntry> {
        let written = self.intent.written();
        let removes = written.iter().all(|delta| {
            delta.life().is_some_and(|life| !life.is_alive()) && names.contains(delta.name())
        });
        let only_removes = !written.is_empty() && removes && self.own_command(registry).is_none();
        if self.intent.scope() != scope || !only_removes {
            return None;
        }

        self.ended(IntentEvent::Retire)
    }

    // The command it runs of its own: none of an entry without a command, and none of one whose command is a capture, which is its deltas' own.
    pub fn own_command(&self, registry: &Registry) -> Option<&Cmd> {
        self.intent.cmd().filter(|cmd| {
            let declared = registry.command_id(cmd.name()).map(|id| registry.command(id));
            declared.and_then(CommandDecl::engine) != Some(EngineCommand::Capture)
        })
    }

    // Whether it is empty, as the law has it: no delta and no command of its own. A fold that leaves an entry so ends it.
    pub fn is_empty(&self, registry: &Registry) -> bool {
        self.intent.written().is_empty() && self.own_command(registry).is_none()
    }

    // Every record the entry touches, each in the scope it lives in and as often as it is named: those its intent's deltas, guards and command name, those its predictions name, and those its command's targets bound.
    pub fn touched(&self) -> Vec<Reference> {
        let scope = self.intent.scope();

        let written = self.intent.written().iter().flat_map(RecordDelta::touched);
        let guarded = self.intent.guards().iter().flat_map(Guard::touched);
        let called = self.intent.cmd().into_iter().flat_map(Cmd::touched);

        let predicted = self.predict.iter().flatten().flat_map(RecordDelta::touched);
        let predictions = self.predictions.iter().flatten().flat_map(ScopedPrediction::deltas);
        let scoped = predictions.flat_map(RecordDelta::touched);

        // A target names the record its command creates, under the id the command was called with and the id it resolved to, in the scope the command writes.
        let bound = self.write_targets.iter().flatten().flat_map(|target| {
            let names = [target.source().clone(), target.name()].into_iter();
            names.map(|name| Reference::new(Role::Creation, scope.clone(), name))
        });

        let named = written.chain(guarded).chain(called).chain(predicted).chain(scoped);
        named.cloned().chain(bound).collect()
    }

    // Its command's predictions that no cursor covers yet, which are what the entry still draws, each in its scope; none of an entry without scoped predictions.
    pub fn uncovered(&self) -> Vec<&ScopedPrediction> {
        let predictions = self.predictions.iter().flatten();
        predictions.filter(|prediction| !prediction.covered()).collect()
    }

    // What the entry draws in a scope while it is pending, in order: each delta with the versions the server accepted of it. Without scoped predictions that is what it wrote and predicted in its own scope; with them, each prediction no cursor covers yet, and before its own scope's what it wrote, at the versions its receipt accepted.
    pub fn drawn(&self, scope: &ScopeRef) -> Vec<(&RecordDelta, &[SlotVersion])> {
        let own_scope = self.intent.scope();
        let as_written: &[SlotVersion] = &[];

        if self.predictions.is_none() {
            if own_scope != scope {
                return Vec::new();
            }

            let predicted = self.predict.iter().flatten();
            let deltas = self.intent.written().iter().chain(predicted);
            return deltas.map(|delta| (delta, as_written)).collect();
        }

        let mut receipts = self.accepted_effects.iter().flatten();
        let receipt = receipts.find(|receipt| receipt.scope() == own_scope);
        let rows = receipt.map(EffectReceipt::rows).unwrap_or_default();

        let mut drawn = Vec::new();
        let uncovered = self.uncovered().into_iter();
        for prediction in uncovered.filter(|prediction| prediction.scope() == scope) {
            if prediction.scope() == own_scope {
                for delta in self.intent.written() {
                    let name = delta.name();
                    let mut rows = rows.iter();
                    let row = rows
                        .find(|row| row.type_name() == name.type_name() && row.id() == name.id());
                    drawn.push((delta, row.map(RowReceipt::slots).unwrap_or(as_written)));
                }
            }

            drawn.extend(prediction.deltas().iter().map(|delta| (delta, as_written)));
        }

        drawn
    }

    // What the gesture wrote and what the server accepted of it: the intent unnumbered, each prediction as written.
    fn writing(&self) -> ObjectBuilder {
        let mut writing = ObjectBuilder::new()
            .json("intent", self.intent.to_json(None))
            .json("stamp", self.stamp.to_json());

        if let Some(predict) = &self.predict {
            let predict = predict.iter().map(RecordDelta::to_json).collect();
            writing = writing.json("predict", Json::Array(predict));
        }
        if let Some(predictions) = &self.predictions {
            let written = predictions.iter().map(|prediction| prediction.written().object());
            writing = writing.json("predictions", Json::Array(written.collect()));
        }
        if let Some(base_texts) = &self.base_texts {
            writing = writing.json("baseTexts", Json::Object(base_texts.clone()));
        }
        if let Some(targets) = &self.write_targets {
            let targets = targets.iter().map(WriteTarget::to_json).collect();
            writing = writing.json("writeTargets", Json::Array(targets));
        }
        if let Some(effects) = &self.accepted_effects {
            let effects = effects.iter().map(EffectReceipt::to_json).collect();
            writing = writing.json("acceptedEffects", Json::Array(effects));
        }
        if let Some(request) = &self.inverse_of {
            writing = writing.str("inverseOf", request);
        }

        writing
    }

    // Where the entry is in the queue and what its answer was, added to what the builder already holds of it.
    fn standing(&self, standing: ObjectBuilder) -> ObjectBuilder {
        let lineage = match &self.lineage {
            Lineage::Anon => "anon",
            Lineage::Account(account) => account.as_str(),
        };
        let mut standing = standing
            .str("state", self.state.name())
            .count("commitOrder", self.commit_order)
            .str("lineage", lineage)
            .count("releaseAt", self.release_at);

        let counts = [("n", self.n), ("resultSeq", self.result_seq)];
        for (member, count) in counts {
            if let Some(count) = count {
                standing = standing.count(member, count);
            }
        }
        let texts = [
            ("digest", &self.digest),
            ("resultEpoch", &self.result_epoch),
            ("orphanOf", &self.orphan_of),
        ];
        for (member, text) in texts {
            if let Some(text) = text {
                standing = standing.str(member, text);
            }
        }

        standing
    }

    // The law's form: both halves in one object, its intent numbered, with the members that repeat its key and intent.
    pub fn canonical(&self) -> Canonical {
        let mut entry = self
            .standing(self.writing())
            .json("intent", self.intent.to_json(self.n))
            .str("localId", &self.local_id.text())
            .str("gestureId", self.intent.gesture().as_str())
            .str("scope", &self.intent.scope().to_string());
        if let Some(predictions) = &self.predictions {
            let joined = predictions
                .iter()
                .map(|prediction| prediction.standing(prediction.written()).object());
            entry = entry.json("predictions", Json::Array(joined.collect()));
        }

        Canonical::new(&entry.object())
    }
}

impl Entity for OutboxEntry {
    fn keys(&self) -> Vec<Key> {
        let [standing, writing] = OutboxEntry::keys(&self.handle, &self.local_id);
        vec![standing, writing]
    }

    // An entry from the bodies under its two keys: its standing and its writing, neither without the other.
    fn decode(bodies: &Bodies<'_>, registry: &Registry) -> Result<Self, BodyError> {
        let key = bodies.whole().key();
        let handle = key.handle()?;
        let local_id = LocalId::parse(&key.text(1, "a local id")?);
        let local_id = local_id.ok_or(KeyError::new(Self::TABLE, 1, "a local id"))?;

        // Each key names its half before a body is read: one that names neither is no key of an entry.
        let halves = bodies.each();
        let mut named = Vec::new();
        for half in &halves {
            let name = half.key().text(2, "standing or writing")?;
            let name = Self::HALVES.into_iter().find(|half| *half == name);
            named.push(name.ok_or(KeyError::new(Self::TABLE, 2, "standing or writing"))?);
        }
        let [standing, writing] = halves[..] else {
            let half = named.first().copied().unwrap_or("half");
            return Err(BodyError::new(Self::TABLE, BodyFault::HalfAlone { half }));
        };
        if named != Self::HALVES {
            return Err(KeyError::new(Self::TABLE, 2, "standing, then writing").into());
        }

        let entry = match Self::read_texts(&handle, &local_id, registry, writing, standing) {
            Some(entry) => entry,
            None => Self::read_trees(handle, local_id, registry, writing, standing)?,
        };

        // Its key names the gesture its intent holds: a writing under another gesture's key says another entry.
        if entry.local_id.gesture() != entry.intent.gesture() {
            let names = "its intent's gesture id and an index";
            return Err(KeyError::new(Self::TABLE, 1, names).into());
        }

        Ok(entry)
    }
}

impl Stored for OutboxEntry {
    // Both halves, changed or not: which of them a store already holds is the batch's to say, with the slice it was read from.
    fn stored(&self) -> Vec<StoredRecord> {
        let handle = &self.handle;
        let scope = self.intent.scope();
        let [standing_key, writing_key] = Self::keys(handle, &self.local_id);

        // Its standing is found by its state in commit order, and a held one by its deadline.
        let mut standing = self.standing(ObjectBuilder::new());
        if let Some(predictions) = &self.predictions {
            let stands = predictions
                .iter()
                .map(|prediction| prediction.standing(ObjectBuilder::new()).object());
            standing = standing.json("predictions", Json::Array(stands.collect()));
        }
        let standing = Body::new(standing_key, Canonical::new(&standing.object()));
        let mut standing_keys = vec![SearchKey::standing(
            handle,
            self.state.name(),
            self.commit_order,
        )];
        if self.state == EntryState::Held {
            standing_keys.push(SearchKey::due(handle, self.release_at));
        }

        // Its writing is found by its gesture and by each scope it writes: its intent's, and each prediction's own.
        let writing = Body::new(writing_key, Canonical::new(&self.writing().object()));
        let predictions = self.predictions.iter().flatten();
        let scopes = [scope].into_iter().chain(predictions.clone().map(ScopedPrediction::scope));
        let mut writing_keys = vec![SearchKey::gesture(self.intent.gesture())];
        writing_keys.extend(scopes.map(|scope| SearchKey::written(handle, scope)));

        // By each record it draws, and by each place it writes in a list, whether its intent writes it or a prediction does.
        let written = self.intent.written().iter().map(|delta| (scope, delta));
        let predicted = self.predict.iter().flatten().map(|delta| (scope, delta));
        let scoped = predictions.flat_map(|prediction| {
            prediction.deltas().iter().map(move |delta| (prediction.scope(), delta))
        });
        let mut drawn = BTreeSet::new();
        for (scope, delta) in written.chain(predicted).chain(scoped) {
            let name = delta.name();
            writing_keys.push(SearchKey::drawn(handle, name.type_name(), name.id(), scope));
            drawn.insert((scope, name));

            for (field, place) in delta.places() {
                writing_keys.push(SearchKey::queued_place(
                    handle,
                    scope,
                    delta.name().type_name(),
                    field,
                    place,
                ));
            }
        }

        // By each record it touches beside those, in the scope that record lives in. One it draws as well stands under that key alone, so an entry has no more keys than records it touches.
        for reference in self.touched() {
            let scope = reference.scope();
            let name = reference.name();
            if !drawn.contains(&(scope, name)) {
                writing_keys.push(SearchKey::referred(
                    handle,
                    name.type_name(),
                    name.id(),
                    scope,
                ));
            }
        }
        writing_keys.sort();
        writing_keys.dedup();

        vec![
            StoredRecord::new(standing, standing_keys),
            StoredRecord::new(writing, writing_keys),
        ]
    }
}

#[cfg(test)]
mod tests {
    use std::slice;

    use sync_core::id::ReplicaId;

    use super::*;
    use crate::store::batch::{Batch, StoreWrite};
    use crate::store::selection::{KeySet, Selection};
    use crate::store::slice::{Answered, Slice};

    fn probe_registry() -> Registry {
        let document = include_bytes!("../../../../../api-contract/sync/probe.registry.json");
        Registry::load(&Json::parse(document).unwrap()).unwrap()
    }

    // One entry of the probe's queue, whose standing and writing members a test words itself.
    fn queued(handle: &Handle, standing: &str, writing: &str) -> OutboxEntry {
        let entry = format!(
            r#"{{"localId":"g1/0","gestureId":"g1","scope":"self/probe","releaseAt":0,{standing},
                "stamp":"5000:0:r_aaaaaaaaaaaa",{writing}
                "intent":{{"scope":"self/probe","gestureId":"g1",
                           "d":[{{"t":"card","id":"cardAAAA0001","f":{{"title":["Big task","5000:0:r_aaaaaaaaaaaa"]}}}}]}}}}"#
        );
        OutboxEntry::new(
            handle.clone(),
            &probe_registry(),
            &Json::parse(entry.as_bytes()).unwrap(),
        )
        .unwrap()
    }

    // Entries that are read without a tree, with every member that such a one has: one held, that makes a record; one in a tree's scope, of a tuple's id, of texts edited from a rev and from a text, and of a type nobody declares; and an account's, that was sent and answered.
    fn plain_entries(handle: &Handle) -> [OutboxEntry; 3] {
        let written = |scope: &str, standing: &str, deltas: &str| {
            let entry = format!(
                r#"{{"localId":"g1/0","gestureId":"g1","scope":"{scope}",{standing},"stamp":"5000:0:r_aaaaaaaaaaaa",
                    "intent":{{"scope":"{scope}","gestureId":"g1","d":[{deltas}]}}}}"#
            );
            let entry = Json::parse(entry.as_bytes()).unwrap();
            OutboxEntry::new(handle.clone(), &probe_registry(), &entry).unwrap()
        };

        let held = written(
            "self/probe",
            r#""state":"held","lineage":"anon","commitOrder":1,"releaseAt":5000"#,
            r#"{"t":"card","id":"cardAAAA0001","born":"5000:0:r_aaaaaaaaaaaa","life":["alive","5000:0:r_aaaaaaaaaaaa"],
                "f":{"title":["Big \"task\"\n😀","5000:0:r_aaaaaaaaaaaa"],"ord":["a0","5000:1:r_aaaaaaaaaaaa"],
                     "rank":[-1.5e-7,"5000:0:r_aaaaaaaaaaaa"],"marks":[{"big":[null,true]},"5000:0:r_aaaaaaaaaaaa"]}}"#,
        );
        let in_a_tree = written(
            "tree/b_00000001",
            r#""state":"ready","lineage":"anon","commitOrder":2,"releaseAt":0"#,
            r#"{"t":"link","id":["big","small"],"life":["dead","5000:0:r_aaaaaaaaaaaa"]},
               {"t":"meta","id":"meta","v":{"number":7},"f":{},
                "x":{"guide":{"text":"Second draft","base":{"rev":3}},"notes":{"text":"Second","base":{"text":"First"}}}},
               {"t":"ghost","id":"big","f":{"shine":["gold","5000:0:r_aaaaaaaaaaaa"]}}"#,
        );
        let answered = written(
            "self/probe",
            r#""state":"acked","lineage":"A","commitOrder":3,"releaseAt":0,"n":4,"digest":"sha256","resultSeq":5,
               "resultEpoch":"e1","orphanOf":"g0/0""#,
            r#"{"t":"card","id":"cardAAAA0001","f":{"title":["Big task","5000:0:r_aaaaaaaaaaaa"]}}"#,
        );

        [held, in_a_tree, answered]
    }

    // A slice of one answer: the whole queue of the entry's replica, which held this entry.
    fn loaded(held: &OutboxEntry) -> Slice {
        let whole_queue = Selection::new(KeySet::replica(Table::OutboxEntry, &held.handle));
        let halves = held.stored().into_iter().map(|record| record.body().clone());
        Slice::new(vec![Answered::new(whole_queue, halves.collect()).unwrap()])
    }

    #[test]
    fn an_entry_touches_what_its_deltas_guards_command_predictions_and_bound_targets_name() {
        let registry = probe_registry();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let touched = |scope: &str, writing: &str| {
            let entry = format!(
                r#"{{"localId":"g1/0","gestureId":"g1","scope":"{scope}","releaseAt":0,"state":"ready",
                    "lineage":"anon","commitOrder":1,"stamp":"5000:0:r_aaaaaaaaaaaa",{writing}}}"#
            );
            let entry = Json::parse(entry.as_bytes()).unwrap();
            OutboxEntry::new(handle.clone(), &registry, &entry).unwrap().touched()
        };
        let named = |role: Role, scope: &str, type_name: &str, id: &str| {
            let id = RecordId::new(&Json::parse(id.as_bytes()).unwrap()).unwrap();
            let name = RecordName::new(type_name, id);
            Reference::new(role, ScopeRef::new(scope).unwrap(), name)
        };

        // A write held to a link: the guard touches the link and both tags its id names, as a delta of the link would.
        let guarded = touched(
            "tree/b_00000001",
            r#""intent":{"scope":"tree/b_00000001","gestureId":"g1",
                "d":[{"t":"meta","id":"meta","f":{"title":["Big tree","5000:0:r_aaaaaaaaaaaa"]}}],
                "guard":[{"t":"link","id":["big","small"],"field":"strength","stamp":null}]}"#,
        );
        let tree = "tree/b_00000001";
        assert_eq!(
            guarded,
            [
                named(Role::Identity, tree, "meta", r#""meta""#),
                named(Role::Identity, tree, "link", r#"["big","small"]"#),
                named(Role::Ordinary, tree, "tag", r#""big""#),
                named(Role::Ordinary, tree, "tag", r#""small""#),
            ]
        );

        // A command that makes a board: what its arguments name, the board it proposes, what it predicts, and its target under the id it was called with and the id it was bound to.
        let sprouted = touched(
            "self/probe",
            r#""intent":{"scope":"self/probe","gestureId":"g1",
                "cmd":{"name":"probe.sprout","args":{"board":"b_00000001","tag":"big","child":"b_00000002"}}},
               "predict":[{"t":"board","id":"b_00000002"}],
               "writeTargets":[{"t":"board","from":"b_00000002","id":"b_00000003"}]"#,
        );
        let product = "self/probe";
        assert_eq!(
            sprouted,
            [
                named(Role::Ordinary, product, "board", r#""b_00000001""#),
                named(Role::Ordinary, tree, "tag", r#""big""#),
                named(Role::Creation, product, "board", r#""b_00000002""#),
                named(Role::Identity, product, "board", r#""b_00000002""#),
                named(Role::Creation, product, "board", r#""b_00000002""#),
                named(Role::Creation, product, "board", r#""b_00000003""#),
            ]
        );

        // A command that predicts in two scopes touches each record in the scope its prediction names, after what its arguments name in the order its registry lists them.
        let branched = touched(
            "self/probe",
            r#""intent":{"scope":"self/probe","gestureId":"g1",
                "cmd":{"name":"probe.branch","args":{"parent":"b_00000001","child":"b_00000002","title":"Small tree"}}},
               "predictions":[
                {"scope":"self/probe","d":[{"t":"board","id":"b_00000002"}]},
                {"scope":"tree/b_00000002","d":[{"t":"meta","id":"meta","f":{"title":["Small tree","5000:0:r_aaaaaaaaaaaa"]}}]}]"#,
        );
        assert_eq!(
            branched,
            [
                named(Role::Ordinary, product, "board", r#""b_00000002""#),
                named(Role::Ordinary, product, "board", r#""b_00000001""#),
                named(Role::Identity, product, "board", r#""b_00000002""#),
                named(Role::Identity, "tree/b_00000002", "meta", r#""meta""#),
            ]
        );
    }

    #[test]
    fn an_entry_of_deltas_alone_is_read_from_its_texts_as_from_their_trees() {
        let registry = probe_registry();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());

        for entry in plain_entries(&handle) {
            let [standing, writing] = entry.stored().try_into().unwrap();
            let read = OutboxEntry::read_texts(
                &handle,
                &entry.local_id,
                &registry,
                writing.body(),
                standing.body(),
            );
            assert_eq!(read, Some(entry));
        }
    }

    #[test]
    fn an_entry_with_a_byte_changed_is_never_read_from_its_texts_as_its_trees_are_not() {
        let registry = probe_registry();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let replacements = b"{}[],:\"\\09-. eant\n\x7f\xff";
        let changed = |body: &Body| {
            let bytes = body.bytes();
            let mut changed = vec![[bytes, b" "].concat(), [bytes, bytes].concat()];
            for at in 0..bytes.len() {
                let (before, after) = bytes.split_at(at);
                changed.push(before.to_vec());
                changed.push([before, &after[1..]].concat());
                changed.push([before, &after[..1], after].concat());
                changed
                    .extend(replacements.iter().map(|new| [before, &[*new], &after[1..]].concat()));
            }
            let changed = changed.into_iter().map(|text| Body::stored(body.key().clone(), &text));
            changed.collect::<Vec<Body>>()
        };

        for entry in plain_entries(&handle) {
            let [standing, writing] = entry.stored().try_into().unwrap();
            let standing = standing.body();
            let writing = writing.body();

            let of_writing = changed(writing).into_iter().map(|text| (text, standing.clone()));
            let of_standing = changed(standing).into_iter().map(|text| (writing.clone(), text));
            for (writing, standing) in of_writing.chain(of_standing) {
                let local_id = entry.local_id.clone();
                let read =
                    OutboxEntry::read_texts(&handle, &local_id, &registry, &writing, &standing);
                let Some(read) = read else {
                    continue;
                };

                let by_trees = OutboxEntry::read_trees(
                    handle.clone(),
                    local_id,
                    &registry,
                    &writing,
                    &standing,
                );
                assert_eq!(by_trees, Ok(read));
            }
        }
    }

    // An entry's local id is its intent's gesture id and an index, in the law's form and in a store's keys alike.
    #[test]
    fn an_entry_is_read_from_both_its_halves_under_the_keys_its_writing_names() {
        let registry = probe_registry();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let ready = queued(
            &handle,
            r#""state":"ready","lineage":"anon","commitOrder":1"#,
            "",
        );
        let [standing, writing] = ready.stored().try_into().unwrap();
        let standing = standing.body();
        let writing = writing.body();

        let under = |local_id: &str, half: &str, body: &Body| {
            let parts = [handle.as_str(), local_id, half].map(KeyPart::text);
            Body::stored(Key::new(Table::OutboxEntry, &parts), body.bytes())
        };
        let read = |first: &Body, others: &[Body]| OutboxEntry::read(first, others, &registry);
        let key_fault = |part: usize, names: &'static str| -> Result<OutboxEntry, BodyError> {
            Err(KeyError::new(Table::OutboxEntry, part, names).into())
        };
        let alone = |half: &'static str| -> Result<OutboxEntry, BodyError> {
            Err(BodyError::new(
                Table::OutboxEntry,
                BodyFault::HalfAlone { half },
            ))
        };

        assert_eq!(read(standing, slice::from_ref(writing)), Ok(ready));
        assert_eq!(
            read(writing, slice::from_ref(standing)),
            key_fault(2, "standing, then writing")
        );
        assert_eq!(
            read(&under("g1/0", "draft", standing), &[]),
            key_fault(2, "standing or writing")
        );
        assert_eq!(read(standing, &[]), alone("standing"));
        assert_eq!(read(writing, &[]), alone("writing"));

        // Under another gesture's keys the writing names one gesture and its key another. Under its own gesture's other index nothing a body holds tells.
        let of_another_gesture = [
            under("g2/0", "standing", standing),
            under("g2/0", "writing", writing),
        ];
        let of_another_index = [
            under("g1/1", "standing", standing),
            under("g1/1", "writing", writing),
        ];
        assert_eq!(
            read(&of_another_gesture[0], &of_another_gesture[1..]),
            key_fault(1, "its intent's gesture id and an index")
        );
        assert_eq!(
            read(&of_another_index[0], &of_another_index[1..]).map(|entry| entry.local_id.text()),
            Ok("g1/1".to_string())
        );

        // The law's form names its entry itself: one whose local id is another gesture's is an entry its type does not read.
        let named_for_another_gesture = br#"{"localId":"g2/0","gestureId":"g1","scope":"self/probe","releaseAt":0,
            "state":"ready","lineage":"anon","commitOrder":1,"stamp":"5000:0:r_aaaaaaaaaaaa",
            "intent":{"scope":"self/probe","gestureId":"g1",
                      "d":[{"t":"card","id":"cardAAAA0001","f":{"title":["Big task","5000:0:r_aaaaaaaaaaaa"]}}]}}"#;
        let named_for_another_gesture = Json::parse(named_for_another_gesture).unwrap();
        let not_its_gestures = BodyFault::NotA {
            member: "localId",
            expected: "its intent's gesture id and an index",
        };
        assert_eq!(
            OutboxEntry::new(handle.clone(), &registry, &named_for_another_gesture),
            Err(BodyError::new(Table::OutboxEntry, not_its_gestures))
        );
    }

    // An entry's halves change apart: where it stands at each step, what it wrote only when the law rewrites it.
    #[test]
    fn an_entry_changed_and_put_is_written_by_the_half_that_changed() {
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let anon = r#""lineage":"anon","commitOrder":1"#;
        let ready = queued(&handle, &format!(r#""state":"ready",{anon}"#), "");
        let sent = queued(&handle, &format!(r#""state":"sent","n":1,{anon}"#), "");
        let rebased = queued(
            &handle,
            &format!(r#""state":"ready",{anon}"#),
            r#""baseTexts":{"card/cardAAAA0001/body":"First draft"},"#,
        );

        let halves_written = |held: &OutboxEntry, changed: &OutboxEntry| -> Vec<String> {
            let mut batch = Batch::new();
            batch.put(changed);

            let halves = batch.into_writes(loaded(held)).into_iter().map(|write| match write {
                StoreWrite::Put(record) => record.body().key().text(2, "a half").unwrap().into(),
                StoreWrite::Delete(_) => "a delete".into(),
            });
            halves.collect()
        };

        assert_eq!(halves_written(&ready, &ready), [] as [&str; 0]);
        assert_eq!(halves_written(&ready, &sent), ["standing"]);
        assert_eq!(halves_written(&sent, &rebased), ["standing", "writing"]);
        assert_eq!(halves_written(&rebased, &ready), ["writing"]);
    }

    // A sign-in moves the signed-out replica's work into the account's: the same writing under another key is another record.
    #[test]
    fn an_entry_moved_to_another_replica_is_put_whole_after_its_old_replica_goes_by_one_range() {
        let signed_out =
            Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let account = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000002").unwrap());
        let queued_signed_out = queued(
            &signed_out,
            r#""state":"ready","lineage":"anon","commitOrder":1"#,
            "",
        );
        let moved = queued(
            &account,
            r#""state":"ready","lineage":"John Doe","commitOrder":7"#,
            "",
        );
        let old_queue = KeySet::replica(Table::OutboxEntry, &signed_out);

        let mut batch = Batch::new();
        batch.delete(old_queue.clone());
        batch.put(&moved);

        let [standing, writing] = moved.stored().try_into().unwrap();
        assert_eq!(
            batch.into_writes(loaded(&queued_signed_out)),
            [
                StoreWrite::Delete(old_queue),
                StoreWrite::Put(standing),
                StoreWrite::Put(writing)
            ]
        );
    }

    // What a decision did earlier in its batch decides whether an entry as the store held it must be written after all.
    #[test]
    fn an_entry_put_as_it_was_read_is_written_only_where_the_batch_changed_or_deleted_it_before() {
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let anon = r#""lineage":"anon","commitOrder":1"#;
        let ready = queued(&handle, &format!(r#""state":"ready",{anon}"#), "");
        let sent = queued(&handle, &format!(r#""state":"sent","n":1,{anon}"#), "");
        let [standing, writing] = ready.stored().try_into().unwrap();
        let whole_queue = KeySet::replica(Table::OutboxEntry, &handle);
        let written_in_its_scope =
            KeySet::touching_scope(&handle, &ScopeRef::new("self/probe").unwrap());

        let mut changed_and_back = Batch::new();
        changed_and_back.put(&sent);
        changed_and_back.put(&ready);
        let mut deleted_then_put = Batch::new();
        deleted_then_put.delete(whole_queue.clone());
        deleted_then_put.put(&ready);
        let mut found_by_its_scope_then_put = Batch::new();
        found_by_its_scope_then_put.delete(written_in_its_scope.clone());
        found_by_its_scope_then_put.put(&ready);

        assert_eq!(changed_and_back.into_writes(loaded(&ready)), []);
        assert_eq!(
            deleted_then_put.into_writes(loaded(&ready)),
            [
                StoreWrite::Delete(whole_queue),
                StoreWrite::Put(standing),
                StoreWrite::Put(writing.clone())
            ]
        );
        // A delete by the scope finds an entry's writing and never its standing, which the store then still holds.
        assert_eq!(
            found_by_its_scope_then_put.into_writes(loaded(&ready)),
            [
                StoreWrite::Delete(written_in_its_scope),
                StoreWrite::Put(writing)
            ]
        );
    }

    #[test]
    fn a_local_id_is_read_from_the_one_text_it_is_written_as_and_from_no_other_spelling() {
        let first = LocalId::parse("g1/0").unwrap();
        let eleventh = LocalId::parse("g1/10").unwrap();

        assert_eq!(first.text(), "g1/0");
        assert_eq!(eleventh.text(), "g1/10");

        let spelled_otherwise = ["g1/00", "g1/010", "g1/+1", "g1/1.0", "g1/", "g1"];
        let read: Vec<Option<LocalId>> =
            spelled_otherwise.iter().map(|text| LocalId::parse(text)).collect();
        assert_eq!(read, [None, None, None, None, None, None]);
    }

    #[test]
    fn an_entry_is_unsent_while_it_is_held_or_ready_under_no_number() {
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let standings = [
            r#""state":"held""#,
            r#""state":"ready""#,
            r#""state":"ready","n":1"#,
            r#""state":"sent","n":1"#,
            r#""state":"acked","n":1,"resultSeq":10,"resultEpoch":"ep-1""#,
        ];

        let unsent = standings.map(|standing| {
            let standing = format!(r#"{standing},"lineage":"anon","commitOrder":1"#);
            queued(&handle, &standing, "").is_unsent()
        });

        assert_eq!(unsent, [true, true, false, false, false]);
    }

    // The law's retire ends a gesture whose every delta removes a listed record, which means one delta at least: an entry that holds none is not retired, whether its intent holds an empty list or no list. No commit writes such an entry and a fold that leaves one ends it, so only the rule itself shows it.
    #[test]
    fn a_retire_ends_a_held_removal_of_a_listed_record_in_its_scope_and_nothing_else() {
        let registry = probe_registry();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let scope = ScopeRef::new("self/probe").unwrap();
        let listed = BTreeSet::from([RecordName::new("day", RecordId::named("2026-09-01"))]);
        let writings = [
            r#","d":[{"t":"day","id":"2026-09-01","life":["dead","5000:0:r_aaaaaaaaaaaa"]}]"#,
            // A listed record written and not removed, a removal of a record no list names, and an entry of no delta.
            r#","d":[{"t":"day","id":"2026-09-01","life":["alive","5000:0:r_aaaaaaaaaaaa"]}]"#,
            r#","d":[{"t":"day","id":"2026-09-02","life":["dead","5000:0:r_aaaaaaaaaaaa"]}]"#,
            r#","d":[]"#,
            "",
        ];

        let ends = |writing: &str, scope: &ScopeRef| {
            let entry = format!(
                r#"{{"localId":"g1/0","gestureId":"g1","lineage":"anon","scope":"self/probe","state":"held","commitOrder":1,
                    "releaseAt":14000,"stamp":"5000:0:r_aaaaaaaaaaaa","intent":{{"scope":"self/probe","gestureId":"g1"{writing}}}}}"#
            );
            let entry = Json::parse(entry.as_bytes()).unwrap();
            let entry = OutboxEntry::new(handle.clone(), &registry, &entry).unwrap();

            let ended = entry.retired(&registry, scope, &listed);
            ended.map(|ended| Canonical::new(&ended.to_json()).into_string())
        };
        let retired = writings.map(|writing| ends(writing, &scope));
        let of_another_scope = ends(writings[0], &ScopeRef::new("tree/b_0000000a").unwrap());

        let by_the_retire = r#"{"event":"retire","localId":"g1/0","outcome":"undone"}"#;
        assert_eq!(
            retired,
            [Some(by_the_retire.to_string()), None, None, None, None]
        );
        assert_eq!(of_another_scope, None);
    }

    #[test]
    fn a_released_hold_is_ready_with_its_deadline_and_no_other_entry_is_moved() {
        let registry = probe_registry();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let standing_as = |standing: &str| {
            let entry = format!(
                r#"{{"localId":"g1/0","gestureId":"g1","scope":"self/probe","releaseAt":12000,{standing},
                    "lineage":"anon","commitOrder":1,"stamp":"5000:0:r_aaaaaaaaaaaa",
                    "intent":{{"scope":"self/probe","gestureId":"g1",
                               "d":[{{"t":"card","id":"cardAAAA0001","f":{{"title":["Big task","5000:0:r_aaaaaaaaaaaa"]}}}}]}}}}"#
            );
            let entry = Json::parse(entry.as_bytes()).unwrap();
            OutboxEntry::new(handle.clone(), &registry, &entry).unwrap()
        };
        let held = standing_as(r#""state":"held""#);
        let ready = standing_as(r#""state":"ready""#);
        let sent = standing_as(r#""state":"sent","n":1"#);
        let acked = standing_as(r#""state":"acked","n":1,"resultSeq":10,"resultEpoch":"ep-1""#);

        let released = held.clone().released();

        // The entry a store reads ready under the same deadline: nothing but its state moved.
        assert_eq!(released, ready);

        // It is found among the ready entries and no longer among the holds, and a store that held it writes its standing half alone.
        let [standing, _] = released.stored().try_into().unwrap();
        let mut batch = Batch::new();
        batch.put(&released);
        assert_eq!(
            standing.search_keys(),
            [SearchKey::standing(&handle, "ready", 1)]
        );
        assert_eq!(
            batch.into_writes(loaded(&held)),
            [StoreWrite::Put(standing)]
        );

        // Nothing but a hold is released.
        assert_eq!(ready.clone().released(), ready);
        assert_eq!(sent.clone().released(), sent);
        assert_eq!(acked.clone().released(), acked);
    }

    // With scoped predictions what an entry wrote is an effect once, where the prediction of its own scope stands, and nowhere where its command predicts in other scopes alone. No commit writes the second, since a command's predictions begin with its gesture's scope, and an entry read so decodes all the same.
    #[test]
    fn what_an_entry_wrote_is_an_effect_in_the_prediction_of_its_own_scope_and_nowhere_without_one()
    {
        let registry = probe_registry();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let effects = |predictions: &str| {
            let entry = format!(
                r#"{{"localId":"g1/0","gestureId":"g1","scope":"self/probe","releaseAt":0,"state":"ready",
                    "lineage":"anon","commitOrder":1,"stamp":"5000:0:r_aaaaaaaaaaaa",
                    "intent":{{"scope":"self/probe","gestureId":"g1",
                        "cmd":{{"name":"probe.branch","args":{{"parent":"b_00000001","child":"b_00000002","title":"Small tree"}}}},
                        "d":[{{"t":"card","id":"cardAAAA0001","f":{{"title":["Big task","5000:0:r_aaaaaaaaaaaa"]}}}}]}},
                    "predictions":[{predictions}]}}"#
            );
            let entry = Json::parse(entry.as_bytes()).unwrap();
            let entry = OutboxEntry::new(handle.clone(), &registry, &entry).unwrap();

            let effects = entry.effects().into_iter();
            let effects =
                effects.map(|(scope, delta)| format!("{scope} {}", delta.name().type_name()));
            effects.collect::<Vec<String>>()
        };
        let own = r#"{"scope":"self/probe","d":[{"t":"board","id":"b_00000002"}]}"#;
        let of_the_tree = r#"{"scope":"tree/b_00000002","d":[{"t":"meta","id":"meta","f":{"title":["Small tree","5000:0:r_aaaaaaaaaaaa"]}}]}"#;

        let in_both = effects(&format!("{own},{of_the_tree}"));
        let in_the_tree_alone = effects(of_the_tree);

        assert_eq!(
            in_both,
            [
                "self/probe card",
                "self/probe board",
                "tree/b_00000002 meta"
            ]
        );
        assert_eq!(in_the_tree_alone, ["tree/b_00000002 meta"]);
    }
}
