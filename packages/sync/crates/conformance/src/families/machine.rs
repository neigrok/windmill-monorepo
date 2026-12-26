use std::collections::BTreeMap;

use sync_core::json::{Json, Object, ObjectBuilder};
use sync_replica::model::outbox_entry::{EntryOutcome, EntryPlace, EntryState, IntentEvent};
use sync_replica::model::replica_meta::{ReplicaEvent, ReplicaLife, ReplicaStateName};
use sync_server::admission::lifecycle::{ScopeEvent, ScopeLife};

use crate::corpus::CorpusFile;
use crate::errors::CorpusError;
use crate::names::EntryName;

// `machine/scope.json`: the scope machine, `{to}` for a move it takes, else `{error: true}`.
pub fn scope_moves(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let input = vector.input();
        let named = |member: &str| input.get(member).and_then(Json::as_str);

        let from = ScopeLife::ALL.into_iter().find(|life| named("from") == Some(life.name()));
        let Some(from) = from else {
            return Err(file.malformed(vector, "from names no scope life"));
        };
        let event = ScopeEvent::ALL.into_iter().find(|event| named("event") == Some(event.name()));
        let Some(event) = event else {
            return Err(file.malformed(vector, "event names no scope event"));
        };
        let to = match named("to") {
            Some(to) => match ScopeLife::ALL.into_iter().find(|life| life.name() == to) {
                Some(to) => Some(to),
                None => return Err(file.malformed(vector, "to names no scope life")),
            },
            None => None,
        };

        let moved = from.transition(event).filter(|next| to.is_none_or(|to| to == *next));
        let answer = match moved {
            Some(next) => (Box::from("to"), Json::String(next.name().into())),
            None => (Box::from("error"), Json::Bool(true)),
        };
        let answer = Json::Object(Object::new(BTreeMap::from([answer])));
        answers.push((vector.name().clone(), answer));
    }

    Ok(answers)
}

// `machine/intent.json`: `{to}` where the intent machine allows the target, or its first where none is named.
pub fn intent_moves(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let input = vector.input();
        let named = |member: &str| input.get(member).and_then(Json::as_str);
        let place_name = |place: &EntryPlace| match place {
            EntryPlace::Queued(state) => state.name(),
            EntryPlace::Ended(outcome) => outcome.name(),
        };

        let event = IntentEvent::ALL.into_iter().find(|event| named("event") == Some(event.name()));
        let Some(event) = event else {
            return Err(file.malformed(vector, "event names no intent event"));
        };
        // An intent not yet enqueued leaves from none, and one that ended leaves from nowhere.
        let targets = match (input.get("from"), named("from")) {
            (Some(Json::Null), _) => EntryState::targets(None, event),
            (_, Some(from)) => {
                let state = EntryState::ALL.into_iter().find(|state| state.name() == from);
                let ended = EntryOutcome::ALL.into_iter().any(|outcome| outcome.name() == from);
                match (state, ended) {
                    (Some(state), _) => EntryState::targets(Some(state), event),
                    (None, true) => &[],
                    (None, false) => {
                        return Err(file.malformed(vector, "from names no place of an entry"));
                    }
                }
            }
            (_, None) => return Err(file.malformed(vector, "from is neither a place nor null")),
        };

        let moved = match named("to") {
            Some(to) => targets.iter().find(|place| place_name(place) == to),
            None => targets.first(),
        };
        let answer = match moved {
            Some(place) => ObjectBuilder::new().str("to", place_name(place)),
            None => ObjectBuilder::new().bool("error", true),
        };
        answers.push((vector.name().clone(), answer.object()));
    }

    Ok(answers)
}

// `machine/replica.json`: the same question of the replica machine, whose `deleted` is a replica out of the store.
pub fn replica_moves(file: &CorpusFile) -> Result<Vec<(EntryName, Json)>, CorpusError> {
    let mut answers = Vec::new();

    for vector in file.vectors()? {
        let input = vector.input();
        let named = |member: &str| input.get(member).and_then(Json::as_str);
        let life_name = |life: &ReplicaLife| match life {
            ReplicaLife::Kept(state) => state.name(),
            ReplicaLife::Deleted => "deleted",
        };

        let event =
            ReplicaEvent::ALL.into_iter().find(|event| named("event") == Some(event.name()));
        let Some(event) = event else {
            return Err(file.malformed(vector, "event names no replica event"));
        };
        let targets = match (input.get("from"), named("from")) {
            (Some(Json::Null), _) => ReplicaStateName::targets(None, event),
            (_, Some("deleted")) => &[],
            (_, Some(from)) => {
                let state = ReplicaStateName::ALL.into_iter().find(|state| state.name() == from);
                let Some(state) = state else {
                    return Err(file.malformed(vector, "from names no life of a replica"));
                };
                ReplicaStateName::targets(Some(state), event)
            }
            (_, None) => return Err(file.malformed(vector, "from is neither a life nor null")),
        };

        let moved = match named("to") {
            Some(to) => targets.iter().find(|life| life_name(life) == to),
            None => targets.first(),
        };
        let answer = match moved {
            Some(life) => ObjectBuilder::new().str("to", life_name(life)),
            None => ObjectBuilder::new().bool("error", true),
        };
        answers.push((vector.name().clone(), answer.object()));
    }

    Ok(answers)
}
