use reqwest::Method;
use serde_json::{Value, json};

use crate::support::{Served, with_gym};

#[tokio::test]
async fn a_workout_is_read_by_its_link_until_the_link_is_ended_or_the_workout_is_gone() {
    with_gym("workout_shares", async |gym| {
        for (workout, set, minutes) in [("workout-1", "set-0001", 0), ("workout-2", "set-0002", 20)] {
            let import = json!({"id": workout, "startedAt": Served::at(minutes),
                "finishedAt": Served::at(minutes + 10), "sets": [
                    {"id": set, "exerciseId": "back-squat", "weightKg": 100, "reps": 5, "note": "Big set",
                        "completedAt": Served::at(minutes + 5)}]});
            gym.set_clock(30);
            gym.call_tool("gym_import_session", import).await;
        }
        let share = async |workout: &str, token: &str| {
            let path = format!("/sessions/{workout}/share");
            gym.ask(Method::POST, &path, token, Value::Null).await
        };
        let open = async |link: &Value| {
            let path = format!("/shared/{}", link["token"].as_str().unwrap());
            gym.ask(Method::GET, &path, "", Value::Null).await
        };

        let (made, first) = share("workout-1", "john-session").await;
        let again = share("workout-1", "john-session").await;
        let (_, second) = share("workout-2", "john-session").await;
        let refused =
            [share("workout-1", "").await, share("workout-9", "john-session").await];
        let opened = [open(&first).await, open(&second).await];

        let mut ended = Vec::new();
        for _ in 0..2 {
            let path = "/sessions/workout-1/share";
            ended.push(gym.ask(Method::DELETE, path, "john-session", Value::Null).await);
        }
        gym.call_tool("gym_discard_session", json!({"sessionId": "workout-2"})).await;
        let opened_after = [open(&first).await, open(&second).await];

        let token = first["token"].as_str().unwrap();
        let shared = |minutes: u64| {
            json!({"startedAt": Served::at(minutes), "finishedAt": Served::at(minutes + 10), "sets": [
                {"exercise": "Back Squat", "setNumber": 1, "weightKg": 100.0, "reps": 5, "note": "Big set",
                    "completedAt": Served::at(minutes + 5)}]})
        };
        let opens_nothing =
            json!({"code": "no-such-link", "error": "this link opens nothing: it ran out, was ended or never was"});
        assert_eq!(made, 200);
        assert_eq!(
            first,
            json!({"token": token, "url": format!("https://windmill.works/#/gym/shared/{token}"),
                "expiresAt": Served::at(30 + 30 * 24 * 60)})
        );
        assert_eq!(again, (200, first.clone()));
        assert_eq!(
            refused,
            [
                (401, json!({"code": "unauthenticated", "error":
                    "Sign in again: this request's credentials do not name one signed-in account."})),
                (404, json!({"code": "unknown-record", "error": "the account holds no workout workout-9"})),
            ]
        );
        assert_eq!(opened, [(200, shared(0)), (200, shared(20))]);
        assert_eq!(ended, [(204, Value::Null), (204, Value::Null)]);
        assert_eq!(opened_after, [(404, opens_nothing.clone()), (404, opens_nothing)]);
    })
    .await;
}
