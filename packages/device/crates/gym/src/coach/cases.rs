use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use device_coach::told::SeatKind;
use product_gym::addresses::AppOrigin;
use product_gym::ids::RoutineProposalId;
use product_gym::movement::Seeds;
use product_gym::time::EpochMillis;
use sync_core::declarations::registry::Registry;
use sync_core::digest::RowHash;
use sync_core::id::{RecordId, ReplicaId};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::order_key::OrderKey;
use sync_replica::gestures::gesture::{Gesture, SaidChange, SaidId};
use sync_replica::model::confirmed_row::ConfirmedRow;
use sync_replica::model::references::RecordName;
use sync_replica::queue::value::Queue;
use sync_replica::store::key::{Handle, RowSet};
use sync_replica::views::view::{View, ViewKind, ViewPart, ViewSource};

use crate::coach::ability::GymAbility;
use crate::coach::answer::CoachAnswer;
use crate::coach::profile::GymCoach;
use crate::coach::refusal::{CoachRefusal, Unanswered};
use crate::coach::standing_gym::StandingGym;
use crate::records::{GymScope, GymView, HeldGym};
use crate::seeds::SeedList;

// One call of the abilities' cases, and the gym it is made in.
struct AbilityCase<'c> {
    registry: &'c Registry,
    seeds: &'c Seeds,
    case: &'c Json,
}

impl<'c> AbilityCase<'c> {
    fn folder() -> PathBuf {
        PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../api-contract/gym/abilities-3"
        ))
    }

    fn registry() -> Registry {
        let registry = include_str!("../../../../../api-contract/gym/sync/gym.registry.json");
        Registry::load(&Json::parse(registry.as_bytes()).unwrap()).unwrap()
    }

    fn text(json: &'c Json, member: &str) -> &'c str {
        json.get(member).and_then(Json::as_str).unwrap()
    }

    fn records(&self) -> &'c [Json] {
        self.case.get("given").and_then(|given| given.get("records")?.as_array()).unwrap()
    }

    fn gym(&self) -> StandingGym<'c> {
        let scope = GymScope::new().unwrap().scope().clone();
        let row_set = RowSet::new(
            Handle::new(&ReplicaId::new(&format!("rp_{}", "0".repeat(32))).unwrap()),
            scope.clone(),
            1,
        );
        let rows = self.records().iter();
        let rows = rows.map(|row| ConfirmedRow::new(row_set.clone(), self.registry, row).unwrap());
        let source = ViewSource::new(scope, ViewPart::Whole, rows.collect());
        let queue = Queue::new(Vec::new());
        let view = View::new(self.registry, ViewKind::Drawn, &source, &queue);

        let proposals = self.records().iter();
        let proposals = proposals.filter(|row| Self::text(row, "t") == GymScope::ROUTINE_PROPOSAL);
        let received = proposals.map(|row| {
            let id = RoutineProposalId::new(Self::text(row, "id")).unwrap();
            let at = row.get("rc").and_then(|at| at.as_number()?.safe_count()).unwrap();
            (id, EpochMillis::new(at))
        });
        let received: BTreeMap<RoutineProposalId, EpochMillis> = received.collect();

        let now = self.case.get("now").and_then(|now| now.as_number()?.safe_count()).unwrap();
        let gym = HeldGym::new(GymView::new(Arc::new(view)), None);
        StandingGym::new(gym, received, self.seeds, EpochMillis::new(now))
    }

    fn app(&self) -> AppOrigin {
        let given = self.case.get("given").and_then(|given| given.get("appBaseUrl")?.as_str());
        AppOrigin::new(given.unwrap_or("https://example.test"))
    }

    fn answer(&self, ability: GymAbility) -> Result<CoachAnswer, Unanswered> {
        let input = self.case.get("call").unwrap().get("input").unwrap();
        ability.answer(input, &self.gym(), &self.app())
    }

    fn gesture(&self, answer: CoachAnswer) -> Option<Gesture<SaidChange>> {
        let draft = answer.into_write()?.into_draft();
        Some(draft.gesture(self.registry, GymScope::new().unwrap().scope()).unwrap())
    }

    // What an answer writes, in the form of the cases. A place is settled below the record it names, as the store does.
    fn written(&self, answer: CoachAnswer) -> Json {
        let gesture = self.gesture(answer);
        let changes = gesture.iter().flat_map(|gesture| gesture.changes()).map(|change| {
            let SaidId::Given(id) = change.id() else {
                panic!("a call's record goes by the id the turn gave it");
            };
            let below = change.anchor().map(|anchor| {
                let below = anchor.below().map(|below| self.place(below));
                OrderKey::after(below.as_ref())
            });

            let name = RecordName::new(change.type_decl().name(), id.clone());
            let settled = change.settled(name, below);
            let fields = settled.fields().iter();
            let fields = fields.fold(ObjectBuilder::new(), |fields, (field, value)| {
                fields.json(field, value.clone())
            });
            ObjectBuilder::new()
                .str("t", change.type_decl().name())
                .json("id", id.to_json())
                .str("life", "alive")
                .json("f", fields.object())
                .object()
        });

        Json::Array(changes.collect())
    }

    fn place(&self, id: &RecordId) -> OrderKey {
        let mut rows = self.records().iter();
        let row = rows.find(|row| row.get("id") == Some(&id.to_json())).unwrap();
        let place = row.get("f").and_then(|fields| fields.get("ord")?.as_array()).unwrap();
        OrderKey::new(place[0].as_str().unwrap()).unwrap()
    }
}

#[test]
fn every_ability_answers_its_cases_to_the_byte_and_writes_what_they_write() {
    let registry = AbilityCase::registry();
    let seeds = SeedList::seeds();
    let coach = GymCoach::new().unwrap();

    let mut counts = Vec::new();
    for ability in GymAbility::all() {
        let path = AbilityCase::folder().join(format!("{}.json", ability.name()));
        let cases = Json::parse(&fs::read(path).unwrap()).unwrap();
        let cases = cases.as_array().unwrap();
        counts.push((ability.name(), cases.len()));

        for case in cases {
            let name = format!("{}: {}", ability.name(), AbilityCase::text(case, "case"));
            let case = AbilityCase {
                registry: &registry,
                seeds: &seeds,
                case,
            };
            let input = case.case.get("call").unwrap().get("input").unwrap();
            let admitted = coach.admit(SeatKind::Bound, ability.name(), input);
            assert_eq!(admitted, Ok(ability), "{name}");

            let expected = case.case.get("expect").unwrap();
            let answer = match case.answer(ability) {
                Ok(answer) => answer,
                Err(Unanswered::Refused(refusal)) => {
                    let refused = expected.get("refused").and_then(Json::as_str);
                    assert_eq!(Some(refusal.outcome().name()), refused, "{name}");
                    continue;
                }
                Err(Unanswered::Unreadable(record)) => panic!("{name}: {record}"),
            };

            let result = answer.result().unwrap();
            let expected_result = expected.get("result").map(Canonical::new);
            assert_eq!(
                Some(result.as_str()),
                expected_result.as_ref().map(Canonical::as_str),
                "{name}"
            );
            let sha256 = RowHash::new(&result).bytes().map(|byte| format!("{byte:02x}")).concat();
            assert_eq!(sha256, AbilityCase::text(expected, "sha256"), "{name}");

            let writes = expected.get("writes").map(Canonical::new).unwrap();
            assert_eq!(Canonical::new(&case.written(answer)), writes, "{name}");
        }
    }

    assert_eq!(
        counts,
        [
            ("list_routines", 5),
            ("list_exercises", 2),
            ("list_sessions", 10),
            ("get_session", 3),
            ("get_sessions", 5),
            ("last_time", 4),
            ("get_last_times", 5),
            ("get_stats", 3),
            ("list_notes", 3),
            ("list_bodyweight", 3),
            ("create_routine", 18),
            ("create_exercise", 5),
            ("save_note", 5),
            ("propose_routine_change", 16),
            ("propose_routine_removal", 3),
            ("propose_workout_change", 20),
        ]
    );
}

#[test]
fn every_other_file_of_the_cases_is_left_out_by_name_and_its_ability_is_refused() {
    // The account makes and ends a link, so these two wait for Coach to reach it.
    let of_the_account = ["revoke_share", "share_session"];
    // The catalog withholds these from Coach: a person logs, ends and renames by hand.
    let withheld = [
        "finish_session",
        "import_session",
        "log_set",
        "log_sets",
        "start_session",
        "update_exercise",
    ];

    let run: BTreeSet<String> = GymAbility::all().map(|ability| ability.name().to_owned()).into();
    let files = fs::read_dir(AbilityCase::folder()).unwrap().map(|entry| entry.unwrap().path());
    let files = files.filter(|path| path.extension().is_some_and(|kind| kind == "json"));
    let files = files.map(|path| path.file_stem().unwrap().to_str().unwrap().to_owned());
    let left_out: Vec<String> =
        files.collect::<BTreeSet<String>>().difference(&run).cloned().collect();

    let mut named = [&of_the_account[..], &withheld[..]].concat();
    named.sort_unstable();
    assert_eq!(left_out, named);
}

#[test]
fn a_proposal_holds_what_it_was_made_over_until_the_account_takes_it() {
    let registry = AbilityCase::registry();
    let seeds = SeedList::seeds();
    let guarded = |ability: GymAbility| {
        let path = AbilityCase::folder().join(format!("{}.json", ability.name()));
        let cases = Json::parse(&fs::read(path).unwrap()).unwrap();
        let case = AbilityCase {
            registry: &registry,
            seeds: &seeds,
            case: &cases.as_array().unwrap()[0],
        };

        let gesture = case.gesture(case.answer(ability).unwrap()).unwrap();
        let guarded = gesture.guarded().iter();
        let guarded = guarded.map(|(name, field)| {
            format!("{} {} {field}", name.type_name(), name.id().text().unwrap())
        });
        guarded.collect::<Vec<String>>()
    };

    let routine = [
        "routine rtAAAAAAAAAAAAA1 entries",
        "routine rtAAAAAAAAAAAAA1 name",
    ];
    assert_eq!(guarded(GymAbility::ProposeRoutineChange), routine);
    assert_eq!(guarded(GymAbility::ProposeRoutineRemoval), routine);
    assert_eq!(
        guarded(GymAbility::ProposeWorkoutChange),
        ["session sesOOOOOOOOOOOO1 plan"]
    );
}

#[test]
fn a_routine_that_the_person_changed_since_is_told_as_the_call_made_it() {
    let registry = AbilityCase::registry();
    let seeds = SeedList::seeds();
    let case = r#"{
        "now": 1000,
        "given": {"records": [
            {"t": "routine", "id": "routine-1", "seq": 1, "born": "1000:0:r_aaaaaaaaaaaa", "rc": 1000, "ru": 1000,
             "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
             "f": {"name": ["Other day", "1000:0:r_aaaaaaaaaaaa"], "position": [0, "1000:0:r_aaaaaaaaaaaa"],
                   "entries": [[{"exerciseId": "deadlift"}], "1000:0:r_aaaaaaaaaaaa"], "revision": [2, "1000:0:r_aaaaaaaaaaaa"]}},
            {"t": "routineCreation", "id": "routine-1", "seq": 1, "rc": 1000, "ru": 1000,
             "f": {"snapshot": [{"id": "routine-1", "name": "Big day"}, "1000:0:r_aaaaaaaaaaaa"]}}
        ]},
        "call": {"input": {"id": "routine-1", "name": "Big day", "position": 0, "entries": [{"exerciseId": "back-squat"}]}}
    }"#;
    let case = AbilityCase {
        registry: &registry,
        seeds: &seeds,
        case: &Json::parse(case.as_bytes()).unwrap(),
    };

    let answer = case.answer(GymAbility::CreateRoutine).unwrap();
    assert_eq!(
        answer.result().unwrap().as_str(),
        r#"{"id":"routine-1","name":"Big day"}"#
    );
    assert!(answer.into_write().is_none());
}

#[test]
fn a_page_that_starts_at_an_id_alone_and_a_day_that_is_none_are_refused() {
    let registry = AbilityCase::registry();
    let seeds = SeedList::seeds();
    let refused = |ability: GymAbility, input: &str| {
        let case = format!(r#"{{"now":1000,"given":{{"records":[]}},"call":{{"input":{input}}}}}"#);
        let case = AbilityCase {
            registry: &registry,
            seeds: &seeds,
            case: &Json::parse(case.as_bytes()).unwrap(),
        };
        case.answer(ability).unwrap_err()
    };

    assert_eq!(
        [
            refused(GymAbility::ListSessions, r#"{"beforeId":"workout-1"}"#),
            refused(GymAbility::ListBodyweight, r#"{"from":"2026-02-30"}"#),
        ],
        [
            Unanswered::Refused(CoachRefusal::InvalidArguments),
            Unanswered::Refused(CoachRefusal::Refused),
        ]
    );
}
