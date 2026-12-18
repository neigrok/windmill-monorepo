use futures_util::SinkExt;
use reqwest::Method;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use crate::support::{Platform, Served, hear, with_database};

// The phone follows John's roadmap and hears the tablet's first change to it. The platform marks the phone's session
// unusable, then calls the door: the tablet's change committed after the `204` reaches the phone as no frame, only its
// close, and the phone's token is asked about again.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_revoked_session_has_its_socket_closed_before_the_answer_and_resolves_again_after() {
    with_database("revoke_credential", async |database_url| {
        let platform =
            Platform::serve(&[("john-phone", "u-john-doe"), ("john-tablet", "u-john-doe")]).await;
        let served =
            Served::serve(&Served::config_with_platform(database_url, platform.url())).await;

        let first_replica = "rp_00000000000000000000000000000001";
        served
            .push_roadmap(
                "john-tablet",
                "u-john-doe",
                first_replica,
                "t_0000000000000001",
            )
            .await;

        let mut phone = served.open_live("john-phone").await;
        let follows = r#"{"op":"sub","scopes":["self/roadmap"]}"#;
        let missing = r#"{"op":"sub","scopes":["tree/t_ffffffffffffffff"]}"#;
        phone.send(Message::text(follows)).await.unwrap();
        phone.send(Message::text(missing)).await.unwrap();
        let heard_open = hear(&mut phone).await;

        let second_replica = "rp_00000000000000000000000000000002";
        served
            .push_roadmap(
                "john-tablet",
                "u-john-doe",
                second_replica,
                "t_0000000000000002",
            )
            .await;
        let heard_change: Value = serde_json::from_str(&hear(&mut phone).await.unwrap()).unwrap();
        let asked_before = platform.asked("john-phone");

        platform.mark_unusable("john-phone");
        let revoked = served.internal(Method::POST, "/internal/credentials/john-phone/revoke");
        let revoked = revoked.send().await.unwrap().status().as_u16();

        let third_replica = "rp_00000000000000000000000000000003";
        let pushed = served
            .push_roadmap(
                "john-tablet",
                "u-john-doe",
                third_replica,
                "t_0000000000000003",
            )
            .await;
        let mut heard_after = Vec::new();
        while let Some(heard) = hear(&mut phone).await {
            heard_after.push(heard);
        }

        let hello = reqwest::Client::new()
            .get(served.public_url("/roadmap/v1/sync/hello"))
            .bearer_auth("john-phone")
            .header("sync-schema", "17")
            .send()
            .await
            .unwrap();
        let hello = hello.status().as_u16();
        let asked_after = platform.asked("john-phone");
        served.stop().await.unwrap();

        assert_eq!(
            heard_open.as_deref(),
            Some(r#"{"as":"u-john-doe","op":"not-found","scope":"tree/t_ffffffffffffffff"}"#)
        );
        assert_eq!(
            [&heard_change["op"], &heard_change["scope"]],
            [&json!("change"), &json!("self/roadmap")]
        );

        assert_eq!(revoked, 204);
        assert_eq!(
            pushed,
            [
                json!({"n": 1, "s": "ok", "seq": 3}),
                json!({"n": 2, "s": "ok", "seq": 1})
            ]
        );
        assert_eq!(heard_after, ["close 1008"]);

        assert_eq!(hello, 401);
        assert_eq!(asked_after - asked_before, 1);
    })
    .await;
}
