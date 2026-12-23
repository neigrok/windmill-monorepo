use actions::delete_workout::DeleteWorkoutAction;
use actions::finish_workout::FinishWorkoutAction;
use actions::import_workout::ImportWorkoutAction;
use actions::list_workouts::ListWorkoutsAction;
use actions::log_sets::LogSetsAction;
use actions::read_last_times::{LastTimeRead, ReadLastTimesAction};
use actions::read_workouts::ReadWorkoutsAction;
use actions::revoke_share::RevokeShareAction;
use actions::share_workout::ShareWorkoutAction;
use actions::start_workout::StartWorkoutAction;
use domain::commands::log_sets::{LogSets, SetStatus};
use domain::ids::{MovementId, SetId, WorkoutId};
use domain::time::EpochMillis;
use domain::values::{HeldLoad, Reps};
use domain::workout::{LoggedSet, Span};

use crate::support::{Gym, with_postgres};

fn workout(id: &str) -> WorkoutId {
    WorkoutId::new(id).unwrap()
}

// Minutes after an evening in October 2026.
fn at(minute: u64) -> EpochMillis {
    EpochMillis::new(1_792_000_000_000 + minute * 60_000)
}

fn squat(id: &str, session: &str, kg: f64, minute: u64) -> LoggedSet {
    LoggedSet::new(
        SetId::new(id).unwrap(),
        workout(session),
        MovementId::new("back-squat").unwrap(),
        HeldLoad::new(kg).unwrap(),
        Reps::new(5).unwrap(),
        at(minute),
    )
}

fn start(id: &str, minute: u64) -> StartWorkoutAction {
    StartWorkoutAction::new(workout(id), at(minute), None, true)
}

fn log(session: &str, sets: Vec<LoggedSet>) -> LogSetsAction {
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

#[tokio::test]
async fn a_workout_is_logged_once_however_often_it_is_sent() {
    with_postgres("logged", async |stores, options| {
        let gym = Gym::new(stores, options, at(0).millis()).await;

        assert_eq!(gym.write(start("workout-1", 0)).await, workout("workout-1"));
        assert_eq!(gym.write(start("workout-1", 0)).await, workout("workout-1"));
        assert_eq!(gym.write(start("workout-2", 1)).await, workout("workout-1"));
        gym.set_clock(at(30));

        let first = squat("set-0001", "workout-1", 100.0, 10);
        let second = squat("set-0002", "workout-1", 102.5, 15);
        let logged = gym.write(log("workout-1", vec![first.clone()])).await;
        assert_eq!(logged.statuses(), [SetStatus::Created]);
        let logged = gym.write(log("workout-1", vec![first.clone(), second.clone()])).await;
        assert_eq!(logged.statuses(), [SetStatus::Replayed, SetStatus::Created]);

        gym.write(FinishWorkoutAction::new(workout("workout-1"), at(20))).await;
        gym.write(FinishWorkoutAction::new(workout("workout-1"), at(25))).await;
        let late = squat("set-0003", "workout-1", 105.0, 18);
        assert_eq!(
            gym.refused(log("workout-1", vec![late])).await,
            "set set-0003: workout workout-1 is over"
        );
        assert!(gym.write(log("workout-1", vec![first])).await.is_replayed());

        let read = gym.read(&ReadWorkoutsAction::written(workout("workout-1"))).await;
        let sets: Vec<(&str, u32, f64)> = read[0]
            .workout()
            .sets()
            .iter()
            .map(|set| {
                let number = set.number().unwrap().count();
                (set.id().as_str(), number, set.load().kg())
            })
            .collect();
        assert_eq!(sets, [("set-0001", 1, 100.0), ("set-0002", 2, 102.5)]);
        assert_eq!(
            listed(&gym).await,
            [("workout-1".to_owned(), 2, Some(at(20)), false)]
        );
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

        gym.write(import("workout-1", "set-0001", 100.0, 0)).await;
        let imported = gym.write(import("workout-2", "set-0002", 110.0, 20)).await;
        assert_eq!(imported.statuses(), [SetStatus::Created]);
        let imported = gym.write(import("workout-2", "set-0002", 110.0, 20)).await;
        assert_eq!(imported.statuses(), [SetStatus::Replayed]);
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

        let share = gym.write(ShareWorkoutAction::new(workout("workout-2"))).await;
        let again = gym.write(ShareWorkoutAction::new(workout("workout-2"))).await;
        assert_eq!(again, share);
        assert!(gym.write(RevokeShareAction::new(workout("workout-2"))).await);
        assert!(!gym.write(RevokeShareAction::new(workout("workout-2"))).await);

        let share = gym.write(ShareWorkoutAction::new(workout("workout-2"))).await;
        assert_ne!(again, share);
        gym.write(DeleteWorkoutAction::new(workout("workout-2"))).await;
        gym.write(DeleteWorkoutAction::new(workout("workout-2"))).await;
        assert!(!gym.write(RevokeShareAction::new(workout("workout-2"))).await);
        assert_eq!(
            [
                gym.refused(ShareWorkoutAction::new(workout("workout-2"))).await,
                gym.refused(DeleteWorkoutAction::new(workout("workout-9"))).await,
            ],
            [
                "workout workout-2 is deleted",
                "the account holds no workout workout-9",
            ]
        );

        let replayed = gym.write(import("workout-2", "set-0002", 110.0, 20)).await;
        assert_eq!(replayed.statuses(), [SetStatus::Deleted]);
        assert!(replayed.is_workout_deleted());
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

        let written = gym.read(&ReadWorkoutsAction::written(workout("workout-1"))).await;
        assert!(written[0].workout().workout().is_open());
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
