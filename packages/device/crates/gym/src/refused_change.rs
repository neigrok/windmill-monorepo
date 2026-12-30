use std::collections::BTreeMap;

use device_kit::refusals::{Refusal, Refusals};
use product_gym::ids::MovementId;
use product_gym::values::{HeldLoad, Name, Reps};
use sync_core::json::Json;
use sync_replica::model::notice::ReadNotice;
use sync_replica::model::references::RecordName;

use crate::catalogue::Catalogue;
use crate::not_taken::workouts::NotTakenWorkouts;
use crate::records::GymScope;
use crate::workout::discards::Discards;

// Why the account did not take a change, as far as a person is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhyRefused {
    ChangedElsewhere,
    Gone,
    ThereAlready,
    // As many of them as there may be are there.
    Full { cap: u64 },
    WeighInAhead,
    WorkoutFinished,
    WorkoutOpen,
    // It crosses another workout.
    WorkoutOverlap,
    WorkoutChanged,
    WorkoutUndated,
    MovementGone,
    MovementLogged,
    ProposalSettled,
    ProposalOutdated,
    // A fault of ours, for which a person can only try again.
    Other,
}

impl WhyRefused {
    fn new(refusal: &Refusal) -> WhyRefused {
        let subject = refusal.subject().map(RecordName::type_name);

        match refusal.code() {
            "stale" => WhyRefused::ChangedElsewhere,
            "unknown-record" | "record-dead" | "parent-dead" => WhyRefused::Gone,
            "id-taken" | "id-spent" => WhyRefused::ThereAlready,
            "cap" => {
                let cap = refusal.detail().and_then(|detail| detail.get("cap"));
                let cap = cap.and_then(Json::as_number).and_then(|cap| cap.safe_count());
                cap.map_or(WhyRefused::Other, |cap| WhyRefused::Full { cap })
            }
            "bad-instant" if subject == Some(GymScope::WEIGH_IN) => WhyRefused::WeighInAhead,
            "bad-instant" => WhyRefused::WorkoutUndated,
            "session-finished" => WhyRefused::WorkoutFinished,
            "session-open" => WhyRefused::WorkoutOpen,
            "session-overlap" => WhyRefused::WorkoutOverlap,
            "payload-conflict" => WhyRefused::WorkoutChanged,
            "unknown-exercise" => WhyRefused::MovementGone,
            "plan-logged" => WhyRefused::MovementLogged,
            "proposal-settled" => WhyRefused::ProposalSettled,
            "proposal-superseded" => WhyRefused::ProposalOutdated,
            _ => WhyRefused::Other,
        }
    }
}

// A set that no workout has, as it was lifted.
#[derive(Clone, Debug, PartialEq)]
pub struct RefusedSet {
    // None of a movement that is no longer known.
    movement: Option<Name>,
    load: HeldLoad,
    reps: Reps,
}

impl RefusedSet {
    // As it was written last. None of a refusal about anything else, or about a part of a set.
    fn new(refusal: &Refusal, catalogue: &Catalogue) -> Option<RefusedSet> {
        let set = refusal.subject().filter(|name| name.type_name() == GymScope::SET)?;
        let written = refusal.records().iter().map(|record| record.written());
        let written = written.filter(|written| written.name() == set);
        let values: BTreeMap<_, _> = written.flat_map(|written| written.registers()).collect();
        let number = |field: &str| values.get(field)?.value().as_number();

        let movement = MovementId::new(values.get("exerciseId")?.value().as_str()?).ok()?;
        let movement = catalogue.find(&movement);
        Some(RefusedSet {
            movement: movement.map(|movement| movement.name().clone()),
            load: HeldLoad::new(number("weightKg")?.get()).ok()?,
            reps: Reps::new(number("reps")?.safe_integer()?).ok()?,
        })
    }

    pub fn movement(&self) -> Option<&Name> {
        self.movement.as_ref()
    }

    pub fn load(&self) -> HeldLoad {
        self.load
    }

    pub fn reps(&self) -> Reps {
        self.reps
    }
}

// A change to the gym that the account did not take, told in one line until a person closes it.
#[derive(Clone, Debug, PartialEq)]
pub struct RefusedChange {
    read: ReadNotice,
    why: WhyRefused,
    set: Option<RefusedSet>,
}

impl RefusedChange {
    // The newest that has something to tell. Those before it are told once it is let go of, and what stands among the workouts that were not taken is told there.
    pub fn newest(
        refusals: &Refusals,
        discards: &Discards,
        not_taken: &NotTakenWorkouts,
        catalogue: &Catalogue,
    ) -> Option<RefusedChange> {
        let mut newest_first = refusals.all().iter().rev();
        let refusal = newest_first.find(|refusal| {
            !not_taken.tell(refusal.as_read()) && !RefusedChange::is_answered(refusal, discards)
        })?;

        Some(RefusedChange {
            read: refusal.as_read().clone(),
            why: WhyRefused::new(refusal),
            set: RefusedSet::new(refusal, catalogue),
        })
    }

    // Whether what was asked for has come about by itself: a workout that was finished here only to be discarded was discarded on another phone before.
    fn is_answered(refusal: &Refusal, discards: &Discards) -> bool {
        let workout = refusal.subject().filter(|name| name.type_name() == GymScope::WORKOUT);
        let workout = workout.and_then(|name| name.id().text());

        WhyRefused::new(refusal) == WhyRefused::Gone
            && workout.is_some_and(|workout| discards.contains(&workout))
    }

    pub fn as_read(&self) -> &ReadNotice {
        &self.read
    }

    pub fn why(&self) -> WhyRefused {
        self.why
    }

    pub fn set(&self) -> Option<&RefusedSet> {
        self.set.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use sync_core::declarations::registry::Registry;
    use sync_core::id::ReplicaId;
    use sync_replica::model::notice::Notice;
    use sync_replica::store::key::Handle;

    use super::*;
    use crate::catalogue::FormerNames;
    use crate::seeds::SeedList;

    fn refusals(notices: &[Value]) -> Refusals {
        let registry = include_str!("../../../../api-contract/gym/sync/gym.registry.json");
        let registry = Registry::load(&Json::parse(registry.as_bytes()).unwrap()).unwrap();
        let handle = Handle::new(&ReplicaId::new("rp_00000000000000000000000000000001").unwrap());
        let notices = notices.iter().enumerate().map(|(place, notice)| {
            let notice = Json::parse(notice.to_string().as_bytes()).unwrap();
            Notice::new(handle.clone(), place as u64, &registry, &notice).unwrap()
        });

        Refusals::new(&notices.collect::<Vec<Notice>>())
    }

    fn notice(id: &str, code: &str, content: Value) -> Value {
        json!({ "id": id, "scope": "self/gym", "code": code, "content": content, "at": 1000 })
    }

    fn catalogue() -> Catalogue {
        let seeds = SeedList::seeds();
        Catalogue::new(&seeds, vec![], vec![], &FormerNames::new(None))
    }

    fn told(notices: &[Value]) -> Option<RefusedChange> {
        let discards = Discards::default();
        let not_taken = NotTakenWorkouts::default();

        RefusedChange::newest(&refusals(notices), &discards, &not_taken, &catalogue())
    }

    #[test]
    fn each_word_of_the_service_has_its_reason() {
        let written = |type_name: &str, id: &str| json!({ "d": [{ "t": type_name, "id": id, "life": ["dead", "1000:0:r_aaaaaaaaaaaa"] }] });
        let codes = [
            "stale",
            "record-dead",
            "parent-dead",
            "id-spent",
            "cap",
            "bad-instant",
            "session-finished",
            "session-open",
            "session-overlap",
            "payload-conflict",
            "unknown-exercise",
            "plan-logged",
            "proposal-settled",
            "proposal-superseded",
            "invalid",
        ];

        let whys = codes.map(|code| {
            let mut notice = notice("notice:g1/0", code, written("routine", "big-day"));
            notice["detail"] = json!({ "type": "routine", "cap": 100 });
            told(&[notice]).unwrap().why()
        });

        assert_eq!(
            whys,
            [
                WhyRefused::ChangedElsewhere,
                WhyRefused::Gone,
                WhyRefused::Gone,
                WhyRefused::ThereAlready,
                WhyRefused::Full { cap: 100 },
                WhyRefused::WorkoutUndated,
                WhyRefused::WorkoutFinished,
                WhyRefused::WorkoutOpen,
                WhyRefused::WorkoutOverlap,
                WhyRefused::WorkoutChanged,
                WhyRefused::MovementGone,
                WhyRefused::MovementLogged,
                WhyRefused::ProposalSettled,
                WhyRefused::ProposalOutdated,
                WhyRefused::Other,
            ]
        );
        let weigh_in = notice(
            "notice:g1/0",
            "bad-instant",
            written("weighin", "2026-01-01"),
        );
        assert_eq!(told(&[weigh_in]).unwrap().why(), WhyRefused::WeighInAhead);
    }

    // The set was put right before the answer came, and what hangs on a refusal is a part of it.
    #[test]
    fn a_set_is_told_as_it_was_written_last_and_the_newest_refusal_first() {
        let stamp = "1000:0:r_aaaaaaaaaaaa";
        let logged = json!({ "t": "set", "id": "set-1", "born": stamp, "life": ["alive", stamp], "f": {
            "sessionId": ["workout", stamp], "exerciseId": ["back-squat", stamp], "weightKg": [100, stamp],
            "reps": [5, stamp], "note": ["", stamp], "completedAt": [1000, stamp],
        } });
        let fixed = json!({ "t": "set", "id": "set-1", "f": { "weightKg": [102.5, stamp] } });
        let routine = json!({ "t": "routine", "id": "big-day", "life": ["dead", stamp] });
        let finish =
            json!({ "name": "gym.finish", "args": { "sessionId": "workout", "finishedAt": 2000 } });
        let content = json!({ "cmd": finish, "d": [logged], "dependents": [{ "d": [fixed] }] });

        let refused = told(&[
            notice("notice:g1/0", "stale", json!({ "d": [routine] })),
            notice("notice:g2/0", "session-finished", content),
        ]);

        let refused = refused.unwrap();
        let set = refused.set().unwrap();
        assert_eq!(refused.as_read(), &ReadNotice::new("notice:g2/0", 1));
        assert_eq!(set.movement().unwrap().as_str(), "Back Squat");
        assert_eq!((set.load().kg(), set.reps().count()), (102.5, 5));
    }
}
