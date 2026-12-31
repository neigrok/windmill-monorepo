use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::slice;

use device_coach::told::SeatKind;
use device_kit::service_call::{CallFault, ServiceAnswer};
use product_gym::addresses::AppOrigin;
use product_gym::ids::RoutineProposalId;
use product_gym::movement::Seeds;
use product_gym::share::{ShareToken, WorkoutShare};
use product_gym::time::EpochMillis;
use sync_core::declarations::registry::Registry;
use sync_core::digest::RowHash;
use sync_core::id::RecordId;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, ObjectBuilder};
use sync_core::order_key::OrderKey;
use sync_replica::gestures::gesture::{ChangeKind, Gesture, SaidChange, SaidId};
use sync_replica::model::references::RecordName;

use crate::cases::Case;
use crate::coach::ability::GymAbility;
use crate::coach::answer::CoachAnswer;
use crate::coach::link_call::LinkCall;
use crate::coach::profile::GymCoach;
use crate::coach::refusal::Unanswered;
use crate::coach::standing_gym::StandingGym;
use crate::errors::Unreadable;
use crate::records::{GymScope, HeldGym};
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
        let view = Case::view(self.registry, self.records());

        let proposals = self.records().iter();
        let proposals = proposals.filter(|row| Self::text(row, "t") == GymScope::ROUTINE_PROPOSAL);
        let received = proposals.map(|row| {
            let id = RoutineProposalId::new(Self::text(row, "id")).unwrap();
            let at = row.get("rc").and_then(|at| at.as_number()?.safe_count()).unwrap();
            (id, EpochMillis::new(at))
        });
        let received: BTreeMap<RoutineProposalId, EpochMillis> = received.collect();

        let now = self.case.get("now").and_then(|now| now.as_number()?.safe_count()).unwrap();
        let gym = HeldGym::new(view, None);
        StandingGym::new(gym, received, self.seeds, EpochMillis::new(now))
    }

    fn app(&self) -> AppOrigin {
        let given = self.case.get("given").and_then(|given| given.get("appBaseUrl")?.as_str());
        AppOrigin::new(given.unwrap_or("https://example.test"))
    }

    // What the service answers by the workouts of the case, where each link is made as the case is played.
    fn served(&self, link: &LinkCall) -> Result<Json, CallFault> {
        let (LinkCall::Make(workout) | LinkCall::End(workout)) = link;
        let is_held = self.records().iter().any(|row| {
            Self::text(row, "t") == GymScope::WORKOUT && Self::text(row, "id") == workout.as_str()
        });
        if !is_held {
            return link.heard(ServiceAnswer::new(Some((
                404,
                br#"{"code":"unknown-record"}"#,
            ))));
        }

        let now = self.case.get("now").and_then(|now| now.as_number()?.safe_count()).unwrap();
        let token = ShareToken::new("s1");
        let share = WorkoutShare::minted(workout.clone(), token, EpochMillis::new(now));
        let made = ObjectBuilder::new()
            .str("token", share.token().as_str())
            .str("url", &self.app().share_url(share.token()))
            .count("expiresAt", share.expires_at().millis());
        let (status, body) = match link {
            LinkCall::Make(_) => (200, Canonical::new(&made.object()).into_string()),
            LinkCall::End(_) => (204, String::new()),
        };
        link.heard(ServiceAnswer::new(Some((status, body.as_bytes()))))
    }

    fn answer(&self, ability: GymAbility) -> Result<CoachAnswer, Unanswered> {
        let input = self.case.get("call").unwrap().get("input").unwrap();
        ability.answer(input, &self.gym(), &self.app())
    }

    fn gesture(&self, answer: CoachAnswer) -> Option<Gesture<SaidChange>> {
        let draft = answer.into_write()?;
        Some(draft.gesture(self.registry, GymScope::new().unwrap().scope()).unwrap())
    }

    // What an answer writes, in the form of the cases. A place is settled below the record it names, as the store does.
    fn written(&self, answer: CoachAnswer) -> Json {
        let gesture = self.gesture(answer);
        let changes = gesture.iter().flat_map(|gesture| gesture.changes()).map(|change| {
            let SaidId::Given(id) = change.id() else {
                panic!("a call's record goes by the id the turn gave it");
            };
            let life = match change.kind() {
                ChangeKind::Remove | ChangeKind::Put { present: false } => "dead",
                ChangeKind::Create
                | ChangeKind::Update
                | ChangeKind::Move
                | ChangeKind::Revive
                | ChangeKind::Put { present: true }
                | ChangeKind::Write => "alive",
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
                .str("life", life)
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
                Err(Unanswered::AsksService(link)) => match case.served(&link) {
                    Ok(told) => CoachAnswer::new(told),
                    Err(fault) => {
                        let refused = expected.get("refused").and_then(Json::as_str);
                        assert_eq!(fault, CallFault::Refused, "{name}");
                        assert_eq!(refused, Some("refused"), "{name}");
                        continue;
                    }
                },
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
            ("edit_note", 9),
            ("delete_note", 3),
            ("propose_routine_change", 20),
            ("propose_routine_removal", 3),
            ("propose_workout_change", 21),
            ("share_session", 3),
            ("revoke_share", 2),
        ]
    );
}

#[test]
fn every_other_file_of_the_cases_is_left_out_by_name_and_its_ability_is_refused() {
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

    assert_eq!(left_out, withheld);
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

// A call over records written by hand, and what the model reads of it: the result, or the refusal's name.
struct Told {
    registry: Registry,
    seeds: Seeds,
}

impl Told {
    fn new() -> Told {
        Told {
            registry: AbilityCase::registry(),
            seeds: SeedList::seeds(),
        }
    }

    // `at` is when the account took it in, and the stamp of each of its fields.
    fn row(type_name: &str, id: &str, at: u64, fields: &str) -> Json {
        let stamp = format!("{at}:0:r_aaaaaaaaaaaa");
        let fields = Json::parse(fields.as_bytes()).unwrap();
        let fields = fields.as_object().unwrap().members().iter();
        let fields = fields.fold(ObjectBuilder::new(), |fields, (name, value)| {
            let stamped = [value.clone(), Json::String(stamp.as_str().into())];
            fields.json(name, Json::Array(stamped.into()))
        });

        let row = ObjectBuilder::new()
            .str("t", type_name)
            .str("id", id)
            .count("seq", at)
            .count("rc", at)
            .count("ru", at)
            .json("f", fields.object());
        if type_name == GymScope::ROUTINE_CREATION {
            return row.object();
        }
        let life = ["alive", stamp.as_str()].map(|part| Json::String(part.into()));
        let row = row.json("life", Json::Array(life.into()));
        // The day itself names a weigh-in, so it is never born.
        match type_name == GymScope::WEIGH_IN {
            true => row.object(),
            false => row.str("born", &stamp).object(),
        }
    }

    fn told(&self, records: &[Json], ability: GymAbility, input: &str) -> String {
        let given = ObjectBuilder::new().json("records", Json::Array(records.into()));
        let call = ObjectBuilder::new().json("input", Json::parse(input.as_bytes()).unwrap());
        let case = ObjectBuilder::new()
            .count("now", 100_000_000)
            .json("given", given.object())
            .json("call", call.object())
            .object();
        let case = AbilityCase {
            registry: &self.registry,
            seeds: &self.seeds,
            case: &case,
        };

        match case.answer(ability) {
            Ok(answer) => answer.result().unwrap().as_str().to_owned(),
            Err(Unanswered::Refused(refusal)) => refusal.outcome().name().to_owned(),
            Err(Unanswered::AsksService(link)) => {
                unreachable!("no call here asks for a link: {link:?}")
            }
            Err(Unanswered::Unreadable(unreadable)) => unreadable.to_string(),
        }
    }
}

#[test]
fn a_routine_is_told_as_the_call_made_it_and_refused_where_the_call_asks_another_under_its_id() {
    let told = Told::new();
    let made =
        r#"{"name":"Big day","position":1,"entries":[{"exerciseId":"back-squat"}],"revision":1}"#;
    let made = Told::row(GymScope::ROUTINE, "routine-1", 1000, made);
    let ask = |position: u32, movement: &str| {
        let ask = format!(
            r#"{{"id":"routine-1","name":"Big day","position":{position},"entries":[{{"exerciseId":"{movement}"}}]}}"#
        );
        told.told(slice::from_ref(&made), GymAbility::CreateRoutine, &ask)
    };

    let answer = r#"{"entries":[{"exerciseId":"back-squat","position":1}],"id":"routine-1","name":"Big day","position":1,"revision":1}"#;
    assert_eq!(ask(1, "back-squat"), answer);
    assert_eq!(ask(2, "back-squat"), "refused");
    assert_eq!(ask(1, "front-squat"), "refused");

    let snapshot = r#"{"snapshot":{"id":"routine-1","name":"Small day"}}"#;
    let creation = Told::row(GymScope::ROUTINE_CREATION, "routine-1", 1000, snapshot);
    let ask = r#"{"id":"routine-1","name":"Small day","position":0,"entries":[{"exerciseId":"front-squat"}]}"#;
    assert_eq!(
        told.told(&[made, creation], GymAbility::CreateRoutine, ask),
        r#"{"id":"routine-1","name":"Small day"}"#
    );
}

#[test]
fn a_malformed_id_is_refused_as_one_nobody_knows_and_only_after_every_bound_is_read() {
    let told = Told::new();
    let lines = |movement: &str, rest: u32| {
        format!(r#"[{{"exerciseId":"{movement}","restSeconds":{rest}}}]"#)
    };

    let create = |movement: &str, rest: u32| {
        let lines = lines(movement, rest);
        let ask =
            format!(r#"{{"id":"routine-1","name":"Big day","position":0,"entries":{lines}}}"#);
        told.told(&[], GymAbility::CreateRoutine, &ask)
    };
    assert_eq!(create("back squat", 60), "refused");
    assert_eq!(create("no-such-lift", 60), "refused");
    assert_eq!(create("back squat", 5), "invalid-arguments");

    let long = "a".repeat(401);
    let change = |ability: GymAbility, target: &str, movement: &str, summary: &str, rest: u32| {
        let lines = lines(movement, rest);
        let ask = format!(
            r#"{{"id":"proposal-1","{target}":"no id","name":null,"summary":"{summary}","entries":{lines},"removes":[]}}"#
        );
        told.told(&[], ability, &ask)
    };
    for (ability, target) in [
        (GymAbility::ProposeRoutineChange, "routineId"),
        (GymAbility::ProposeWorkoutChange, "sessionId"),
    ] {
        assert_eq!(
            change(ability, target, "back-squat", "Rest longer", 60),
            "refused"
        );
        assert_eq!(
            change(ability, target, "back squat", "Rest longer", 60),
            "refused"
        );
        assert_eq!(
            change(ability, target, "back squat", "Rest longer", 5),
            "invalid-arguments"
        );
        assert_eq!(
            change(ability, target, "back squat", &long, 60),
            "invalid-arguments"
        );
    }
}

#[test]
fn a_change_that_does_not_say_what_it_removes_is_refused_before_anything_is_looked_up() {
    let told = Told::new();
    let changed = |ability: GymAbility, target: &str, removes: &str| {
        let ask = format!(
            r#"{{"id":"proposal-1","{target}":"no-such-plan","entries":[{{"exerciseId":"back-squat"}}]{removes}}}"#
        );
        told.told(&[], ability, &ask)
    };

    for (ability, target) in [
        (GymAbility::ProposeRoutineChange, "routineId"),
        (GymAbility::ProposeWorkoutChange, "sessionId"),
    ] {
        assert_eq!(changed(ability, target, ""), "invalid-arguments");
        assert_eq!(changed(ability, target, r#","removes":[]"#), "refused");
    }
}

#[test]
fn a_load_lands_to_the_cent_and_a_name_is_counted_in_letters_before_its_bytes() {
    let told = Told::new();
    let ask = |name: &str, kg: &str| {
        let ask = format!(
            r#"{{"id":"routine-1","name":"{name}","position":0,"entries":[{{"exerciseId":"back-squat","sets":[{{"reps":5,"weightKg":{kg}}}]}}]}}"#
        );
        told.told(&[], GymAbility::CreateRoutine, &ask)
    };

    assert_eq!(
        ask("Big day", "80.004"),
        r#"{"entries":[{"exerciseId":"back-squat","position":1,"sets":[{"reps":5,"weightKg":80}]}],"id":"routine-1","name":"Big day","position":0,"revision":1}"#
    );
    assert_eq!(ask(&"é".repeat(240), "80"), "refused");
    assert_eq!(ask(&"é".repeat(241), "80"), "invalid-arguments");
}

#[test]
fn the_newest_proposal_the_account_took_in_waits_on_a_routine_and_keeps_the_name_it_was_made_over()
{
    let told = Told::new();
    let routine =
        r#"{"name":"Other day","position":0,"entries":[{"exerciseId":"back-squat"}],"revision":2}"#;
    let routine = Told::row(GymScope::ROUTINE, "routine-1", 1000, routine);
    let proposal = |id: &str, at: u64| {
        let fields = r#"{"routineId":"routine-1","intent":"remove","proposedName":"","summary":"","changes":[],"door":"ask","connection":"","agent":"","state":"pending","baseName":"Big day","baseRevision":1,"changeCount":1}"#;
        Told::row(GymScope::ROUTINE_PROPOSAL, id, at, fields)
    };
    let records = [
        routine,
        proposal("proposal-1", 3000),
        proposal("proposal-2", 2000),
    ];

    let head = r#""changeCount":1,"id":"proposal-1","intent":"remove","routineId":"routine-1","source":{"door":"ask"},"state":"pending","summary":"""#;
    assert_eq!(
        told.told(&records, GymAbility::ListRoutines, "{}"),
        format!(
            r#"{{"routines":[{{"entries":[{{"exerciseId":"back-squat","position":1}}],"id":"routine-1","name":"Other day","pendingProposal":{{{head}}},"position":0,"revision":2}}]}}"#
        )
    );

    let ask = r#"{"id":"proposal-1","routineId":"routine-1"}"#;
    let again = told.told(&records, GymAbility::ProposeRoutineRemoval, ask);
    assert!(
        again.contains(r#""baseName":"Big day","baseRevision":1,"#),
        "{again}"
    );
    assert!(
        again.contains("Nothing has changed. Big day still reads"),
        "{again}"
    );
}

#[test]
fn a_page_of_the_log_counts_what_it_holds_and_a_blank_name_is_none() {
    let told = Told::new();
    let workout = |id: &str, at: u64, more: &str| {
        let fields = format!(
            r#"{{"startedAt":{at},"finishedAt":{},"closedBy":"finish"{more}}}"#,
            at + 1000
        );
        Told::row(GymScope::WORKOUT, id, at, &fields)
    };
    let log = [
        workout("workout-1", 10_000_000, r#","displayName":"Big day""#),
        workout("workout-2", 20_000_000, r#","displayName":"""#),
    ];

    assert_eq!(
        told.told(&log, GymAbility::ListSessions, r#"{"limit":1}"#),
        r#"{"read":{"sessions":1,"sets":0,"weeks":1},"sessions":[{"closedItself":false,"exercises":[],"finishedAt":20001000,"id":"workout-2","movements":[],"record":false,"setCount":0,"startedAt":20000000,"tonnageKg":0,"topE1rm":null,"workingSetCount":0}]}"#
    );
    assert_eq!(
        told.told(
            &log,
            GymAbility::ListSessions,
            r#"{"beforeId":"workout-2"}"#
        ),
        "invalid-arguments"
    );
}

#[test]
fn a_review_tells_what_the_plan_asked_for_without_its_rest() {
    let told = Told::new();
    let plan = r#""plan":{"routine":"Big day","entries":[{"exerciseId":"back-squat","restSeconds":180,"sets":[{"reps":5,"weightKg":80}]}]}"#;
    let workout = |id: &str, at: u64| {
        let fields = format!(
            r#"{{"startedAt":{at},"finishedAt":{},"closedBy":"finish","routineId":"routine-1",{plan}}}"#,
            at + 2000
        );
        Told::row(GymScope::WORKOUT, id, at, &fields)
    };
    let sets = |workout: &str, at: u64| {
        let fields = format!(
            r#"{{"sessionId":"{workout}","exerciseId":"back-squat","weightKg":80,"reps":5,"note":"","completedAt":{at}}}"#
        );
        [1, 2, 3, 4].map(|set| Told::row(GymScope::SET, &format!("{workout}-{set}"), at, &fields))
    };

    let mut log = vec![
        workout("workout-1", 10_000_000),
        workout("workout-2", 20_000_000),
    ];
    log.extend(sets("workout-1", 10_001_000));
    log.extend(sets("workout-2", 20_001_000));
    let review = told.told(
        &log,
        GymAbility::GetSession,
        r#"{"sessionId":"workout-2","review":true}"#,
    );
    let compared = r#"[{"before":{"reps":5,"sets":4,"weightKg":80},"exerciseId":"back-squat","now":{"reps":5,"sets":4,"weightKg":80},"planned":{"sets":[{"reps":5,"weightKg":80}]}}]"#;
    assert!(review.contains(compared), "{review}");
}

#[test]
fn days_are_taken_from_the_first_asked_for_to_the_last() {
    let told = Told::new();
    let kept = ["2026-01-01", "2026-01-02", "2026-01-03", "2026-01-04"].map(|day| {
        Told::row(
            GymScope::WEIGH_IN,
            day,
            1000,
            r#"{"kg":80,"recordedAt":1000}"#,
        )
    });

    let ask = r#"{"from":"2026-01-02","to":"2026-01-03"}"#;
    assert_eq!(
        told.told(&kept, GymAbility::ListBodyweight, ask),
        r#"{"entries":[{"dateLocal":"2026-01-02","weightKg":80},{"dateLocal":"2026-01-03","weightKg":80}]}"#
    );
}

#[test]
fn a_routine_with_no_line_is_no_day_of_the_program() {
    let routine = Told::row(
        GymScope::ROUTINE,
        "routine-1",
        1000,
        r#"{"name":"Big day","position":0,"entries":[]}"#,
    );

    assert_eq!(
        Told::new().told(&[routine], GymAbility::ListRoutines, "{}"),
        r#"{"routines":[]}"#
    );
}

#[test]
fn a_movement_that_is_gone_is_remembered_by_its_sets_in_the_order_of_their_numbers() {
    let told = Told::new();
    let set = |id: &str, at: u64, number: u64| {
        let fields = format!(
            r#"{{"sessionId":"workout-1","exerciseId":"movement-1","weightKg":80,"reps":5,"note":"","completedAt":{at}}}"#
        );
        let row = Told::row(GymScope::SET, id, at, &fields);
        let members = row.as_object().unwrap().members().iter();
        let row = members.fold(ObjectBuilder::new(), |row, (name, value)| {
            row.json(name, value.clone())
        });
        let serial = ObjectBuilder::new().count("setNumber", number);
        row.json("v", serial.object()).object()
    };
    let log = [
        Told::row(
            GymScope::WORKOUT,
            "workout-1",
            1000,
            r#"{"startedAt":10000000,"finishedAt":10005000,"closedBy":"finish"}"#,
        ),
        set("set-00001", 10_001_000, 2),
        set("set-00002", 10_002_000, 1),
    ];

    let last = told.told(&log, GymAbility::LastTime, r#"{"exerciseId":"movement-1"}"#);
    let last = Json::parse(last.as_bytes()).unwrap();
    let sets = last.get("sets").and_then(Json::as_array).unwrap().iter();
    let ids: Vec<&str> = sets.map(|set| AbilityCase::text(set, "id")).collect();
    assert_eq!(ids, ["set-00002", "set-00001"]);
}

#[test]
fn a_day_the_calendar_does_not_have_is_refused() {
    let refused = Told::new().told(&[], GymAbility::ListBodyweight, r#"{"from":"2026-02-30"}"#);

    assert_eq!(refused, "refused");
}

#[test]
fn a_plan_nobody_can_read_stops_the_change_to_it() {
    let workout = r#"{"startedAt":99000000,"plan":{"routine":"Big day","entries":[{"exerciseId":"back-squat","sets":[{"reps":0}]}]}}"#;
    let records = [Told::row(GymScope::WORKOUT, "workout-1", 1000, workout)];
    let ask = r#"{"id":"proposal-1","sessionId":"workout-1","entries":[{"exerciseId":"front-squat"}],"removes":["back-squat"]}"#;

    assert_eq!(
        Told::new().told(&records, GymAbility::ProposeWorkoutChange, ask),
        Unreadable::new(GymScope::WORKOUT, "plan").to_string()
    );
}
