use reqwest::Method;
use serde_json::{Value, json};
use sync_core::clock::EpochMs;

use crate::played_services::PlayedServices;
use crate::support::{Served, answered, clock, with_database};

#[tokio::test]
async fn an_answer_about_echoes_is_kept_by_its_time_and_one_that_says_neither_is_refused() {
    with_database("answer_echoes", async |database_url| {
        let (services, played) = PlayedServices::serve().await;
        let clock = clock();
        let served = Served::new(database_url, &played, &clock).await;
        let tell = |body: &'static str| {
            let door = served.internal(Method::PUT, "/internal/accounts/John/echoes");
            answered(door.bearer_auth("Big internal secret").body(body))
        };

        let refused = [
            tell(r#"{"on": true}"#).await,
            tell(r#"{"on": true, "answeredAt": 0}"#).await,
            tell(r#"{"on": true, "answeredAt": 9007199254740992}"#).await,
            answered(served.internal(Method::PUT, "/internal/accounts/John/echoes")).await,
        ];
        assert_eq!(
            refused,
            [
                (400, json!({"code": "invalid", "error":
                    "the body is not the JSON object the door takes: missing field `answeredAt` at line 1 column 12"})),
                (400, json!({"code": "invalid", "error":
                    "answeredAt 0 is outside 1 to 2^53 - 1, the milliseconds a person answers at"})),
                (400, json!({"code": "invalid", "error":
                    "answeredAt 9007199254740992 is outside 1 to 2^53 - 1, the milliseconds a person answers at"})),
                (401, json!({"code": "unauthorized", "error":
                    "the request's bearer is not the internal secret: send JOURNAL_INTERNAL_SECRET"})),
            ]
        );

        let kept = [
            tell(r#"{"on": true, "answeredAt": 9007199254740991}"#).await,
            tell(r#"{"on": false, "answeredAt": 2}"#).await,
        ];
        assert_eq!(kept, [(204, Value::Null), (204, Value::Null)]);

        served.save("John", 1, "2026-10-01", "", "marta sold her cello. it rained.").await;
        clock.set(EpochMs::new(1_790_812_808_000).unwrap());
        served.explained("2026-10-01", "derived").await;
        assert_eq!(services.asked(), ["cut 2"]);

        served.stop().await;
    })
    .await;
}
