use reqwest::Method;
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};

use crate::support::{Served, with_gym};

// Each value a person wrote is a word no other part of a line could hold.
#[tokio::test]
async fn a_line_tells_the_route_the_outcome_and_the_time_and_nothing_a_person_wrote_or_a_link_is_opened_by()
 {
    with_gym("lines", async |gym| {
        gym.set_clock(30);
        let movement = json!({"id": "ex_sled", "name": "Secretsled", "pattern": "press", "equipment": "other",
            "stepKg": 2.5});
        let note = json!({"id": "note-0001", "title": "Secrettitle", "body": "Secretbody"});
        let import = json!({"id": "workout-1", "startedAt": Served::at(0), "finishedAt": Served::at(10), "sets": [
            {"id": "set-0001", "exerciseId": "ex_sled", "weightKg": 987.65, "reps": 456, "note": "Secretnote",
                "completedAt": Served::at(5)}]});
        gym.call_tool("gym_create_exercise", movement).await;
        gym.call_tool("gym_save_note", note).await;
        gym.call_tool("gym_import_session", import.clone()).await;
        let read = gym.call_tool("gym_get_session", json!({"sessionId": "workout-1"})).await;

        // What is refused: a workout held already, words where a number goes, and words where an id does.
        let mut heavier = import;
        heavier["sets"][0]["weightKg"] = json!(987.65 / 5.0);
        gym.call_tool("gym_import_session", heavier).await;
        gym.call_tool("gym_list_sessions", json!({"limit": "Secretlimit"})).await;
        gym.call_tool("gym_get_session", json!({"sessionId": "Secret id"})).await;

        let ask = async |method: Method, path: &str, body: Value| {
            let (status, answer) = gym.ask(method, path, "john-session", body).await;
            (status, answer["token"].as_str().unwrap_or_default().to_owned())
        };
        let (_, workout_token) = ask(Method::POST, "/sessions/workout-1/share", Value::Null).await;
        let whole = json!({"id": "log-link-1", "mode": "snapshot", "scope": "all"});
        let (_, log_token) = ask(Method::POST, "/log-shares", whole).await;
        let mistyped = json!({"id": "log-link-1", "mode": "Secretmode", "scope": "all"});
        let statuses = [
            ask(Method::POST, "/log-shares", mistyped).await.0,
            ask(Method::GET, "/log-shares", Value::Null).await.0,
            ask(Method::GET, &format!("/shared/{workout_token}"), Value::Null).await.0,
            ask(Method::GET, &format!("/shared-logs/{log_token}"), Value::Null).await.0,
            ask(Method::GET, &format!("/shared-logs/{log_token}?limit=Secretlimit"), Value::Null).await.0,
            ask(Method::GET, "/shared-logs/Secrettoken", Value::Null).await.0,
            ask(Method::GET, "/shared-logs/%FF", Value::Null).await.0,
            ask(Method::POST, &format!("/sessions/{log_token}/share"), Value::Null).await.0,
            ask(Method::DELETE, &format!("/sessions/{log_token}/share"), Value::Null).await.0,
            ask(Method::DELETE, "/log-shares/log-link-1", Value::Null).await.0,
            ask(Method::DELETE, "/sessions/workout-1/share", Value::Null).await.0,
        ];

        let written = format!("{}:0:r_aaaaaaaaaaaa", Served::at(1));
        let conversation = json!([
            {"t": "thread", "id": "thread-1", "born": written, "life": ["alive", written],
                "f": {"title": ["Secretquestion", written]}},
            {"t": "message", "id": "message-1", "born": written, "life": ["alive", written],
                "f": {"threadId": ["thread-1", written], "role": ["lifter", written],
                    "text": ["Secretmessage", written], "at": [Served::at(1), written]}},
        ]);
        let said = gym.push(json!([{"n": 1, "scope": "self/gym", "d": conversation}])).await;
        let pulled = gym.pull().await.len();

        let mut lines = gym.lines();
        for line in &mut lines {
            for timed in ["timestamp", "micros", "duration_ms"] {
                line.as_object_mut().unwrap().remove(timed);
            }
        }
        let told = Value::Array(lines.clone()).to_string();
        let leaked: Vec<&str> = ["ecret", "987.65", "197.53", "456", "Big laptop", "john-key", "john-session", &workout_token, &log_token]
            .into_iter()
            .filter(|word| told.contains(*word))
            .collect();
        let operations: Vec<String> = lines
            .iter()
            .filter_map(|line| Some(format!("{} {}", line["operation"].as_str()?, line["outcome"].as_str()?)))
            .collect();
        assert!(read.to_string().contains("Secretnote"));
        assert_eq!(statuses, [400, 200, 200, 200, 400, 404, 404, 404, 204, 204, 204]);
        assert_eq!(said, json!([{"n": 1, "s": "ok", "seq": 4}]));
        assert_eq!(pulled, 6);
        assert_eq!(leaked, Vec::<&str>::new(), "{told}");
        assert_eq!(
            operations,
            [
                "gym.mcp.create_exercise ok",
                "gym.mcp.save_note ok",
                "gym.mcp.import_session ok",
                "gym.mcp.get_session ok",
                "gym.mcp.import_session refused",
                "gym.mcp.list_sessions invalid-arguments",
                "gym.mcp.get_session invalid-arguments",
                "gym.rest.share_workout ok",
                "gym.rest.create_log_share ok",
                "gym.rest.create_log_share refused",
                "gym.rest.list_log_shares ok",
                "gym.rest.shared_workout ok",
                "gym.rest.shared_log ok",
                "gym.rest.shared_log refused",
                "gym.rest.shared_log refused",
                "gym.rest.shared_log refused",
                "gym.rest.share_workout refused",
                "gym.rest.revoke_workout_share ok",
                "gym.rest.revoke_log_share ok",
                "gym.rest.revoke_workout_share ok",
                "push ok",
                "pull ok",
            ]
        );
    })
    .await;
}

#[tokio::test]
async fn a_fault_of_the_engine_is_one_error_line_which_holds_its_cause() {
    with_gym("one_report", async |gym| {
        let mut database = PgConnection::connect(gym.database_url()).await.unwrap();
        sqlx::query("alter table gym.log_shares add constraint no_links check (false)")
            .execute(&mut database)
            .await
            .unwrap();

        let link = json!({"id": "log-link-1", "mode": "live", "scope": "all"});
        let answered = gym.ask(Method::POST, "/log-shares", "john-session", link).await;

        let lines = gym.lines();
        let told = |member: &str| -> Vec<String> {
            let told = lines.iter().filter(|line| line["level"] != "INFO");
            told.map(|line| line[member].as_str().unwrap_or_default().to_owned()).collect()
        };
        assert_eq!(
            answered,
            (500, json!({"code": "internal", "error": "the gym service failed, and the failure is reported"}))
        );
        assert_eq!(told("level"), ["ERROR", "WARN"]);
        assert_eq!(told("operation"), ["", "gym.rest.create_log_share"]);
        assert_eq!(
            told("fault"),
            [
                "fault: postgres: 23514 new row for relation \"log_shares\" violates check constraint \"no_links\"",
                ""
            ]
        );
        assert_eq!(told("error"), ["", "the engine failed inside, at share_log"]);
    })
    .await;
}
