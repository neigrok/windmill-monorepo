use reqwest::Method;
use serde_json::json;
use sync_core::clock::EpochMs;

use crate::played_services::PlayedServices;
use crate::support::{Served, answered, clock, with_database};

#[tokio::test]
async fn the_owner_of_windmill_is_told_why_a_page_has_its_echoes_and_nobody_else_is() {
    with_database("explain_page", async |database_url| {
        let (services, played) = PlayedServices::serve().await;
        let clock = clock();
        let served = Served::new(database_url, &played, &clock).await;
        served.answer_echoes("John", true, 1).await;

        served
            .save(
                "John",
                1,
                "2026-03-01",
                "",
                "marta played the cello. it rained.",
            )
            .await;
        clock.set(EpochMs::new(1_790_812_808_000).unwrap());
        served.explained("2026-03-01", "derived").await;
        served.save("John", 2, "2026-10-01", "", "marta sold her cello.").await;
        clock.set(EpochMs::new(1_790_812_816_000).unwrap());
        served.explained("2026-10-01", "derived").await;
        services.asked();

        let explained = served.explained("2026-10-01", "derived").await;
        assert_eq!(services.asked(), [""; 0]);
        assert_eq!(
            explained,
            json!({
                "page": {
                    "day": "2026-10-01",
                    "state": "derived",
                    "savedAt": 1_790_812_808_000_u64,
                    "attempts": 0,
                    "unanswered": 0,
                    "cutBy": "claude-sonnet-5/low/atoms.v3/9b1bc905",
                    "embeddedBy": "embed 1",
                    "judgedBy": "claude-sonnet-5/low/7e7dea1d/f600/43703d48",
                },
                "triggers": [{
                    "text": "marta sold her cello.",
                    "crowd": 1,
                    "isRefrain": false,
                    "retrieved": 2,
                    "mean": 0.6729626506567001,
                    "deviation": 0.2185931950807571,
                    "candidates": [
                        {"day": "2026-03-01", "text": "marta played the cello.", "ageDays": 214,
                            "cosine": 0.89155585, "z": 1.0, "score": 1.1411088314046705,
                            "familySize": 1, "fate": "selected"},
                        {"day": "2026-03-01", "text": "it rained.", "ageDays": 214,
                            "cosine": 0.45436946, "z": -1.0, "score": 0.0,
                            "familySize": 1, "fate": "no_anchor"},
                    ],
                }],
                "echoes": [{
                    "day": "2026-03-01",
                    "text": "marta played the cello.",
                    "trigger": "marta sold her cello.",
                    "cosine": 0.89155585,
                    "relation": 0.75,
                    "isSelf": true,
                    "curator": "claude-sonnet-5/low/7e7dea1d/f600",
                    "useful": false,
                    "dismissed": false,
                }],
            })
        );

        let day = "/journal/v1/admin/echoes/explain/2026-10-01";
        let other_day = "/journal/v1/admin/echoes/explain/2026-10-02";
        let no_day = "/journal/v1/admin/echoes/explain/yesterday";
        let ask = |account: &str, path: &str, token: &str| {
            let asked = served.signed_in(account, Method::GET, path);
            answered(asked.header("x-admin-token", token))
        };
        let nobody = served.public(Method::GET, day).header("x-admin-token", "Big admin token");
        let refused = [
            answered(served.signed_in("John", Method::GET, day)).await,
            ask("John", day, "Big").await,
            answered(nobody).await,
            ask("Jane", day, "Big admin token").await,
            ask("John", other_day, "Big admin token").await,
            ask("John", no_day, "Big admin token").await,
        ];
        assert_eq!(
            refused,
            [
                (
                    403,
                    json!({"code": "forbidden", "error": "admin token required"})
                ),
                (
                    403,
                    json!({"code": "forbidden", "error": "admin token required"})
                ),
                (
                    401,
                    json!({"code": "unauthenticated", "error": "sign in as the owner of the page"})
                ),
                (
                    403,
                    json!({"code": "forbidden",
                    "error": "only the owner of Windmill is told why a page has its echoes"})
                ),
                (
                    404,
                    json!({"code": "not-found", "error": "Echoes knows no page of that day"})
                ),
                (400, json!({"code": "invalid", "error": "bad date"})),
            ]
        );

        served.stop().await;
    })
    .await;
}
