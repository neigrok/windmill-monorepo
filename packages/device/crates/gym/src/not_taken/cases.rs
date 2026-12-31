use std::collections::BTreeMap;

use device_kit::refusals::Refusals;
use product_gym::ids::{MovementId, SetId, WorkoutId};
use product_gym::time::EpochMillis;
use product_gym::values::{HeldLoad, Reps};
use product_gym::workout::{ClosedBy, Finish, LoggedSet, NotedSet, Workout};
use serde_json::{Value, json};
use sync_core::declarations::registry::Registry;
use sync_core::id::ReplicaId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_replica::gestures::command::Command;
use sync_replica::model::intent::Cmd;
use sync_replica::model::notice::Notice;
use sync_replica::store::key::Handle;

use crate::cases::{Case, CaseFile};
use crate::catalogue::{Catalogue, FormerNames};
use crate::errors::Refused;
use crate::not_taken::fix::{FixedSet, WorkoutFix};
use crate::not_taken::resend::WorkoutResend;
use crate::not_taken::workouts::{GymBeside, NotTakenWorkouts, Remedy, WhyNotTaken};
use crate::records::GymScope;
use crate::refused_change::{RefusedChange, WhyRefused};
use crate::routines::Routines;
use crate::seeds::SeedList;
use crate::workout::discards::Discards;
use crate::workout::log::{HeldLog, StoredWorkout, WorkoutLog};
use crate::workout::sets::SetValues;

fn value(json: &Json) -> Value {
    serde_json::from_str(Canonical::new(json).as_str()).unwrap()
}

// The contract keeps a workout that was not taken in a row of the phone's, and this phone in what the account refused of it.
struct CopyCase<'f> {
    case: Case<'f>,
    log: HeldLog,
    is_whole: bool,
}

impl<'f> CopyCase<'f> {
    fn new(case: Case<'f>) -> CopyCase<'f> {
        CopyCase {
            log: case.held_log(),
            is_whole: case.is_first_pull_complete(),
            case,
        }
    }

    fn created(set: &Value) -> Value {
        let stamp = "1000:0:r_aaaaaaaaaaaa";
        let fields = [
            "sessionId",
            "exerciseId",
            "weightKg",
            "reps",
            "note",
            "completedAt",
        ];
        let written = fields.map(|field| (field.to_owned(), json!([set[field], stamp])));

        json!({
            "t": "set", "id": set["id"], "born": stamp, "life": ["alive", stamp],
            "f": Value::Object(written.into_iter().collect()),
        })
    }

    // A workout the log has lost its sets one by one, and any other its start or its import with all of them.
    fn refused_part(&self, id: &str, copy: &Value) -> Value {
        let session = &copy["session"];
        let sets = copy["sets"].as_array().unwrap();
        let created: Vec<Value> = sets.iter().map(CopyCase::created).collect();
        let is_logged = self.log.drawn().find(&WorkoutId::new(id).unwrap()).is_some();
        if is_logged {
            return json!({ "code": "session-finished", "content": { "d": created } });
        }

        let started_at = &session["startedAt"];
        let finished_at = &session["finishedAt"];
        let (name, args) = match finished_at.is_null() {
            true => {
                let args = json!({ "id": id, "startedAt": started_at, "joinOpenSession": false });
                ("gym.start", args)
            }
            false => {
                let args = json!({
                    "id": id, "startedAt": started_at, "finishedAt": finished_at, "sets": [],
                });
                ("gym.importSession", args)
            }
        };
        json!({
            "code": "session-open",
            "content": { "cmd": { "name": name, "args": args }, "d": [], "dependents": [{ "d": created }] },
        })
    }

    fn refusals(&self) -> Refusals {
        let copies = value(self.case.device_row("rack:adoption").unwrap());
        let copies = copies.as_object().unwrap().iter();
        let mut parts: Vec<Value> = copies.map(|(id, copy)| self.refused_part(id, copy)).collect();
        if let Some(notices) = self.case.asked().get("notices") {
            let notices = value(notices);
            let mut standing = notices.as_array().unwrap().clone();
            standing.retain(|notice| notice["dismissed"] != json!(true));
            parts.extend(standing);
        }

        refusals(&parts, self.case.registry())
    }

    fn not_taken(&self) -> NotTakenWorkouts {
        let beside = GymBeside {
            log: &self.log,
            routines: &self.case.routines("drawn"),
            catalogue: &self.case.catalogue("drawn").unwrap(),
            is_whole: self.is_whole,
        };

        NotTakenWorkouts::new(&self.refusals(), &Discards::default(), &beside)
    }

    fn id(&self) -> WorkoutId {
        WorkoutId::new(Case::text(self.case.asked(), "id").unwrap()).unwrap()
    }

    // As the form leaves it: what the case does not say of the workout stands as it was.
    fn fixed(&self) -> Result<Option<WhyNotTaken>, Refused> {
        let not_taken = self.not_taken();
        let not_taken = not_taken.find(&self.id()).unwrap();
        let asked = self.case.asked();
        let instant = |name: &str| {
            let at = asked.get(name)?.as_number()?.safe_count()?;
            Some(EpochMillis::new(at))
        };

        let sets = asked.get("sets").and_then(Json::as_array).unwrap_or_default();
        let sets = sets.iter().map(|set| {
            let number = |name: &str| set.get(name).unwrap().as_number().unwrap();
            let load = HeldLoad::new(number("weightKg").get()).unwrap();
            let reps = number("reps").safe_integer().unwrap();
            FixedSet::new(
                SetId::new(Case::text(set, "id").unwrap()).unwrap(),
                MovementId::new(Case::text(set, "exerciseId").unwrap()).unwrap(),
                SetValues::new(load, reps, Case::text(set, "note").unwrap())?,
                EpochMillis::new(number("completedAt").safe_count().unwrap()),
            )
        });
        let left_alone = not_taken.held().sets().iter().map(|noted| {
            let set = noted.set();
            let id = set.id().clone();
            FixedSet::new(
                id,
                set.movement().clone(),
                SetValues::from(noted),
                set.completed_at(),
            )
        });
        let sets = match asked.get("sets") {
            Some(_) => sets.collect::<Result<Vec<FixedSet>, Refused>>()?,
            None => left_alone.collect::<Result<Vec<FixedSet>, Refused>>()?,
        };
        let workout = not_taken.held().workout();
        let last = not_taken.held().sets().last().unwrap().set().completed_at();
        let ended = workout.finish().map_or(last, |finish| finish.at());
        let fix = WorkoutFix::new(
            instant("startedAt").unwrap_or(workout.started_at()),
            instant("finishedAt").unwrap_or(ended),
            sets,
        );

        let catalogue = self.case.catalogue("drawn").unwrap();
        let fixed = fix.applied_to(not_taken, &catalogue)?;
        Ok(fixed.trouble(&self.log.workouts(), self.case.now(), &catalogue))
    }
}

fn refusals(parts: &[Value], registry: &Registry) -> Refusals {
    let handle = Handle::new(&ReplicaId::new(&format!("rp_{}", "0".repeat(32))).unwrap());
    let notices = parts.iter().enumerate().map(|(place, part)| {
        let mut notice = part.clone();
        notice["id"] = json!(format!("notice:g{place}/0"));
        notice["scope"] = json!("self/gym");
        notice["at"] = json!(5000);
        let notice = Json::parse(notice.to_string().as_bytes()).unwrap();
        Notice::new(handle.clone(), place as u64, registry, &notice).unwrap()
    });

    Refusals::new(&notices.collect::<Vec<Notice>>())
}

fn reason(why: &WhyNotTaken) -> &'static str {
    match why {
        WhyNotTaken::AccountWorkoutOpen => "session-open",
        WhyNotTaken::Overlap => "session-overlap",
        WhyNotTaken::Undated { .. } => "bad-instant",
        WhyNotTaken::MovementGone => "unknown-exercise",
        WhyNotTaken::SetsMissed | WhyNotTaken::Waits => "unsent",
        WhyNotTaken::Other { .. } => "other",
        WhyNotTaken::TooManySets { .. }
        | WhyNotTaken::WorkoutDiscarded
        | WhyNotTaken::ThereAlready => panic!("no case tells {why:?}"),
    }
}

#[test]
fn a_workout_not_taken_is_told_mended_and_sent_as_the_shared_cases_say() {
    let file = CaseFile::new(include_str!(
        "../../../../../api-contract/gym/domain/recovery-actions.json"
    ));

    let mut answered: BTreeMap<&str, usize> = BTreeMap::new();
    for case in file.cases() {
        let name = case.name();
        let copy = CopyCase::new(case);
        let case = &copy.case;

        match case.verb() {
            // Here the notice is the copy itself, so one that was let go of leaves nothing.
            "WorkoutRecovery" if name.contains("a dismissed notice says nothing") => continue,
            "WorkoutRecovery" => {
                let expected = case.result().unwrap().as_array().unwrap().iter();
                let expected = expected.map(|row| {
                    (
                        Case::text(row, "id").unwrap(),
                        Case::text(row, "reason").unwrap(),
                    )
                });
                let expected: BTreeMap<&str, &str> = expected.collect();

                let not_taken = copy.not_taken();
                let told = not_taken.all().iter();
                let told = told.map(|held| (held.id().as_str(), reason(held.why())));
                assert_eq!(told.collect::<BTreeMap<&str, &str>>(), expected, "{name}");
            }
            // A form that is saved ends an open workout, so none of it begins again from there.
            "WorkoutFix" if name.contains("restarts as a start") => continue,
            "WorkoutFix" if name.contains("holding a set before its start") => continue,
            // No set past the bound is ever written on this phone.
            "WorkoutFix" if name.contains("past the bound the copy recorded") => continue,
            "WorkoutFix" => {
                let refusal = case.result().unwrap().get("refusal").unwrap();
                let refusal = value(refusal);
                let expected = refusal.as_object().map(|refusal| {
                    match refusal.keys().next().unwrap().as_str() {
                        "badInstant" => "bad-instant",
                        "unknownExercise" => "unknown-exercise",
                        "invalid" => "floor",
                        other => panic!("{name}: {other}"),
                    }
                });
                let told = match copy.fixed() {
                    Ok(trouble) => trouble.as_ref().map(reason),
                    Err(Refused::SetLoadFloor) => Some("floor"),
                    Err(refused) => panic!("{name}: {refused:?}"),
                };
                assert_eq!(told, expected, "{name}");
            }
            // Everything of a copy is sent as it stands: what is changed first goes through its form, and what the account would refuse is told before.
            "AdoptWorkout" | "RecoverStrandedSets" if case.sent().is_none() => continue,
            "AdoptWorkout" if case.asked().get("revised").is_some() => continue,
            "AdoptWorkout" | "RecoverStrandedSets" => {
                let not_taken = copy.not_taken();
                let not_taken = not_taken.find(&copy.id()).unwrap();
                let fresh = case.fresh_id().unwrap_or("workout-1");
                let fresh = WorkoutId::new(fresh).unwrap();
                let resend = WorkoutResend::new(not_taken, &copy.log);
                let is_apart = Case::text(case.asked(), "placement") == Some("separately");
                let draft = match is_apart {
                    true => resend.rest_draft(fresh),
                    false => resend.draft(fresh, false).unwrap(),
                };

                let gym = GymScope::new().unwrap();
                let sent = draft.unwrap().gesture(case.registry(), gym.scope()).unwrap();
                let expected = case.sent().unwrap();
                assert_eq!(sent.changes(), expected.changes(), "{name}");
                assert_eq!(
                    sent.command().map(Command::cmd),
                    expected.command().map(Command::cmd),
                    "{name}"
                );
            }
            // Which notice belongs to a saved copy is not asked where the notice is the copy.
            "owns" => continue,
            // It is let go of with its notices, and no row of the phone's holds it.
            "DiscardSignedOutWorkout" => continue,
            // Nobody proposes to a workout that the account has not.
            "ReissueWorkoutProposal" => continue,
            other => panic!("{name}: nothing here answers {other}"),
        }
        *answered.entry(case.verb()).or_default() += 1;
    }

    let expected = [
        ("AdoptWorkout", 3),
        ("RecoverStrandedSets", 4),
        ("WorkoutFix", 8),
        ("WorkoutRecovery", 16),
    ];
    assert_eq!(answered, BTreeMap::from(expected));
}

// A finished workout, sent whole, that nothing on the phone speaks against.
#[test]
fn what_only_the_account_knows_against_a_workout_has_its_own_way_out() {
    let file = CaseFile::new("[]");
    let args = json!({
        "id": "workout-1", "startedAt": 1_799_990_000_000_u64, "finishedAt": 1_799_991_000_000_u64,
        "sets": [{
            "id": "big-set1", "exerciseId": "back-squat", "weightKg": 100, "reps": 5, "note": "",
            "completedAt": 1_799_990_500_000_u64,
        }],
    });
    let content = json!({ "cmd": { "name": "gym.importSession", "args": args }, "d": [] });
    let log = WorkoutLog::new(vec![], vec![]);
    let log = HeldLog::new(log, None, EpochMillis::new(1_800_000_000_000));
    let beside = GymBeside {
        log: &log,
        routines: &Routines::new(vec![]),
        catalogue: &Catalogue::new(&SeedList::seeds(), vec![], vec![], &FormerNames::new(None)),
        is_whole: true,
    };

    let told = [
        "id-taken",
        "payload-conflict",
        "bad-instant",
        "session-open",
        "invalid",
    ];
    let told = told.map(|code| {
        let refused = json!({ "code": code, "content": content });
        let refusals = refusals(&[refused], file.registry());
        let not_taken = NotTakenWorkouts::new(&refusals, &Discards::default(), &beside);
        let not_taken = &not_taken.all()[0];
        assert!(!not_taken.goes_by_itself());
        (not_taken.why().clone(), not_taken.remedy())
    });

    let undated = WhyNotTaken::Undated { outside: vec![] };
    let invalid = WhyNotTaken::Other {
        code: "invalid".to_owned(),
    };
    let expected = [
        (WhyNotTaken::ThereAlready, None),
        (WhyNotTaken::ThereAlready, None),
        (undated, Some(Remedy::Fix)),
        (WhyNotTaken::Waits, Some(Remedy::Retry)),
        (invalid, Some(Remedy::Fix)),
    ];
    assert_eq!(told, expected);
}

// Begun at the rack for a routine, with a set that was deleted again and a finish that a turned clock put before the last one.
#[test]
fn a_refused_start_is_read_as_it_was_trained_and_goes_by_itself_only_for_an_open_one() {
    let file = CaseFile::new("[]");
    let done = |id: &str, at: u64| {
        json!({
            "id": id, "sessionId": "workout-1", "exerciseId": "back-squat", "weightKg": 100,
            "reps": 5, "note": "", "completedAt": at,
        })
    };
    let begun = json!({
        "id": "workout-1", "startedAt": 1_799_990_000_000_u64, "routineId": "big-day1",
        "joinOpenSession": false,
    });
    let sets = [
        CopyCase::created(&done("big-set1", 1_799_990_500_000)),
        CopyCase::created(&done("small-set1", 1_799_990_600_000)),
    ];
    let deleted =
        json!({ "t": "set", "id": "small-set1", "life": ["dead", "2000:0:r_aaaaaaaaaaaa"] });
    let ended = json!({ "sessionId": "workout-1", "finishedAt": 1_799_990_400_000_u64 });
    let finish = json!({ "cmd": { "name": "gym.finish", "args": ended }, "d": [] });
    let refused = |code: &str, is_over: bool| {
        let mut dependents = vec![json!({ "d": sets }), json!({ "d": [deleted] })];
        dependents.extend(is_over.then(|| finish.clone()));
        let start = json!({ "name": "gym.start", "args": begun });
        let content = json!({ "cmd": start, "d": [], "dependents": dependents });
        refusals(
            &[json!({ "code": code, "content": content })],
            file.registry(),
        )
    };

    let log = WorkoutLog::new(vec![], vec![]);
    let log = HeldLog::new(log, None, EpochMillis::new(1_800_000_000_000));
    let catalogue = Catalogue::new(&SeedList::seeds(), vec![], vec![], &FormerNames::new(None));
    let beside = GymBeside {
        log: &log,
        routines: &Routines::new(vec![]),
        catalogue: &catalogue,
        is_whole: true,
    };
    let read = |code: &str, is_over: bool| {
        NotTakenWorkouts::new(&refused(code, is_over), &Discards::default(), &beside)
    };

    let over = read("session-open", true);
    let over = &over.all()[0];
    let sets = over.held().sets().iter().map(|noted| noted.set().id().as_str());
    assert_eq!(sets.collect::<Vec<&str>>(), ["big-set1"]);
    let last = EpochMillis::new(1_799_990_500_000);
    assert_eq!(over.held().workout().finish().unwrap().at(), last);

    let goes = [
        ("session-open", true),
        ("session-open", false),
        ("invalid", true),
    ];
    let goes = goes.map(|(code, is_over)| read(code, is_over).all()[0].goes_by_itself());
    assert_eq!(goes, [true, false, false]);

    let fix = WorkoutFix::new(last, last, vec![]).without_routine();
    let unlinked = fix.applied_to(over, &catalogue).unwrap();
    let gym = GymScope::new().unwrap();
    let set = json!({
        "id": "big-set1", "exerciseId": "back-squat", "weightKg": 100, "reps": 5, "note": "",
        "completedAt": 1_799_990_500_000_u64,
    });
    let linked = json!({
        "id": "workout-1", "startedAt": 1_799_990_000_000_u64, "routineId": "big-day1",
        "finishedAt": 1_799_990_500_000_u64, "sets": [set],
    });
    let free = json!({
        "id": "workout-1", "startedAt": 1_799_990_500_000_u64,
        "finishedAt": 1_799_990_500_000_u64, "sets": [],
    });
    for (not_taken, args) in [(over, linked), (&unlinked, free)] {
        let draft = WorkoutResend::new(not_taken, &log).draft(over.id().clone(), true);
        let sent = draft.unwrap().unwrap().gesture(file.registry(), gym.scope()).unwrap();
        let args = Json::parse(args.to_string().as_bytes()).unwrap();
        let import = Cmd::new(file.registry(), gym.scope(), "gym.importSession", args);
        assert_eq!(sent.command().unwrap().cmd(), &import);
    }

    let discarded = Json::parse(br#"{"workout-1":true}"#).unwrap();
    let discards = Discards::new(Some(&discarded));
    let told = NotTakenWorkouts::new(&refused("session-open", true), &discards, &beside);
    assert_eq!(told.all(), []);
}

// Its sets came to the log another way, so there is no workout to send, and only the line can say why it was refused.
#[test]
fn a_refused_correction_whose_sets_the_log_has_is_no_workout_and_is_told_in_the_line() {
    let file = CaseFile::new("[]");
    let workout = WorkoutId::new("workout-1").unwrap();
    let done_at = EpochMillis::new(1_799_990_500_000);
    let set = LoggedSet::new(
        SetId::new("big-set1").unwrap(),
        workout.clone(),
        MovementId::new("back-squat").unwrap(),
        HeldLoad::new(100.0).unwrap(),
        Reps::new(5).unwrap(),
        done_at,
    );
    let finished = Workout::new(workout, EpochMillis::new(1_799_990_000_000))
        .with_finish(Finish::new(done_at, Some(ClosedBy::Finish)));

    let named = json!({
        "id": "big-set1", "exerciseId": "back-squat", "weightKg": 100, "reps": 5, "note": "",
        "completedAt": 1_799_990_500_000_u64, "setNumber": 1,
    });
    let args = json!({
        "requestId": "big-request", "sessionId": "workout-1", "sets": [named],
        "startedAt": 1_799_990_000_000_u64, "finishedAt": 1_799_990_500_000_u64,
    });
    let content = json!({ "cmd": { "name": "gym.correctSession", "args": args }, "d": [] });
    let refused = json!({ "code": "session-overlap", "content": content });
    let refusals = refusals(&[refused], file.registry());
    let catalogue = Catalogue::new(&SeedList::seeds(), vec![], vec![], &FormerNames::new(None));
    let discards = Discards::default();
    let line = |sets: Vec<NotedSet>| {
        let log = WorkoutLog::new(vec![StoredWorkout::new(finished.clone(), None)], sets);
        let log = HeldLog::new(log, None, EpochMillis::new(1_800_000_000_000));
        let beside = GymBeside {
            log: &log,
            routines: &Routines::new(vec![]),
            catalogue: &catalogue,
            is_whole: true,
        };
        let not_taken = NotTakenWorkouts::new(&refusals, &discards, &beside);
        let line = RefusedChange::newest(&refusals, &discards, &not_taken, &catalogue);
        (not_taken.all().len(), line.map(|line| line.why()))
    };

    let noted = NotedSet::new(set, String::new());
    assert_eq!(line(vec![noted]), (0, Some(WhyRefused::WorkoutOverlap)));
    assert_eq!(line(vec![]), (1, None));
}
