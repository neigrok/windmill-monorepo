use reqwest::Method;
use serde_json::{Value, json};

use crate::support::{Served, with_gym};

#[tokio::test]
async fn a_live_link_reads_the_log_as_it_stands_and_a_snapshot_as_it_stood_until_each_is_ended() {
    with_gym("log_shares", async |gym| {
        gym.set_clock(30);
        let import = json!({"id": "workout-1", "startedAt": Served::at(0), "finishedAt": Served::at(10), "sets": [
            {"id": "set-0001", "exerciseId": "back-squat", "weightKg": 100, "reps": 5, "note": "Big set",
                "completedAt": Served::at(5)}]});
        gym.call_tool("gym_import_session", import).await;
        let start = json!({"id": "workout-2", "startedAt": Served::at(20)});
        gym.call_tool("gym_start_session", start).await;
        let set = json!({"sessionId": "workout-2", "id": "set-0002", "exerciseId": "bench-press",
            "weightKg": 60, "reps": 10, "completedAt": Served::at(25)});
        gym.call_tool("gym_log_set", set).await;

        // The second workout is abandoned by now, and closed as the first link is made.
        gym.set_clock(5 * 60);
        let make = async |body: Value| {
            gym.ask(Method::POST, "/log-shares", "john-session", body).await
        };
        let list = async || gym.ask(Method::GET, "/log-shares", "john-session", Value::Null).await;
        let open = async |link: &Value, query: &str| {
            let path = format!("/shared-logs/{}{query}", link["token"].as_str().unwrap());
            gym.ask(Method::GET, &path, "", Value::Null).await
        };

        let asked = json!({"id": "log-link-1", "mode": "snapshot", "scope": "range",
            "from": Served::at(0), "until": Served::at(60)});
        let (made, frozen) = make(asked.clone()).await;
        let again = make(asked).await;
        let differs = make(json!({"id": "log-link-1", "mode": "live", "scope": "all"})).await;
        gym.set_clock(5 * 60 + 1);
        let (_, live) = make(json!({"id": "log-link-2", "mode": "live", "scope": "all"})).await;
        let listed = list().await;

        gym.call_tool("gym_discard_session", json!({"sessionId": "workout-1"})).await;
        let (_, frozen_log) = open(&frozen, "?limit=1&timeZone=Asia/Tokyo&projection=progress").await;
        let (_, live_log) = open(&live, "").await;

        let ended = gym.ask(Method::DELETE, "/log-shares/log-link-1", "john-session", Value::Null).await;
        let opened_after = open(&frozen, "").await;
        let not_a_text = gym.ask(Method::GET, "/shared-logs/%FF", "", Value::Null).await;
        let (misspelt, _) = open(&live, "?untl=5").await;
        let (_, listed_after) = list().await;

        let token = frozen["token"].as_str().unwrap();
        let lift = |minutes: [u64; 2], ids: [&str; 3], name: &str, load: (f64, u32)| {
            let [workout, movement, set] = ids;
            let tonnage = load.0 * f64::from(load.1);
            json!({"id": workout, "startedAt": Served::at(minutes[0]), "finishedAt": Served::at(minutes[1]),
                "routineName": "", "setCount": 1, "workingSetCount": 1, "reps": load.1, "tonnageKg": tonnage,
                "exerciseNames": [name],
                "movements": [{"exerciseId": movement, "sets": 1, "reps": load.1, "tonnageKg": tonnage}],
                "sets": [{"id": set, "exerciseId": movement, "exercise": name, "setNumber": 1, "weightKg": load.0,
                    "reps": load.1, "completedAt": Served::at(minutes[1])}]})
        };
        let bench = lift([20, 25], ["workout-2", "bench-press", "set-0002"], "Bench Press", (60.0, 10));
        let squat_mark = json!({"setId": "set-0001", "weightKg": 100.0, "reps": 5});
        let bench_mark = json!({"setId": "set-0002", "weightKg": 60.0, "reps": 10});
        let mut squat_estimate = squat_mark.clone();
        squat_estimate["e1rm"] = json!(100.0 * (1.0 + 5.0 / 30.0));
        let mut bench_estimate = bench_mark.clone();
        bench_estimate["e1rm"] = json!(80.0);

        assert_eq!(made, 201);
        assert_eq!(
            frozen,
            json!({"id": "log-link-1", "token": token, "url": format!("https://windmill.works/#/gym/shared-log/{token}"),
                "mode": "snapshot", "scope": "range", "from": Served::at(0), "until": Served::at(60),
                "createdAt": Served::at(300), "expiresAt": Served::at(300 + 30 * 24 * 60)})
        );
        assert_eq!(again, (201, frozen.clone()));
        assert_eq!(
            differs,
            (409, json!({"code": "id-taken", "error": "log link log-link-1 is there already and is not the one sent"}))
        );
        assert_eq!(listed, (200, json!({"shares": [live, frozen]})));
        assert_eq!(
            frozen_log,
            json!({
                "sessions": [bench],
                "summary": {"sessions": 2, "sets": 2, "reps": 15, "tonnageKg": 1100.0},
                "months": [{"month": "2026-10", "sessions": 2}],
                "exercises": [
                    {"id": "back-squat", "name": "Back Squat", "sessions": 1, "equipment": "barbell"},
                    {"id": "bench-press", "name": "Bench Press", "sessions": 1, "equipment": "barbell"},
                ],
                "routines": [],
                "next": {"before": Served::at(20), "beforeId": "workout-2"},
                "progress": {"asOf": Served::at(301), "sessions": [
                    {"sessionId": "workout-1", "startedAt": Served::at(0), "movements": [
                        {"exerciseId": "back-squat", "workingSetCount": 1, "estimate": squat_estimate,
                            "heaviest": squat_mark}]},
                    {"sessionId": "workout-2", "startedAt": Served::at(20), "movements": [
                        {"exerciseId": "bench-press", "workingSetCount": 1, "estimate": bench_estimate,
                            "heaviest": bench_mark}]},
                ]},
                "share": {"mode": "snapshot", "scope": "range", "from": Served::at(0), "until": Served::at(60),
                    "createdAt": Served::at(300), "expiresAt": Served::at(300 + 30 * 24 * 60)},
            })
        );
        assert_eq!(
            live_log,
            json!({
                "sessions": [bench],
                "summary": {"sessions": 1, "sets": 1, "reps": 10, "tonnageKg": 600.0},
                "months": [{"month": "2026-10", "sessions": 1}],
                "exercises": [{"id": "bench-press", "name": "Bench Press", "sessions": 1, "equipment": "barbell"}],
                "routines": [],
                "next": null,
                "share": {"mode": "live", "scope": "all", "createdAt": Served::at(301),
                    "expiresAt": Served::at(301 + 30 * 24 * 60)},
            })
        );
        assert_eq!(ended, (204, Value::Null));
        assert_eq!(
            opened_after,
            (404, json!({"code": "no-such-link", "error": "this link opens nothing: it ran out, was ended or never was"}))
        );
        assert_eq!(not_a_text, opened_after);
        assert_eq!(misspelt, 400);
        assert_eq!(listed_after, json!({"shares": [live]}));
    })
    .await;
}
