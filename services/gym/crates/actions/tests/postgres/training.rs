use actions::delete_workout::DeleteWorkoutAction;
use actions::finish_workout::FinishWorkoutAction;
use actions::import_workout::ImportWorkoutAction;
use actions::list_workouts::ListWorkoutsAction;
use actions::log_sets::LogSetsAction;
use actions::read_last_times::{LastTimeRead, ReadLastTimesAction};
use actions::read_statistics::ReadStatisticsAction;
use actions::read_workouts::ReadWorkoutsAction;
use actions::revoke_workout_share::RevokeWorkoutShareAction;
use actions::share_workout::ShareWorkoutAction;
use actions::start_workout::StartWorkoutAction;
use product_gym::commands::log_sets::{LogSets, LoggedBatch, SetOutcome};
use product_gym::commands::share_log::ShareLog;
use product_gym::ids::{LogShareId, MovementId, RoutineId, SetId, WorkoutId};
use product_gym::share::{ShareMode, ShareScope};
use product_gym::time::EpochMillis;
use product_gym::values::{HeldLoad, Reps};
use product_gym::workout::{LoggedSet, NotedSet, Span, Workout};
use sqlx::{Connection, PgConnection};

use crate::support::{Gym, with_postgres};

fn workout(id: &str) -> WorkoutId {
    WorkoutId::new(id).unwrap()
}

// Minutes after an evening in October 2026.
fn at(minute: u64) -> EpochMillis {
    EpochMillis::new(1_792_000_000_000 + minute * 60_000)
}

fn squat(id: &str, session: &str, kg: f64, minute: u64) -> NotedSet {
    lift("back-squat", id, session, kg, minute)
}

fn lift(movement: &str, id: &str, session: &str, kg: f64, minute: u64) -> NotedSet {
    let set = LoggedSet::new(
        SetId::new(id).unwrap(),
        workout(session),
        MovementId::new(movement).unwrap(),
        HeldLoad::new(kg).unwrap(),
        Reps::new(5).unwrap(),
        at(minute),
    );
    NotedSet::new(set, "Easy".to_owned())
}

fn start(id: &str, minute: u64) -> StartWorkoutAction {
    StartWorkoutAction::new(workout(id), at(minute), None, true)
}

fn log(session: &str, sets: Vec<NotedSet>) -> LogSetsAction {
    LogSetsAction::new(LogSets::new(workout(session), sets))
}

// The log's rows by id, how many sets each holds, its end and whether it holds a record.
async fn listed(gym: &Gym<'_>) -> Vec<(String, usize, Option<EpochMillis>, bool)> {
    let page = gym.read(&ListWorkoutsAction::new(None, 20)).await;
    let rows = page.rows().iter().map(|row| {
        let id = row.workout().id().as_str().to_owned();
        let finished_at = row.workout().finish().map(|finish| finish.at());
        (id, row.set_count(), finished_at, row.earned_record())
    });
    rows.collect()
}

// Each set of a batch by its id, what became of it and the number it holds.
fn outcomes(batch: &LoggedBatch) -> Vec<(&str, &'static str, Option<u32>)> {
    let outcomes = batch.sets().iter().map(|outcome| {
        let number =
            outcome.set().and_then(|noted| noted.set().number()).map(|number| number.count());
        (outcome.id().as_str(), outcome.name(), number)
    });
    outcomes.collect()
}

async fn stored(gym: &Gym<'_>, id: &str) -> (Workout, Vec<NotedSet>) {
    let read = gym.read(&ReadWorkoutsAction::new(vec![workout(id)], false)).await;
    let whole = read[0].workout();
    (whole.workout().clone(), whole.sets().to_vec())
}

#[tokio::test]
async fn a_workout_is_logged_once_however_often_it_is_sent() {
    with_postgres("logged", async |stores, options| {
        let gym = Gym::new(stores, options, at(0).millis()).await;

        let started = gym.write(start("workout-1", 0)).await;
        assert_eq!(stored(&gym, "workout-1").await, (started.clone(), vec![]));
        assert_eq!(gym.write(start("workout-1", 0)).await, started);
        assert_eq!(gym.write(start("workout-2", 1)).await, started);
        assert_eq!(
            gym.refused(start("workout-1", 1)).await,
            "workout workout-1 is there already and is not the one sent"
        );
        gym.set_clock(at(30));

        let first = squat("set-0001", "workout-1", 100.0, 10);
        let second = squat("set-0002", "workout-1", 102.5, 15);
        let logged = gym.write(log("workout-1", vec![first.clone()])).await;
        assert_eq!(outcomes(&logged), [("set-0001", "created", Some(1))]);

        // Corrected since: the batch that brings it again leaves it as it stands.
        gym.admit(&format!(
            r#"{{"scope": "self/gym", "d": [{{"t": "set", "id": "set-0001", "born": "{}:0:srv",
                "f": {{"reps": [6, null]}}}}]}}"#,
            at(30).millis()
        ))
        .await;
        let logged = gym.write(log("workout-1", vec![first.clone(), second.clone()])).await;
        assert_eq!(
            outcomes(&logged),
            [
                ("set-0001", "replayed", Some(1)),
                ("set-0002", "created", Some(2))
            ]
        );
        let answered: Vec<NotedSet> =
            logged.sets().iter().filter_map(SetOutcome::set).cloned().collect();
        assert_eq!(answered[0].set().reps().count(), 6);
        assert_eq!(stored(&gym, "workout-1").await, (started, answered));

        // The number of a set that was deleted is not given again to a lower one.
        gym.admit(&format!(
            r#"{{"scope": "self/gym", "d": [{{"t": "set", "id": "set-0002", "born": "{}:2:srv",
                "life": ["dead", null]}}]}}"#,
            at(30).millis()
        ))
        .await;
        let third = squat("set-0003", "workout-1", 105.0, 18);
        let logged = gym.write(log("workout-1", vec![second, third])).await;
        let (_, sets) = stored(&gym, "workout-1").await;
        assert_eq!(
            outcomes(&logged),
            [
                ("set-0002", "deleted", None),
                (
                    "set-0003",
                    "created",
                    sets[1].set().number().map(|number| number.count())
                ),
            ]
        );

        let finish = |minute: u64| FinishWorkoutAction::new(workout("workout-1"), at(minute));
        let finished = gym.write(finish(20)).await;
        assert_eq!(gym.write(finish(25)).await, finished);
        assert_eq!(stored(&gym, "workout-1").await, (finished.clone(), sets));

        // Both starts answer with the workout they came to, over as it is, and begin no other.
        assert_eq!(gym.write(start("workout-1", 0)).await, finished);
        assert_eq!(gym.write(start("workout-2", 1)).await, finished);
        let late = squat("set-0004", "workout-1", 105.0, 18);
        assert_eq!(
            gym.refused(log("workout-1", vec![late])).await,
            "set set-0004: workout workout-1 is over"
        );
        assert!(gym.write(log("workout-1", vec![first])).await.is_replayed());
        assert_eq!(
            listed(&gym).await,
            [("workout-1".to_owned(), 2, Some(at(20)), false)]
        );

        gym.write(DeleteWorkoutAction::new(workout("workout-1"))).await;
        assert_eq!(
            [
                gym.refused(start("workout-1", 0)).await,
                gym.refused(start("workout-2", 1)).await,
            ],
            [
                "workout workout-1 is deleted",
                "workout workout-1 is deleted"
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_start_ahead_of_the_clock_or_of_no_routine_begins_nothing() {
    with_postgres("begun", async |stores, options| {
        let gym = Gym::new(stores, options, at(0).millis()).await;
        let unknown = RoutineId::new("routine-9").unwrap();

        assert_eq!(
            [
                gym.refused(start("workout-1", 20)).await,
                gym.refused(StartWorkoutAction::new(
                    workout("workout-1"),
                    at(0),
                    Some(unknown),
                    true
                ))
                .await,
            ],
            [
                "1792001200000 is 1200000 ms after now, which is 1792000000000",
                "the account holds no routine routine-9",
            ]
        );
        assert_eq!(listed(&gym).await, []);
    })
    .await;
}

#[tokio::test]
async fn a_workout_that_is_over_is_imported_whole_and_its_deletion_ends_its_link() {
    with_postgres("imported", async |stores, options| {
        let gym = Gym::new(stores, options, at(600).millis()).await;
        let import = |id: &str, set: &str, kg: f64, from: u64| {
            let sets = vec![squat(set, id, kg, from + 5)];
            ImportWorkoutAction::new(workout(id), Span::new(at(from), at(from + 10)), None, sets)
        };
        let empty = || {
            let span = Span::new(at(0), at(10));
            ImportWorkoutAction::new(workout("workout-1"), span, None, vec![])
        };

        assert!(!gym.write(empty()).await.is_replayed());
        assert!(gym.write(empty()).await.is_replayed());
        let imported = gym.write(import("workout-2", "set-0002", 110.0, 20)).await;
        let (_, sets) = stored(&gym, "workout-2").await;
        assert_eq!(imported.sets(), [SetOutcome::Created(sets[0].clone())]);
        assert!(!imported.is_replayed());
        let imported = gym.write(import("workout-2", "set-0002", 110.0, 20)).await;
        assert_eq!(imported.sets(), [SetOutcome::Replayed(sets[0].clone())]);
        assert!(imported.is_replayed());
        assert_eq!(
            [
                gym.refused(import("workout-2", "set-0002", 120.0, 20)).await,
                gym.refused(import("workout-3", "set-0003", 100.0, 25)).await,
                gym.refused(import("workout-3", "set-0002", 100.0, 40)).await,
            ],
            [
                "workout workout-2 is there already and is not the one sent",
                "its time crosses workout workout-2",
                "set set-0002 is there already and is not the one sent",
            ]
        );

        let share = || ShareWorkoutAction::new(workout("workout-2"));
        let revoke = || RevokeWorkoutShareAction::new(workout("workout-2"));
        let first = gym.write(share()).await;
        assert_eq!(gym.write(share()).await, first);
        gym.write(revoke()).await;
        gym.write(revoke()).await;
        let second = gym.write(share()).await;
        assert_ne!(second.token(), first.token());
        gym.set_clock(second.expires_at());
        assert_ne!(gym.write(share()).await.token(), second.token());

        gym.write(DeleteWorkoutAction::new(workout("workout-2"))).await;
        gym.write(DeleteWorkoutAction::new(workout("workout-2"))).await;
        gym.write(revoke()).await;
        assert_eq!(
            [
                gym.refused(share()).await,
                gym.refused(DeleteWorkoutAction::new(workout("workout-9"))).await,
            ],
            [
                "workout workout-2 is deleted",
                "the account holds no workout workout-9",
            ]
        );

        let replayed = gym.write(import("workout-2", "set-0002", 110.0, 20)).await;
        assert_eq!(outcomes(&replayed), [("set-0002", "deleted", None)]);
        assert!(replayed.is_workout_deleted());
    })
    .await;
}

#[tokio::test]
async fn each_movement_is_told_by_the_last_finished_workout_that_holds_it_and_its_sets_of_it_alone()
{
    with_postgres("last_times", async |stores, options| {
        let gym = Gym::new(stores, options, at(600).millis()).await;
        let past = |id: &str, from: u64, sets: Vec<NotedSet>| {
            ImportWorkoutAction::new(workout(id), Span::new(at(from), at(from + 10)), None, sets)
        };

        let both = vec![
            squat("set-0001", "workout-1", 100.0, 1),
            lift("deadlift", "set-0002", "workout-1", 140.0, 2),
        ];
        gym.write(past("workout-1", 0, both)).await;
        let squats = vec![squat("set-0003", "workout-2", 105.0, 21)];
        gym.write(past("workout-2", 20, squats)).await;

        gym.write(start("workout-3", 599)).await;
        let open = vec![lift("deadlift", "set-0004", "workout-3", 150.0, 600)];
        gym.write(log("workout-3", open)).await;

        let asked = ["deadlift", "back-squat", "dip"].map(|id| MovementId::new(id).unwrap());
        let last = gym.read(&ReadLastTimesAction::new(asked.to_vec())).await;
        let told: Vec<String> = last
            .iter()
            .map(|read| match read {
                LastTimeRead::Unknown(movement) => format!("{} is unknown", movement.as_str()),
                LastTimeRead::Untrained(movement) => format!("{} is new", movement.as_str()),
                LastTimeRead::Trained(movement, last) => {
                    let sets: Vec<&str> =
                        last.sets().iter().map(|noted| noted.set().id().as_str()).collect();
                    let workout = last.workout().id().as_str();
                    format!("{} in {workout}: {}", movement.as_str(), sets.join(" "))
                }
            })
            .collect();
        assert_eq!(
            told,
            [
                "deadlift in workout-1: set-0002",
                "back-squat in workout-2: set-0003",
                "dip is new",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn an_abandoned_workout_is_closed_before_the_log_is_read_and_a_past_one_only_then() {
    with_postgres("abandoned", async |stores, options| {
        let gym = Gym::new(stores, options, at(0).millis()).await;
        let squats = [MovementId::new("back-squat").unwrap()];

        gym.write(start("workout-1", 0)).await;
        let sets = vec![squat("set-0001", "workout-1", 100.0, 10)];
        gym.set_clock(at(10));
        gym.write(log("workout-1", sets)).await;
        gym.set_clock(at(600));

        let last = gym.read(&ReadLastTimesAction::new(squats.to_vec())).await;
        assert_eq!(last, [LastTimeRead::Untrained(squats[0].clone())]);
        assert_eq!(
            listed(&gym).await,
            [("workout-1".to_owned(), 1, Some(at(10)), false)]
        );

        gym.write(start("workout-2", 600)).await;
        let sets = vec![squat("set-0002", "workout-2", 120.0, 601)];
        gym.write(log("workout-2", sets)).await;
        gym.write(FinishWorkoutAction::new(workout("workout-2"), at(602))).await;

        let last = gym.read(&ReadLastTimesAction::new(squats.to_vec())).await;
        let [LastTimeRead::Trained(_, last)] = &last[..] else {
            panic!("the squat was trained: {last:?}");
        };
        assert_eq!(last.workout().id(), &workout("workout-2"));

        let first = gym.read(&ListWorkoutsAction::new(None, 1)).await;
        let next = gym.read(&ListWorkoutsAction::new(first.next().cloned(), 1)).await;
        let ids = [&first, &next].map(|page| page.rows()[0].workout().id().as_str().to_owned());
        assert_eq!(ids, ["workout-2", "workout-1"]);
        assert_eq!(next.next(), None);
    })
    .await;
}

#[tokio::test]
async fn a_write_the_engine_fails_inside_is_a_failure_and_no_refusal() {
    with_postgres("failed", async |stores, options| {
        let gym = Gym::new(stores, options, at(0).millis()).await;
        gym.write(start("workout-1", 0)).await;

        let mut tables = PgConnection::connect_with(options).await.unwrap();
        sqlx::query("alter table gym.sets rename to lost_sets").execute(&mut tables).await.unwrap();
        tables.close().await.unwrap();

        let sets = vec![squat("set-0001", "workout-1", 100.0, 0)];
        assert_eq!(
            gym.failed(log("workout-1", sets)).await,
            "the engine failed inside, at log_sets"
        );
    })
    .await;
}

#[tokio::test]
async fn a_whole_log_is_read_in_its_turn_and_whoever_finds_it_taken_has_begun_nothing() {
    with_postgres("log_turns", async |stores, options| {
        let gym = Gym::new(stores, options, at(0).millis()).await;
        let squats = [MovementId::new("back-squat").unwrap()];
        let lasting = [workout("workout-1")];
        let link = |id: &str, mode: ShareMode| {
            ShareLog::new(LogShareId::new(id).unwrap(), mode, ShareScope::All)
        };

        gym.write(start("workout-1", 0)).await;
        let sets = vec![squat("set-0001", "workout-1", 100.0, 10)];
        gym.set_clock(at(10));
        gym.write(log("workout-1", sets)).await;
        gym.set_clock(at(600));

        let page = ListWorkoutsAction::new(None, 20);
        let statistics = ReadStatisticsAction::new(None);
        let reviewed = ReadWorkoutsAction::new(lasting.to_vec(), true);
        let snapshot = || link("log-link-1", ShareMode::Snapshot);
        let taken = gym.take_log_turn().await;
        let unread = [
            gym.unread(&page).await.to_string(),
            gym.unread(&statistics).await.to_string(),
            gym.unread(&reviewed).await.to_string(),
            gym.share_log(snapshot()).await.unwrap_err().to_string(),
        ];
        assert_eq!(unread, ["no turn to read a whole log came within 0 s"; 4]);

        // Each of them closes the abandoned workout first, where it begins at all.
        let mut tables = PgConnection::connect_with(options).await.unwrap();
        let open = "select count(*) from gym.sessions where finished_at is null";
        let open: i64 = sqlx::query_scalar(open).fetch_one(&mut tables).await.unwrap();
        tables.close().await.unwrap();
        assert_eq!(open, 1);

        gym.read(&ReadLastTimesAction::new(squats.to_vec())).await;
        gym.read(&ReadWorkoutsAction::new(lasting.to_vec(), false)).await;
        gym.share_log(link("log-link-2", ShareMode::Live)).await.unwrap();

        drop(taken);
        gym.read(&page).await;
        gym.read(&statistics).await;
        gym.read(&reviewed).await;
        gym.share_log(snapshot()).await.unwrap();
        drop(gym.take_log_turn().await);
    })
    .await;
}
