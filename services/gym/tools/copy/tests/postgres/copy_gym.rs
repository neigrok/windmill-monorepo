use binding::binding::GymBinding;
use copy::import::GymImport;
use copy::pulls::PulledScopes;
use copy::report::CopyReport;
use copy::verification::VerifyCopy;
use sqlx::Executor;
use sync_core::json::Json;

use crate::support::with_databases;

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs GYM_TEST_DATABASE_URL")]
async fn the_service_holds_what_the_cpp_server_answered() {
    with_databases("fixture", async |databases| {
        databases.drop_links().await;
        let mut report = CopyReport::new();

        databases.copy().run(databases.pulls().as_bytes(), &mut report).await.unwrap();

        let expected = r#"{
            "outcome": "committed", "step": "commit",
            "unstamped": {
                "gym_exercise_names.aliases": 1, "gym_preferences.confirm_haptic": 2,
                "gym_preferences.confirm_sound": 1, "gym_preferences.rest_sound": 2, "gym_proposals.state": 1
            },
            "scopes": {
                "acct:00000000-0000-4000-8000-00000000000a/gym": {
                    "seq": 55,
                    "digest": "e47f28e624768ad39b45e62c5a7ba1e6c213618e7ff5287f27e8b39d829bca4b",
                    "types": {
                        "exercise": {"alive": 1, "spent": 0},
                        "exerciseName": {"alive": 2, "spent": 0},
                        "message": {"alive": 2, "spent": 2},
                        "note": {"alive": 2, "spent": 2},
                        "prefs": {"alive": 1, "spent": 0},
                        "proposal": {"alive": 4, "spent": 1},
                        "routine": {"alive": 2, "spent": 2},
                        "routineCreation": {"alive": 1, "spent": 0},
                        "session": {"alive": 6, "spent": 3},
                        "set": {"alive": 11, "spent": 6},
                        "thread": {"alive": 1, "spent": 1},
                        "weighin": {"alive": 2, "spent": 1},
                        "workoutProposal": {"alive": 2, "spent": 0}
                    }
                },
                "acct:00000000-0000-4000-8000-00000000000b/gym": {
                    "seq": 4,
                    "digest": "ed320c09233168f88f54c4511c4cabba412e30cc6387d8fbb2ceef81e95aeb83",
                    "types": {
                        "prefs": {"alive": 1, "spent": 0},
                        "session": {"alive": 1, "spent": 0},
                        "set": {"alive": 1, "spent": 0}
                    }
                },
                "acct:00000000-0000-4000-8000-00000000000c/gym": {
                    "seq": 1,
                    "digest": "a48a6e6abbb5ed3623ab6ca86247338920793ee2944d9bfd5645b334ad1426a9",
                    "types": {
                        "weighin": {"alive": 1, "spent": 0}
                    }
                }
            }
        }"#;
        assert_eq!(
            report.to_json(),
            Json::parse(expected.as_bytes()).unwrap()
        );
        assert_eq!(databases.held().await, "3 accounts, 3 scopes, 59 rows, 7 sessions, 12 sets");
        assert_eq!(
            databases.target_lines("select id || ' ' || name from sync.accounts order by id").await,
            [
                "00000000-0000-4000-8000-00000000000a John Doe",
                "00000000-0000-4000-8000-00000000000b Jane Doe",
                "00000000-0000-4000-8000-00000000000c ",
            ]
        );
        assert_eq!(
            databases
                .target_lines(
                    "select concat_ws(',', right(account, 1), id, routine, (finished_at - started_at) / 60000)
                     from gym.sessions order by account, id"
                )
                .await,
            [
                "a,correctedWorkout,61",
                "a,finishedWorkout1,60",
                "a,importedWorkout1,lowerDay00000001,60",
                "a,oldDayWorkout001,oldDay0000000001,60",
                "a,openWorkout00001,lowerDay00000001",
                "a,staleWorkout0001,5",
                "b,janeWorkout00001,60",
            ]
        );
        assert_eq!(
            databases
                .target_lines(
                    "select concat_ws(',', right(account, 1), id, session, exercise, number, load_kg, reps)
                     from gym.sets order by account, id"
                )
                .await,
            [
                "a,benchNew00000001,correctedWorkout,dip,1,0,10",
                "a,benchOne00000001,correctedWorkout,bench-press,1,72.5,4",
                "a,openSet000000001,openWorkout00001,back-squat,1,60,5",
                "a,openSet000000002,openWorkout00001,back-squat,2,82.5,5",
                "a,pullUpSet0000001,finishedWorkout1,pull-up,1,0,10",
                "a,pullUpSet0000003,finishedWorkout1,pull-up,3,0,7",
                "a,sledSet000000001,importedWorkout1,sledPush00000001,1,120.01,12",
                "a,squatOne00000001,importedWorkout1,back-squat,1,82.5,5",
                "a,squatOne00000002,importedWorkout1,back-squat,2,82.5,5",
                "a,squatOne00000003,importedWorkout1,back-squat,3,82.5,5",
                "a,staleSet00000001,staleWorkout0001,deadlift,1,142.5,3",
                "b,janeSet000000001,janeWorkout00001,deadlift,1,100,5",
            ]
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs GYM_TEST_DATABASE_URL")]
async fn a_target_a_copy_filled_is_refused() {
    with_databases("used", async |databases| {
        databases.drop_links().await;
        let pulls = databases.pulls().as_bytes();
        databases.copy().run(pulls, &mut CopyReport::new()).await.unwrap();

        let mut report = CopyReport::new();
        let refused = databases.copy().run(pulls, &mut report).await.unwrap_err();
        report.stop(&refused);

        let expected = r#"{
            "outcome": "stopped", "step": "open", "unstamped": {}, "scopes": {},
            "error": {
                "code": "target-used",
                "text": "the target was opened as the service's before; a copy fills a new database"
            }
        }"#;
        assert_eq!(report.to_json(), Json::parse(expected.as_bytes()).unwrap());
        assert_eq!(
            databases.held().await,
            "3 accounts, 3 scopes, 59 rows, 7 sessions, 12 sets"
        );
    })
    .await;
}

// Each source is spoiled one way, refused with the target still empty, and mended before the next.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs GYM_TEST_DATABASE_URL")]
async fn whatever_the_pull_and_the_source_do_not_agree_on_stops_the_copy() {
    with_databases("spoiled", async |databases| {
        let pulls = databases.pulls();

        let edited = pulls.replacen(r#""reps":[7,"#, r#""reps":[8,"#, 1);
        assert_eq!(
            databases.refusal(&edited).await,
            "acct:00000000-0000-4000-8000-00000000000a/gym's rows as pulled come to digest \
             fccf1301d12c7f5f8095b5c5082ff9d91c60aa3f65fa930c215f2da37178a795, not the \
             e47f28e624768ad39b45e62c5a7ba1e6c213618e7ff5287f27e8b39d829bca4b the C++ server told with \
             them"
        );

        let unnamed: String = pulls.lines().take(2).map(|answer| format!("{answer}\n")).collect();
        assert_eq!(
            databases.refusal(&unnamed).await,
            "the source holds acct:00000000-0000-4000-8000-00000000000c/gym, which was \
             not pulled"
        );

        let cut = pulls.replacen(r#""more":false"#, r#""more":true"#, 1);
        assert_eq!(
            databases.refusal(&cut).await,
            "the pull of acct:00000000-0000-4000-8000-00000000000a/gym ends before its \
             last page"
        );

        databases
            .change_source(
                "insert into gym_bodyweight (user_id, date_local, weight_kg, recorded_at)
                 values ('00000000-0000-4000-8000-00000000000a', '2025-01-01', 80, 1735689600000)",
            )
            .await;
        assert_eq!(
            databases.refusal(pulls).await,
            "the source holds 3 weighin rows and 1 spent ids of \
             acct:00000000-0000-4000-8000-00000000000a/gym, where the pull brought 2 and 1"
        );
        databases.change_source("delete from gym_bodyweight where date_local = '2025-01-01'").await;

        assert_eq!(
            databases.refusal(pulls).await,
            "the source holds 4 share links, and the service has no table to take one"
        );

        databases
            .change_source(
                "update sync_scopes set seq = seq + 1
                 where key = 'acct:00000000-0000-4000-8000-00000000000b/gym'",
            )
            .await;
        assert_eq!(
            databases.refusal(pulls).await,
            "acct:00000000-0000-4000-8000-00000000000b/gym was pulled at seq 4 with digest \
             ed320c09233168f88f54c4511c4cabba412e30cc6387d8fbb2ceef81e95aeb83, and the source holds it \
             at seq 5 with digest ed320c09233168f88f54c4511c4cabba412e30cc6387d8fbb2ceef81e95aeb83"
        );
    })
    .await;
}

// What the copy wrote is changed under it before it is read back, so each check is seen to find what it is for.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs GYM_TEST_DATABASE_URL")]
async fn what_was_written_otherwise_is_named_before_it_commits() {
    with_databases("tampered", async |databases| {
        databases.drop_links().await;

        let binding = GymBinding::new().unwrap();
        let pulled = PulledScopes::read(databases.pulls().as_bytes()).unwrap();
        let source = databases.source().read().await.unwrap();
        let import = GymImport::new(binding.registry(), &source, &pulled).unwrap();

        let copy = databases.copy();
        copy.open().await.unwrap();
        let mut write = copy.write(&import, &source).await.unwrap();

        let changes = [
            "update sync.accounts set name = 'Jack Doe' where name = 'Jane Doe'",
            "update sync.scopes set seq = seq + 1 where key like '%c/gym'",
            "delete from sync.rows where id = '\"noteGoal00000001\"'::bytea",
            "delete from sync.rows where id = '\"joinedStart00001\"'::bytea",
            "delete from gym.sessions where id = 'openWorkout00001'",
            "update gym.sets set reps = 6 where id = 'openSet000000001'",
        ];
        for change in changes {
            write.connection().execute(change).await.unwrap();
        }

        let verify = VerifyCopy::new(binding.declarations(), &source, &pulled);
        let found = verify.run(&mut write).await.unwrap_err();

        let john = "acct:00000000-0000-4000-8000-00000000000a/gym";
        let nameless = "acct:00000000-0000-4000-8000-00000000000c/gym";
        assert_eq!(
            found.to_string().lines().collect::<Vec<_>>(),
            [
                "what was written differs from what was pulled in 8 places",
                &format!("{john}: head-digest"),
                &format!("{john}: head-counter"),
                &format!("{nameless}: its head is not written as it was pulled"),
                &format!(r#"{john} note "noteGoal00000001": is not written as it was pulled"#),
                &format!(r#"{john} session "joinedStart00001": is not written as it was pulled"#),
                "account 00000000-0000-4000-8000-00000000000b: is not written as the source holds it",
                &format!(
                    r#"{john} session "openWorkout00001": the log's tables hold it otherwise than its record"#
                ),
                &format!(
                    r#"{john} set "openSet000000001": the log's tables hold it otherwise than its record"#
                ),
            ]
        );
    })
    .await;
}
