use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::support::{AgentGym, with_postgres};

#[tokio::test]
async fn every_tool_answers_with_what_it_read_or_left_behind() {
    let evening: u64 = 1_792_000_000_000;
    let at = |minute: u64| evening + minute * 60_000;
    let stamp = "1791000000000:0:r_aaaaaaaaaaaa";
    let weigh_in = json!({
        "t": "weighin", "id": "2026-10-03", "life": ["alive", stamp], "seq": 1,
        "rc": 1_791_000_000_000_u64, "ru": 1_791_000_000_000_u64,
        "f": {"kg": [80, stamp], "recordedAt": [1_791_000_000_000_u64, stamp]},
    });

    let mut steps: Vec<(&str, Value, Value)> = Vec::new();

    let sled = json!({"id": "ex_sled", "name": "Big sled", "pattern": "carry", "equipment": "other",
        "stepKg": 2.5, "custom": true});
    steps.push((
        "gym_create_exercise",
        json!({"id": "ex_sled", "name": "Big sled", "pattern": "carry", "equipment": "other", "stepKg": null}),
        sled,
    ));
    steps.push((
        "gym_update_exercise",
        json!({"exerciseId": "ex_sled", "name": "Small sled", "requestId": "request-1"}),
        json!({"id": "ex_sled", "name": "Small sled", "pattern": "carry", "equipment": "other",
            "stepKg": 2.5, "custom": true, "aliases": ["Big sled"]}),
    ));

    let lines = json!([
        {"exerciseId": "back-squat", "restSeconds": 180, "sets": [{"reps": 5, "weightKg": 100}, {"reps": 5}]},
        {"exerciseId": "ex_sled"},
    ]);
    let day = json!({
        "id": "routine-1", "name": "Big day", "position": 0, "revision": 1,
        "entries": [
            {"position": 1, "exerciseId": "back-squat", "restSeconds": 180,
                "sets": [{"reps": 5, "weightKg": 100}, {"reps": 5}]},
            {"position": 2, "exerciseId": "ex_sled"},
        ],
    });
    steps.push((
        "gym_create_routine",
        json!({"id": "routine-1", "name": "Big day", "position": 0, "entries": lines}),
        day.clone(),
    ));

    let source = json!({"door": "mcp", "connection": "connection-1", "agent": "Big laptop"});
    let pending = "Nothing has changed. Big day still reads exactly as it did, and this proposal is waiting in the \
                   lifter's app until they open it and tap Apply — no tool on this connection can apply it. Say so \
                   when you answer: the routine is unchanged and something is waiting for them.";
    let squat_line =
        json!({"restSeconds": 180, "sets": [{"reps": 5, "weightKg": 100}, {"reps": 5}]});
    let change = json!({
        "id": "proposal-1", "routineId": "routine-1", "name": null, "summary": "Heavier.",
        "entries": [{"exerciseId": "back-squat", "restSeconds": 180, "sets": [{"reps": 3, "weightKg": 110}]}],
        "removes": ["ex_sled"],
    });
    let mut changed = json!({
        "proposal": {
            "id": "proposal-1", "routineId": "routine-1", "intent": "revise", "state": "pending",
            "summary": "Heavier.", "source": source, "baseRevision": 1, "baseName": "Big day", "name": "Big day",
            "changeCount": 2,
            "changes": [
                {"position": 1, "kind": "retargeted", "exerciseId": "back-squat", "before": squat_line,
                    "after": {"restSeconds": 180, "sets": [{"reps": 3, "weightKg": 110}]}},
                {"position": 2, "kind": "removed", "exerciseId": "ex_sled", "before": {}, "loggedSets": 0},
            ],
        },
        "reviewUrl": "https://windmill.works/#/gym/proposals/proposal-1",
        "note": pending,
    });
    steps.push((
        "gym_propose_routine_change",
        change.clone(),
        changed.clone(),
    ));
    steps.push((
        "gym_propose_routine_removal",
        json!({"id": "proposal-2", "routineId": "routine-1", "summary": null}),
        json!({
            "proposal": {
                "id": "proposal-2", "routineId": "routine-1", "intent": "remove", "state": "pending",
                "summary": "", "source": source, "baseRevision": 1, "baseName": "Big day", "name": "",
                "changeCount": 3,
                "changes": [
                    {"position": 1, "kind": "removed", "exerciseId": "back-squat", "before": squat_line,
                        "loggedSets": 0},
                    {"position": 2, "kind": "removed", "exerciseId": "ex_sled", "before": {}, "loggedSets": 0},
                ],
            },
            "reviewUrl": "https://windmill.works/#/gym/proposals/proposal-2",
            "note": pending,
        }),
    ));
    changed["proposal"]["state"] = json!("superseded");
    changed["proposal"]["settledAt"] = json!(at(60));
    changed["note"] = json!(
        "This proposal was superseded — proposal proposal-2 took its place, so it can no longer be applied. Nothing \
         was changed by it. Read the routine again with gym_list_routines before you propose anything else."
    );
    steps.push(("gym_propose_routine_change", change, changed));

    steps.push((
        "gym_save_note",
        json!({"id": "note-0001", "title": "Big goal", "body": "Squat 200 kg."}),
        json!({"saved": true, "note":
            {"id": "note-0001", "position": 0, "title": "Big goal", "body": "Squat 200 kg."}}),
    ));
    let squat_note =
        json!({"id": "note-0001", "position": 0, "title": "Big goal", "body": "Squat 210 kg."});
    let edit = json!({"id": "note-0001", "body": "Squat 210 kg."});
    steps.push(("gym_edit_note", edit.clone(), squat_note.clone()));
    steps.push(("gym_edit_note", edit, squat_note.clone()));
    let row_note =
        json!({"id": "note-0002", "position": 1, "title": "Small goal", "body": "Row 80 kg."});
    steps.push((
        "gym_save_note",
        json!({"id": "note-0002", "title": "Small goal", "body": "Row 80 kg."}),
        json!({"saved": true, "note": row_note}),
    ));
    steps.push((
        "gym_list_notes",
        json!({}),
        json!({"notes": [squat_note, row_note]}),
    ));
    let deleted = json!({"deleted": true, "noteId": "note-0002"});
    steps.push((
        "gym_delete_note",
        json!({"id": "note-0002"}),
        deleted.clone(),
    ));
    steps.push(("gym_delete_note", json!({"id": "note-0002"}), deleted));
    steps.push(("gym_list_notes", json!({}), json!({"notes": [squat_note]})));
    steps.push((
        "gym_list_bodyweight",
        json!({"from": "2026-10-01"}),
        json!({"entries": [{"dateLocal": "2026-10-03", "weightKg": 80}]}),
    ));

    let mut open = json!({
        "id": "workout-1", "startedAt": at(0), "routineId": "routine-1",
        "plan": {"routine": "Big day", "entries": lines},
    });
    steps.push((
        "gym_start_session",
        json!({"id": "workout-1", "startedAt": at(0), "routineId": "routine-1"}),
        open.clone(),
    ));
    let squat = json!({"id": "set-0001", "exerciseId": "back-squat", "weightKg": 102.5, "reps": 5,
        "completedAt": at(10), "note": "Big set"});
    let mut logged_squat = squat.clone();
    logged_squat["setNumber"] = json!(1);
    let mut one_set = squat.clone();
    one_set["sessionId"] = json!("workout-1");
    steps.push(("gym_log_set", one_set, logged_squat.clone()));
    steps.push((
        "gym_log_sets",
        json!({"sessionId": "workout-1", "sets": [
            squat,
            {"id": "set-0002", "exerciseId": "ex_sled", "weightKg": 50, "reps": 10, "completedAt": at(20)},
        ]}),
        json!({"sessionId": "workout-1", "applied": true, "replayed": false, "sessionDeleted": false, "sets": [
            {"id": "set-0001", "status": "replayed", "setNumber": 1},
            {"id": "set-0002", "status": "created", "setNumber": 1},
        ]}),
    ));
    open["finishedAt"] = json!(at(30));
    steps.push((
        "gym_finish_session",
        json!({"sessionId": "workout-1", "finishedAt": at(30)}),
        open.clone(),
    ));
    steps.push((
        "gym_import_session",
        json!({"id": "workout-2", "startedAt": at(40), "finishedAt": at(50), "sets": [
            {"id": "set-0003", "exerciseId": "back-squat", "weightKg": 105, "reps": 5, "completedAt": at(45)},
        ]}),
        json!({"sessionId": "workout-2", "applied": true, "replayed": false, "sessionDeleted": false,
            "imported": true, "sets": [{"id": "set-0003", "status": "created", "setNumber": 1}]}),
    ));

    steps.push((
        "gym_list_sessions",
        json!({"limit": 1}),
        json!({
            "sessions": [{
                "id": "workout-2", "startedAt": at(40), "finishedAt": at(50), "setCount": 1, "workingSetCount": 1,
                "tonnageKg": 525, "exercises": ["Back Squat"],
                "movements": [
                    {"exerciseId": "back-squat", "topSet": {"weightKg": 105, "reps": 5}, "topE1rm": 122.5},
                ],
                "topSet": {"exerciseId": "back-squat", "weightKg": 105, "reps": 5}, "topE1rm": 122.5,
                "record": false, "closedItself": false,
            }],
            "next": {"before": at(40), "beforeId": "workout-2"},
            "read": {"sets": 0, "sessions": 1, "weeks": 1},
        }),
    ));
    let imported = json!({"id": "workout-2", "startedAt": at(40), "finishedAt": at(50)});
    let imported_set = json!({"id": "set-0003", "exerciseId": "back-squat", "setNumber": 1, "weightKg": 105,
        "reps": 5, "note": "", "completedAt": at(45)});
    steps.push((
        "gym_get_session",
        json!({"sessionId": "workout-2", "review": true}),
        json!({
            "session": imported, "sets": [imported_set],
            "review": {"stats": {"durationMs": 600_000, "workingSets": 1, "topE1rm": 122.5}, "slight": true},
            "read": {"sets": 1, "sessions": 1, "weeks": 1},
        }),
    ));
    steps.push((
        "gym_get_sessions",
        json!({"sessionIds": ["workout-2", "workout-9"]}),
        json!({
            "sessions": [{"session": imported, "sets": [imported_set]}], "missingSessionIds": ["workout-9"],
            "read": {"sets": 1, "sessions": 1, "weeks": 1},
        }),
    ));
    steps.push((
        "gym_last_time",
        json!({"exerciseId": "back-squat"}),
        json!({"exerciseId": "back-squat", "session": imported, "sets": [imported_set],
            "read": {"sets": 1, "sessions": 1, "weeks": 1}}),
    ));
    let sled_set = json!({"id": "set-0002", "exerciseId": "ex_sled", "setNumber": 1, "weightKg": 50, "reps": 10,
        "note": "", "completedAt": at(20)});
    steps.push((
        "gym_get_last_times",
        json!({"exerciseIds": ["ex_sled", "bench-press", "ex_other"]}),
        json!({
            "exercises": [
                {"exerciseId": "ex_sled", "trained": true, "session": open, "sets": [sled_set]},
                {"exerciseId": "bench-press", "trained": false},
            ],
            "missingExerciseIds": ["ex_other"],
            "read": {"sets": 1, "sessions": 1, "weeks": 1},
        }),
    ));
    let sled_mark = json!({"at": at(0), "weightKg": 50, "reps": 10, "e1rm": 66.7});
    steps.push((
        "gym_get_stats",
        json!({"exerciseId": "ex_sled"}),
        json!({
            "weeks": [{"startedAt": 1_791_763_200_000_u64, "sessions": 2, "workingSets": 3}],
            "movements": [{"exerciseId": "ex_sled", "lastTrainedAt": at(0), "points": [sled_mark],
                "bestE1rm": sled_mark, "heaviest": sled_mark}],
            "read": {"sets": 0, "sessions": 0, "weeks": 1},
        }),
    ));

    let token = "0000000000000000000000000000000000000000000000000000000000000001";
    steps.push((
        "gym_share_session",
        json!({"sessionId": "workout-2"}),
        json!({"url": format!("https://windmill.works/#/gym/shared/{token}"), "token": token,
            "expiresAt": at(60) + 30 * 24 * 60 * 60_000}),
    ));
    let revoked = json!({"revoked": true, "sessionId": "workout-2"});
    steps.push((
        "gym_revoke_share",
        json!({"sessionId": "workout-2"}),
        revoked.clone(),
    ));
    steps.push((
        "gym_revoke_share",
        json!({"sessionId": "workout-2"}),
        revoked,
    ));
    steps.push((
        "gym_discard_session",
        json!({"sessionId": "workout-2"}),
        json!({"deleted": true, "sessionId": "workout-2"}),
    ));

    with_postgres("every_tool", async |stores, options| {
        let gym = AgentGym::new(stores, options, at(60), &[weigh_in], &[]).await;

        for (tool, arguments, expected) in &steps {
            let answer = gym.call(tool, arguments.clone()).await;
            assert_eq!(answer.as_ref(), Ok(expected), "{tool}");
        }

        let exercises = gym.call("gym_list_exercises", json!({})).await.unwrap();
        let own = exercises["exercises"].as_array().unwrap().iter().filter(|held| held["custom"] == true);
        assert_eq!(own.map(|held| &held["id"]).collect::<Vec<_>>(), ["ex_sled"]);

        let routines = gym.call("gym_list_routines", json!({})).await.unwrap();
        let mut listed = day;
        listed["lastTrainedAt"] = json!(at(0));
        listed["pendingProposal"] = json!({"id": "proposal-2", "routineId": "routine-1", "intent": "remove",
            "state": "pending", "summary": "", "changeCount": 3, "source": source});
        assert_eq!(routines, json!({"routines": [listed]}));

        let mut called: BTreeSet<&str> = steps.iter().map(|(tool, _, _)| *tool).collect();
        called.extend(["gym_list_exercises", "gym_list_routines"]);
        assert_eq!(called, gym.names());
    })
    .await;
}

#[tokio::test]
async fn a_refused_call_says_what_decided_it_and_what_to_do_next() {
    let evening: u64 = 1_792_000_000_000;
    let at = |minute: u64| evening + minute * 60_000;
    let squat = |id: &str, kg: f64, reps: u64| json!({"id": id, "exerciseId": "back-squat", "weightKg": kg, "reps": reps, "completedAt": at(10)});
    let one_set = |workout: &str, set: Value| {
        let mut set = set;
        set["sessionId"] = json!(workout);
        set
    };
    let long_sets: Vec<Value> = (0..70)
        .map(|number| {
            let mut set = squat(&format!("set-long-{number}"), 100.0, 5);
            set["note"] = json!("x".repeat(4_000));
            set
        })
        .collect();

    let mut torn_note = squat("set-0002", 100.0, 5);
    torn_note["note"] = json!("Big\u{0}set");

    let given = [
        (
            "gym_create_routine",
            json!({"id": "routine-1", "name": "Big day", "position": 0, "entries": [
                {"exerciseId": "back-squat", "restSeconds": 180, "sets": [{"reps": 5, "weightKg": 100}]}]}),
        ),
        (
            "gym_import_session",
            json!({"id": "workout-1", "startedAt": at(0), "finishedAt": at(20), "routineId": "routine-1",
                "sets": long_sets}),
        ),
        (
            "gym_start_session",
            json!({"id": "workout-2", "startedAt": at(30)}),
        ),
        (
            "gym_save_note",
            json!({"id": "note-0001", "title": "Big goal", "body": "Squat 200 kg."}),
        ),
    ];

    let refused = [
        ("gym_list_routines", json!({"routineId": "routine-9"})),
        ("gym_list_exercises", json!({"limit": 10})),
        ("gym_list_sessions", json!({"beforeId": "workout-1"})),
        ("gym_get_session", json!({"sessionId": "workout-9"})),
        ("gym_get_sessions", json!({"sessionIds": ["workout-1"]})),
        (
            "gym_get_sessions",
            json!({"sessionIds": ["workout-1", "workout-1"]}),
        ),
        ("gym_last_time", json!({"exerciseId": "ex_other"})),
        ("gym_get_last_times", json!({"exerciseIds": []})),
        ("gym_get_last_times", json!({"exerciseIds": ["back-squat"]})),
        ("gym_get_stats", json!({"exerciseId": ""})),
        ("gym_get_stats", json!({"exerciseId": "ex_other"})),
        ("gym_list_notes", json!([])),
        ("gym_list_bodyweight", json!({"from": "2026-13-01"})),
        (
            "gym_create_routine",
            json!({"id": "routine-2", "name": "Big day", "position": 0, "entries": [
                {"exerciseId": "back-squat", "sets": [{"reps": 5, "weightKg": -5}]}]}),
        ),
        (
            "gym_create_exercise",
            json!({"id": "back-squat", "name": "Big squat", "pattern": "squat", "equipment": "barbell",
                "stepKg": 5}),
        ),
        ("gym_update_exercise", json!({"exerciseId": "back-squat"})),
        (
            "gym_update_exercise",
            json!({"exerciseId": "back-squat", "name": "Big squat", "requestId": "request\u{0}1"}),
        ),
        (
            "gym_save_note",
            json!({"id": "note-0001", "title": "Big goal", "body": "Squat 300 kg."}),
        ),
        ("gym_edit_note", json!({"id": "note-0001"})),
        ("gym_delete_note", json!({"id": "note-0009"})),
        ("gym_share_session", json!({"sessionId": "short"})),
        (
            "gym_propose_routine_change",
            json!({"id": "proposal-1", "routineId": "routine-1", "name": null, "summary": null, "entries": [
                {"exerciseId": "back-squat", "restSeconds": 180, "sets": [{"reps": 5, "weightKg": 100}]}],
                "removes": []}),
        ),
        (
            "gym_propose_routine_change",
            json!({"id": "proposal-1", "routineId": "routine-1", "name": null, "summary": null, "entries": [
                {"exerciseId": "bench-press"}], "removes": []}),
        ),
        (
            "gym_propose_routine_removal",
            json!({"id": "proposal-1", "routineId": "routine-9", "summary": null}),
        ),
        (
            "gym_start_session",
            json!({"id": "workout-3", "startedAt": at(40), "joinOpenSession": false}),
        ),
        (
            "gym_log_set",
            one_set("workout-1", squat("set-0001", 100.0, 5)),
        ),
        (
            "gym_log_set",
            one_set("workout-2", squat("set-0001", 2000.01, 5)),
        ),
        (
            "gym_log_set",
            one_set("workout-2", squat("set-0001", 100.005, 5)),
        ),
        (
            "gym_log_sets",
            json!({"sessionId": "workout-2", "sets": [squat("set-0001", 100.0, 5), squat("set-0002", 100.0, 501)]}),
        ),
        (
            "gym_log_sets",
            json!({"sessionId": "workout-2", "sets": [squat("set-0001", 100.0, 5), torn_note]}),
        ),
        (
            "gym_import_session",
            json!({"id": "workout-3", "startedAt": at(10), "finishedAt": at(15), "sets": []}),
        ),
        (
            "gym_finish_session",
            json!({"sessionId": "workout-2", "finishedAt": at(60) + 1}),
        ),
        ("gym_discard_session", json!({"sessionId": "workout-2"})),
    ];

    let (listed, sentences) = with_postgres("refused", async |stores, options| {
        let gym = AgentGym::new(stores, options, at(50), &[], &[]).await;
        for (tool, arguments) in given {
            gym.call(tool, arguments).await.unwrap();
        }

        let routines = gym.call("gym_list_routines", json!({})).await.unwrap();
        let listed = gym.refused("gym_create_routine", routines["routines"][0].clone()).await;
        let mut sentences = Vec::new();
        for (tool, arguments) in &refused {
            let (outcome, sentence) = gym.refused(tool, arguments.clone()).await;
            sentences.push(format!("{outcome} | {sentence}"));
        }
        (listed, sentences)
    })
    .await;

    // A routine as it was listed names what only the server sets, and hears of every such key at once.
    let unknown = "gym_create_routine: unknown arguments \"entries[0].position\", \"lastTrainedAt\", \"revision\". \
                   entries[0] takes: exerciseId, restSeconds, sets. This tool takes: entries, id, name, position.";
    assert_eq!(listed, ("invalid-arguments", unknown.to_owned()));
    let expected = [
        "refused | gym_list_routines: the account holds no routine routine-9. Call gym_list_routines for the \
         ids there are.",
        "invalid-arguments | gym_list_exercises: unknown argument \"limit\". This tool takes: no arguments.",
        "invalid-arguments | gym_list_sessions: \"beforeId\" alone names no row: send that same row's \
         `startedAt` as \"before\" with it",
        "refused | gym_get_session: the account holds no workout workout-9. Call gym_list_sessions for the \
         ids there are.",
        "answer-too-long | gym_get_sessions: the answer is 579482 bytes, and one call of this tool answers \
         262144 at most: ask for fewer ids, or for one alone with gym_get_session or gym_last_time.",
        "invalid-arguments | gym_get_sessions: sessionIds names \"workout-1\" twice: name each once",
        "refused | gym_last_time: the account has no movement ex_other. Call gym_list_exercises for the ids \
         there are.",
        "invalid-arguments | gym_get_last_times: exerciseIds is an empty list: send at least one",
        "answer-too-long | gym_get_last_times: the answer is 579574 bytes, and one call of this tool answers \
         262144 at most: ask for fewer ids, or for one alone with gym_get_session or gym_last_time.",
        "invalid-arguments | gym_get_stats: argument \"exerciseId\" must be a non-empty string, got \"\"",
        "refused | gym_get_stats: the account has no movement ex_other. Call gym_list_exercises for the ids \
         there are.",
        "invalid-arguments | gym_list_notes: arguments must be a JSON object of this tool's named arguments, \
         got array",
        "invalid-arguments | gym_list_bodyweight: from: a day is one of the calendar's, written as 2026-01-31, \
         and this one is not",
        "load-floor | gym_create_routine: movement back-squat is loaded with 0 kg or more, and this load is below it. \
         Nothing was written. A negative load is assistance, which this movement does not take.",
        "refused | gym_create_exercise: movement back-squat is there already and is not the one sent. Nothing \
         was written. An id repeats the call it was first sent with, unchanged: anything else takes a new \
         one.",
        "invalid-arguments | gym_update_exercise: an edit names what it changes, and this one names nothing",
        "invalid-arguments | gym_update_exercise: requestId: a request id holds no NUL character, and this one \
         does",
        "refused | gym_save_note: note note-0001 is there already and is not the one sent. Nothing was \
         written. An id repeats the call it was first sent with, unchanged: anything else takes a new one.",
        "invalid-arguments | gym_edit_note: an edit names what it changes, and this one names nothing",
        "refused | gym_delete_note: the account holds no note note-0009. Nothing was written. Call gym_list_notes \
         for the ids there are.",
        "invalid-arguments | gym_share_session: sessionId: a workout id is 8 to 64 of A-Z, a-z, 0-9, _ and -, \
         and this one is not",
        "refused | gym_propose_routine_change: routine routine-1 reads as the proposal would leave it. \
         Nothing was written. Read it with gym_list_routines, and send it back with what is to change.",
        "removes-differ | gym_propose_routine_change: the proposal leaves out back-squat, which it does not \
         name as removed. Nothing was written. Send every line the day holds now in `entries`, the unchanged ones too, and \
         name in `removes` each movement to take out and no other: gym_list_routines has the lines.",
        "refused | gym_propose_routine_removal: the account holds no routine routine-9. Nothing was written. \
         Call gym_list_routines for the ids there are.",
        "refused | gym_start_session: workout workout-2 is open. Nothing was written. A workout that is over goes \
         in whole with gym_import_session, which leaves the open one alone.",
        "refused | gym_log_set: set set-0001: workout workout-1 is over. Nothing was written. It takes no more \
         sets from here. The person can add one to it in Windmill on the web.",
        "load-bound | gym_log_set: weightKg: a load lies within 2000 kg either way, and this one does not",
        "invalid-arguments | gym_log_set: weightKg: a load is whole cents of a kilogram, and this one is not",
        "invalid-arguments | gym_log_sets: sets[1].reps: a set's reps must be a whole number from 1 to 500, \
         and this one is not",
        "invalid-arguments | gym_log_sets: sets[1].note: a set's note holds no NUL character, and this one does",
        "refused | gym_import_session: its time crosses workout workout-1. Nothing was written. Read that one \
         with gym_get_session: this may be the same workout.",
        "refused | gym_finish_session: 1792003600001 is 600001 ms after now, which is 1792003000000. Nothing \
         was written.",
        "refused | gym_discard_session: workout workout-2 is open. Nothing was written. Only a workout that is \
         over is deleted: ask the person before you end one you did not start.",
    ];
    assert_eq!(sentences, expected);
}
