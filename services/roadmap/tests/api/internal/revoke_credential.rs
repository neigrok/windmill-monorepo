use std::collections::BTreeMap;
use std::sync::Arc;

use futures_util::SinkExt;
use reqwest::Method;
use serde_json::{Value, json};
use service_shell::clock::WallClock;
use sqlx::{Connection, PgConnection};
use tokio_tungstenite::tungstenite::Message;

use crate::support::{Platform, Push, Served, hear, roadmap, with_database};

// The phone hears the tablet change John's roadmap; once the door answers, the next change reaches it as a close.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_revoked_session_has_its_socket_closed_before_the_answer_and_resolves_again_after() {
    with_database("revoke_credential", async |database_url| {
        let sessions =
            BTreeMap::from([("john-phone", "u-john-doe"), ("john-tablet", "u-john-doe")]);
        let platform = Platform::serve(&sessions).await;
        let served =
            Served::serve(&Served::config_with_platform(database_url, platform.url()), Arc::new(WallClock)).await;
        let mut tool = PgConnection::connect(database_url).await.unwrap();
        let tablet = |replica, tree| Push {
            token: "john-tablet",
            account: "u-john-doe",
            replica,
            intents: roadmap(tree),
        };

        served
            .push(tablet(
                "rp_00000000000000000000000000000001",
                "t_0000000000000001",
            ))
            .await;

        let mut phone = served.open_live("john-phone").await;
        let follows = r#"{"op":"sub","scopes":["self/roadmap"]}"#;
        let missing = r#"{"op":"sub","scopes":["tree/t_ffffffffffffffff"]}"#;
        phone.send(Message::text(follows)).await.unwrap();
        phone.send(Message::text(missing)).await.unwrap();
        let heard_open = hear(&mut phone).await;

        served
            .push(tablet(
                "rp_00000000000000000000000000000002",
                "t_0000000000000002",
            ))
            .await;
        let heard_change: Value = serde_json::from_str(&hear(&mut phone).await.unwrap()).unwrap();
        let asked_before = platform.asked("john-phone");

        let epoch: String =
            sqlx::query_scalar("select epoch from sync.meta").fetch_one(&mut tool).await.unwrap();
        let digest: String = sqlx::query_scalar(
            "select encode(digest, 'hex') from sync.scopes where key = 'acct:u-john-doe/roadmap'",
        )
        .fetch_one(&mut tool)
        .await
        .unwrap();
        let rc: i64 = sqlx::query_scalar(
            "select rc from sync.rows where type = 'tree' and id = convert_to('\"t_0000000000000002\"', 'UTF8')",
        )
        .fetch_one(&mut tool)
        .await
        .unwrap();
        let ru: i64 = sqlx::query_scalar(
            "select ru from sync.rows where type = 'tree' and id = convert_to('\"t_0000000000000002\"', 'UTF8')",
        )
        .fetch_one(&mut tool)
        .await
        .unwrap();

        platform.mark_unusable("john-phone");
        let revoked = served.internal(Method::POST, "/internal/credentials/john-phone/revoke");
        let revoked = revoked.send().await.unwrap().status().as_u16();

        let pushed = served
            .push(tablet(
                "rp_00000000000000000000000000000003",
                "t_0000000000000003",
            ))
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
            heard_change,
            json!({"as": "u-john-doe", "digest": digest, "epoch": epoch, "op": "change", "rows": [{
                "born": "1000:0:r_aaaaaaaaaaaa", "id": "t_0000000000000002", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"],
                "rc": rc, "ru": ru, "seq": 2, "t": "tree"}], "scope": "self/roadmap", "seq": 2})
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
