use binding::log_tables::{WorkoutRow, WorkoutTable};
use binding::share_tables::{LogShareTable, WorkoutShareTable};
use product_gym::ids::{LogShareId, MovementId, RoutineId, SetId, WorkoutId};
use product_gym::movement::{Equipment, LoadCount};
use product_gym::reads::history::{HistoryMovement, HistoryWorkout};
use product_gym::reads::volume::LoadsMoved;
use product_gym::share::{LogShare, ShareMode, ShareScope, ShareToken, WorkoutShare};
use product_gym::time::{EpochMillis, Period};
use product_gym::values::{HeldLoad, Name, Reps, SetNumber};
use product_gym::workout::{Finish, LoggedSet, LoggedWorkout, Workout};
use sqlx::PgConnection;
use sqlx::postgres::PgPoolOptions;
use storage::frozen_workouts::PgFrozenWorkouts;
use storage::log_shares::PgLogShares;
use storage::schema::MIGRATOR;
use storage::workout_shares::PgWorkoutShares;
use storage::workouts::PgWorkouts;
use sync_conformance::scratch_database::ScratchDatabase;
use sync_core::id::AccountId;

// What the copy of the old server's links rests on: a token of its shape, times of its own, and links long over.
#[tokio::test]
async fn links_given_are_kept_as_they_are_the_ended_and_expired_ones_too() {
    let database = ScratchDatabase::new("GYM_TEST_DATABASE_URL", "gyms_rails_links").await.unwrap();

    database
        .lend(async |options| {
            let pool = PgPoolOptions::new().max_connections(1).connect_with(options.clone());
            let pool = pool.await.unwrap();
            MIGRATOR.run(&pool).await.unwrap();
            let mut connection = pool.acquire().await.unwrap();
            let handle: &mut PgConnection = &mut connection;
            let john = AccountId::new("john").unwrap();

            let workout = |id: &str| {
                let started = Workout::new(WorkoutId::new(id).unwrap(), EpochMillis::new(1_000));
                started.with_finish(Finish::new(EpochMillis::new(2_000), None))
            };
            let workouts = [workout("workout-1"), workout("workout-2")];
            let rows = workouts.each_ref().map(|kept| {
                let finished_at = kept.finish().map(|finish| finish.at());
                WorkoutRow::new(kept.id().clone(), kept.started_at(), finished_at, None)
            });
            PgWorkouts::new().put(handle, &john, &rows).await.unwrap();

            let old_token = ShareToken::new("9hvKmReOUhBljovMD9kFkralo4JNiL9DjEnNIjWWkF8");
            let expired_token = ShareToken::new("expired-token");
            let workout_links = [
                WorkoutShare::new(workouts[0].id().clone(), old_token, EpochMillis::new(3_000)),
                WorkoutShare::new(workouts[1].id().clone(), expired_token, EpochMillis::new(1)),
            ];
            for link in &workout_links {
                PgWorkoutShares::new().put(handle, &john, link).await.unwrap();
            }

            let set = LoggedSet::new(
                SetId::new("set-0001").unwrap(),
                workouts[0].id().clone(),
                MovementId::new("ex_sled").unwrap(),
                HeldLoad::new(22.7).unwrap(),
                Reps::new(10).unwrap(),
                EpochMillis::new(1_500),
            );
            let set = set.with_number(SetNumber::new(1).unwrap());
            let named_workout = workouts[0]
                .clone()
                .with_routine(None, Some(RoutineId::new("routine-1").unwrap()))
                .with_display_name(Some("Big day".to_owned()));
            let sled = HistoryMovement::frozen(
                MovementId::new("ex_sled").unwrap(),
                Name::new("Big sled"),
                Equipment::Dumbbell,
                LoadsMoved::frozen(LoadCount::new(2).unwrap()),
            );
            let logged = LoggedWorkout::new(named_workout, vec![set]);
            let frozen_workouts = [HistoryWorkout::frozen(logged, vec![sled])];

            let period = Period::new(EpochMillis::new(500), EpochMillis::new(5_000)).unwrap();
            let link = |id: &str, mode: ShareMode, scope: ShareScope, expires_at: u64| {
                let token = ShareToken::new(&format!("token-{id}"));
                let expires_at = EpochMillis::new(expires_at);
                let id = LogShareId::new(id).unwrap();
                LogShare::new(id, token, mode, scope, EpochMillis::new(2_500), expires_at)
            };
            let log_links = [
                link(
                    "log-link-1",
                    ShareMode::Snapshot,
                    ShareScope::Range(period),
                    9_000,
                ),
                link("log-link-2", ShareMode::Live, ShareScope::All, 9_000).with_revoked(true),
                link("log-link-3", ShareMode::Live, ShareScope::All, 2_600),
            ];
            let log_shares = PgLogShares::new(PgFrozenWorkouts::new());
            let [snapshot, revoked, expired] = &log_links;
            log_shares.add(handle, &john, snapshot, &frozen_workouts).await.unwrap();
            log_shares.add(handle, &john, revoked, &[]).await.unwrap();
            log_shares.add(handle, &john, expired, &[]).await.unwrap();

            let kept_workout_links = PgWorkoutShares::new().find_all(handle, &john).await.unwrap();
            let kept_log_links = log_shares.find_all(handle, &john).await.unwrap();
            let kept_frozen = log_shares.find_frozen(handle, &john, snapshot.id()).await.unwrap();
            drop(connection);
            pool.close().await;

            assert_eq!(kept_workout_links, workout_links);
            assert_eq!(kept_log_links, log_links);
            assert_eq!(kept_frozen, frozen_workouts);
        })
        .await
        .unwrap();
}
