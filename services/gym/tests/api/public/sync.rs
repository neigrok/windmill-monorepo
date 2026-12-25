use futures_util::SinkExt;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use crate::support::{Served, hear, with_gym};

#[tokio::test]
async fn a_workout_pushed_is_told_to_a_live_socket_and_one_abandoned_is_closed_before_it_is_pulled()
{
    with_gym("abandoned", async |gym| {
        let mut phone = gym.open_live().await;
        let follows = r#"{"op":"sub","scopes":["self/gym"]}"#;
        let unknown = r#"{"op":"sub","scopes":["self/other"]}"#;
        phone.send(Message::text(follows)).await.unwrap();
        phone.send(Message::text(unknown)).await.unwrap();
        // Only the unknown scope is answered, and after the one followed is.
        let followed = hear(&mut phone).await;

        let written = format!("{}:0:r_aaaaaaaaaaaa", Served::at(1));
        let start = json!({"n": 1, "scope": "self/gym", "cmd": {"name": "gym.start",
            "args": {"id": "workout-1", "startedAt": Served::at(0), "joinOpenSession": false}}});
        let set = json!({"n": 2, "scope": "self/gym", "d": [{"t": "set", "id": "set-0001", "born": written,
            "life": ["alive", written], "f": {"sessionId": ["workout-1", written],
                "exerciseId": ["back-squat", written], "weightKg": [100, written], "reps": [5, written],
                "note": ["", written], "completedAt": [Served::at(1), written]}}]});
        let answered = gym.push(json!([start, set])).await;
        let told: Value = serde_json::from_str(&hear(&mut phone).await).unwrap();

        gym.set_clock(5 * 60);
        let pulled = gym.pull().await;

        let outcomes = answered.as_array().unwrap().iter();
        let outcomes: Vec<&str> = outcomes.map(|answer| answer["s"].as_str().unwrap()).collect();
        assert_eq!(outcomes, ["ok", "ok"]);
        assert_eq!(followed, r#"{"as":"john-doe","op":"not-found","scope":"self/other"}"#);
        assert_eq!(
            [&told["op"], &told["scope"], &told["rows"][0]["id"]],
            ["change", "self/gym", "workout-1"]
        );
        assert_eq!(
            pulled,
            [
                (
                    "set".to_owned(),
                    "set-0001".to_owned(),
                    json!({"sessionId": "workout-1", "exerciseId": "back-squat", "weightKg": 100, "reps": 5,
                        "note": "", "completedAt": Served::at(1)})
                ),
                (
                    "session".to_owned(),
                    "workout-1".to_owned(),
                    json!({"startedAt": Served::at(0), "finishedAt": Served::at(1), "closedBy": "stale"})
                ),
            ]
        );
    })
    .await;
}
