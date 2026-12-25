use serde_json::json;

use crate::support::{Served, with_gym};

#[tokio::test]
async fn a_workout_an_agent_logs_is_the_one_a_phone_pulls() {
    with_gym("agent_logs", async |gym| {
        let start = json!({"id": "workout-1", "startedAt": Served::at(0)});
        let set = json!({"sessionId": "workout-1", "id": "set-0001", "exerciseId": "back-squat",
            "weightKg": 100, "reps": 5, "completedAt": Served::at(10), "note": "Big set"});
        let finish = json!({"sessionId": "workout-1", "finishedAt": Served::at(30)});

        gym.call_tool("gym_start_session", start).await;
        gym.set_clock(10);
        let logged = gym.call_tool("gym_log_set", set).await;
        gym.set_clock(30);
        gym.call_tool("gym_finish_session", finish).await;

        assert_eq!(
            logged,
            json!({"id": "set-0001", "exerciseId": "back-squat", "setNumber": 1, "weightKg": 100, "reps": 5,
                "note": "Big set", "completedAt": Served::at(10)})
        );
        assert_eq!(
            gym.pull().await,
            [
                (
                    "set".to_owned(),
                    "set-0001".to_owned(),
                    json!({"sessionId": "workout-1", "exerciseId": "back-squat", "weightKg": 100, "reps": 5,
                        "note": "Big set", "completedAt": Served::at(10)})
                ),
                (
                    "session".to_owned(),
                    "workout-1".to_owned(),
                    json!({"startedAt": Served::at(0), "finishedAt": Served::at(30), "closedBy": "finish"})
                ),
            ]
        );
    })
    .await;
}
