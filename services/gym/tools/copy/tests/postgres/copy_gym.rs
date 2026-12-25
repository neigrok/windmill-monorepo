use binding::binding::GymBinding;
use copy::import::GymImport;
use copy::links::GymLinks;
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
        let mut report = CopyReport::new();

        databases.copy().run(databases.pulls().as_bytes(), &mut report).await.unwrap();

        let expected = r#"{
            "outcome": "committed", "step": "commit",
            "unstamped": {
                "gym_exercise_names.aliases": 1, "gym_preferences.confirm_haptic": 2,
                "gym_preferences.confirm_sound": 1, "gym_preferences.rest_sound": 2, "gym_proposals.state": 1
            },
            "links": {"workout": 2, "log": 4, "frozenWorkout": 9},
            "scopes": {
                "acct:00000000-0000-4000-8000-00000000000a/gym": {
                    "seq": 55,
                    "digest": "ddfa72674ea932f329942e1e1b6c5ca489af311a78bef1fdfb068424211ac540",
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
                        "set": {"alive": 13, "spent": 6},
                        "thread": {"alive": 1, "spent": 1},
                        "weighin": {"alive": 2, "spent": 1},
                        "workoutProposal": {"alive": 2, "spent": 0}
                    }
                },
                "acct:00000000-0000-4000-8000-00000000000b/gym": {
                    "seq": 4,
                    "digest": "0e4e581a30357f926e97c7be02f5a1354dee72f23e8c5eda42fad78c82a42cf7",
                    "types": {
                        "prefs": {"alive": 1, "spent": 0},
                        "session": {"alive": 1, "spent": 0},
                        "set": {"alive": 1, "spent": 0}
                    }
                },
                "acct:00000000-0000-4000-8000-00000000000c/gym": {
                    "seq": 1,
                    "digest": "98839280f1cbb11dc1da245f100d0e95266e24159a75eb05b45e7e35b28bce82",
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
        assert_eq!(databases.held().await, "3 accounts, 3 scopes, 61 rows, 7 sessions, 14 sets, 2 workout links, 4 log links, 9 frozen");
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
                "a,oneBell000000001,importedWorkout1,dumbbell-bench-press,1,30,10",
                "a,openSet000000001,openWorkout00001,back-squat,1,60,5",
                "a,openSet000000002,openWorkout00001,back-squat,2,82.5,5",
                "a,pullUpSet0000001,finishedWorkout1,pull-up,1,0,10",
                "a,pullUpSet0000003,finishedWorkout1,pull-up,3,0,7",
                "a,sledSet000000001,importedWorkout1,sledPush00000001,1,120.01,12",
                "a,squatOne00000001,importedWorkout1,back-squat,1,82.5,5",
                "a,squatOne00000002,importedWorkout1,back-squat,2,82.5,5",
                "a,squatOne00000003,importedWorkout1,back-squat,3,82.5,5",
                "a,staleSet00000001,staleWorkout0001,deadlift,1,142.5,3",
                "a,twoBells00000001,importedWorkout1,lateral-raise,1,10,15",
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
        let pulls = databases.pulls().as_bytes();
        databases.copy().run(pulls, &mut CopyReport::new()).await.unwrap();

        let mut report = CopyReport::new();
        let refused = databases.copy().run(pulls, &mut report).await.unwrap_err();
        report.stop(&refused);

        let expected = r#"{
            "outcome": "stopped", "step": "open", "unstamped": {}, "links": {}, "scopes": {},
            "error": {
                "code": "target-used",
                "text": "the target was opened as the service's before; a copy fills a new database"
            }
        }"#;
        assert_eq!(report.to_json(), Json::parse(expected.as_bytes()).unwrap());
        assert_eq!(
            databases.held().await,
            "3 accounts, 3 scopes, 61 rows, 7 sessions, 14 sets, 2 workout links, 4 log links, 9 frozen"
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs GYM_TEST_DATABASE_URL")]
async fn a_link_that_opened_opens_the_same_after_the_copy_and_one_that_was_over_stays_so() {
    with_databases("links", async |databases| {
        let pulls = databases.pulls().as_bytes();
        databases.copy().run(pulls, &mut CopyReport::new()).await.unwrap();

        assert_eq!(
            databases.opened_links().await,
            [
                "finishedWorkout1 opens nothing",
                "importedWorkout1 opens Lower day [Dumbbell Bench Press, Lateral Raise, Prowler push, Squat] 6 sets, 1 with a note",
                "logShareLive0001 opens no routine [Pull Up] 0 kg",
                "logShareLive0001 opens no routine [Deadlift] 427.5 kg",
                "logShareLive0001 opens Old day [] 0 kg",
                "logShareLive0001 opens Bench day [Bench Press, Dip] 290 kg",
                "logShareRanOut01 opens nothing",
                "logShareRevoked1 opens nothing",
                "logShareSnapshot opens no routine [Pull Up] 0 kg",
                "logShareSnapshot opens no routine [Deadlift] 427.5 kg",
                "logShareSnapshot opens Old day [] 0 kg",
                "logShareSnapshot opens Bench day [Bench Press, Dip] 290 kg",
                "logShareSnapshot opens Lower day [Dumbbell Bench Press, Lateral Raise, Prowler push, Squat] 3277.62 kg",
            ]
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
             de3d957ed2c152896b65575f2e0eb4430dd50dc63ab8e9ac622e462b99690a13, not the \
             ddfa72674ea932f329942e1e1b6c5ca489af311a78bef1fdfb068424211ac540 the C++ server told with \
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

        databases
            .change_source(
                "update gym_log_share_sessions set workout = jsonb_set(workout, '{sets,0,reps}', '501')
                 where share_id = 'logShareSnapshot' and id = 'finishedWorkout1';
                 update gym_session_shares set token = '' where session_id = 'finishedWorkout1'",
            )
            .await;
        assert_eq!(
            databases.refusal(pulls).await,
            "the service does not take 2 records\n\
             account 00000000-0000-4000-8000-00000000000a workout link \"finishedWorkout1\": no link of the \
             service's opens by such a token\n\
             account 00000000-0000-4000-8000-00000000000a log link \"logShareSnapshot\": its frozen workout \
             \"finishedWorkout1\": set \"pullUpSet0000001\": a set's reps must be a whole number from 1 to \
             500, and this one is not"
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
             0e4e581a30357f926e97c7be02f5a1354dee72f23e8c5eda42fad78c82a42cf7, and the source holds it \
             at seq 5 with digest 0e4e581a30357f926e97c7be02f5a1354dee72f23e8c5eda42fad78c82a42cf7"
        );
    })
    .await;
}

// The id, `born`, life stamp or `seq` of a deleted record changed on the way: no digest covers any of them.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs GYM_TEST_DATABASE_URL")]
async fn a_deleted_record_pulled_otherwise_than_it_is_held_stops_the_copy() {
    with_databases("deleted", async |databases| {
        let changes = [
            (r#""id":"benchOne00000002","life""#, r#""id":"benchOne00000009","life""#),
            (
                r#""1798060264069:0:r_johndoephone","id":"restDay000000001""#,
                r#""1798060264068:0:r_johndoephone","id":"restDay000000001""#,
            ),
            (r#""life":["dead","1798060267273:0:"#, r#""life":["dead","1798060267272:0:"#),
            (r#""seq":32,"t":"note"}"#, r#""seq":31,"t":"note"}"#),
        ];
        let mut pulls = databases.pulls().to_owned();
        for (held, changed) in changes {
            assert_eq!(pulls.matches(held).count(), 1);
            pulls = pulls.replace(held, changed);
        }

        let john = "acct:00000000-0000-4000-8000-00000000000a/gym";
        assert_eq!(
            databases.refusal(&pulls).await.lines().collect::<Vec<_>>(),
            [
                "the pulls differ from the C++ server's tables in 5 records",
                &format!(r#"{john} note "noteOld000000001": sync_spent holds it otherwise than it was pulled"#),
                &format!(r#"{john} routine "restDay000000001": sync_spent holds it otherwise than it was pulled"#),
                &format!(r#"{john} set "benchOne00000009": was pulled as a spent id, and sync_spent does not hold it"#),
                &format!(r#"{john} weighin "2026-01-05": sync_spent holds it otherwise than it was pulled"#),
                &format!(r#"{john} set "benchOne00000002": sync_spent holds it, and it was not pulled"#),
            ]
        );
    })
    .await;
}

// What the copy wrote is changed under it before it is read back, so each check is seen to find what it is for.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs GYM_TEST_DATABASE_URL")]
async fn what_was_written_otherwise_is_named_before_it_commits() {
    with_databases("tampered", async |databases| {
        let binding = GymBinding::new().unwrap();
        let pulled = PulledScopes::read(databases.pulls().as_bytes()).unwrap();
        let source = databases.source().read().await.unwrap();
        let import = GymImport::new(binding.registry(), &source, &pulled).unwrap();
        let links = GymLinks::new(source.links()).unwrap();

        let copy = databases.copy();
        copy.open().await.unwrap();
        let mut write = copy.write(&import, &links, &source).await.unwrap();

        let changes = [
            "update sync.accounts set name = 'Jack Doe' where name = 'Jane Doe'",
            "update sync.scopes set seq = seq + 1 where key like '%c/gym'",
            "delete from sync.rows where id = '\"noteGoal00000001\"'::bytea",
            "delete from sync.rows where id = '\"joinedStart00001\"'::bytea",
            "delete from gym.sessions where id = 'openWorkout00001'",
            "update gym.sets set reps = 6 where id = 'openSet000000001'",
            "delete from gym.session_shares where session = 'importedWorkout1'",
            "update gym.log_shares set is_revoked = false where id = 'logShareRevoked1'",
            "update gym.log_share_sessions set workout = jsonb_set(workout, '{movements,0,loads}', '2')
             where share = 'logShareSnapshot' and session = 'staleWorkout0001'",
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
                "what was written differs from the source in 11 places",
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
                r#"account 00000000-0000-4000-8000-00000000000a workout link "importedWorkout1": is not written as the source holds it"#,
                r#"account 00000000-0000-4000-8000-00000000000a log link "logShareRevoked1": is not written as the source holds it"#,
                r#"account 00000000-0000-4000-8000-00000000000a log link "logShareSnapshot": is not written as the source holds it"#,
            ]
        );
    })
    .await;
}
