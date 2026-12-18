use std::collections::{BTreeMap, BTreeSet};

use futures_util::SinkExt;
use reqwest::Method;
use serde_json::json;
use sqlx::{Connection, PgConnection};
use tokio_tungstenite::tungstenite::Message;

use crate::support::{Platform, Served, hear, service_rows, with_database};

// The library closes the account's live sockets as its erasure's first act commits, with `1008` as a revoked
// session's, so the phone hears its close before anyone hears the account's trees go.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_account_erased_twice_has_its_sockets_closed_and_leaves_no_row_naming_it() {
    with_database("erase_account", async |database_url| {
        let platform = Platform::serve(&[("john-phone", "u-john-doe")]).await;
        let served =
            Served::serve(&Served::config_with_platform(database_url, platform.url())).await;
        let mut tool = PgConnection::connect(database_url).await.unwrap();

        for (account, name) in [("u-john-doe", "John Doe"), ("u-jane-doe", "Jane Doe")] {
            let put = served.internal(Method::PUT, &format!("/internal/accounts/{account}"));
            put.json(&json!({"name": name})).send().await.unwrap();
        }
        let replica = "rp_00000000000000000000000000000001";
        served.push_roadmap("john-phone", "u-john-doe", replica, "t_0000000000000001").await;

        let mut phone = served.open_live("john-phone").await;
        let missing = r#"{"op":"sub","scopes":["tree/t_ffffffffffffffff"]}"#;
        phone.send(Message::text(missing)).await.unwrap();
        let heard_open = hear(&mut phone).await;

        let before = service_rows(&mut tool).await;
        let first =
            served.internal(Method::DELETE, "/internal/accounts/u-john-doe").send().await.unwrap();
        let heard_erased = hear(&mut phone).await;
        let after_first = service_rows(&mut tool).await;

        let second =
            served.internal(Method::DELETE, "/internal/accounts/u-john-doe").send().await.unwrap();
        let after_second = service_rows(&mut tool).await;
        served.stop().await.unwrap();

        // A row of John's names his account or his tree; each table that holds one, by its name.
        let tables_with_john = |rows: &BTreeMap<String, Vec<String>>| -> Vec<String> {
            rows.iter()
                .filter(|(_, held)| {
                    held.iter()
                        .any(|row| row.contains("u-john-doe") || row.contains("t_0000000000000001"))
                })
                .map(|(table, _)| table.clone())
                .collect()
        };
        let schemas_with_john_before: BTreeSet<String> = tables_with_john(&before)
            .iter()
            .map(|table| table.split('.').next().unwrap().to_owned())
            .collect();

        assert_eq!(
            heard_open.as_deref(),
            Some(r#"{"as":"u-john-doe","op":"not-found","scope":"tree/t_ffffffffffffffff"}"#)
        );
        assert_eq!(heard_erased.as_deref(), Some("close 1008"));
        assert_eq!(
            schemas_with_john_before,
            BTreeSet::from(["roadmap".to_owned(), "sync".to_owned()])
        );

        assert_eq!(
            [first.status().as_u16(), second.status().as_u16()],
            [204, 204]
        );
        assert_eq!(tables_with_john(&after_first), Vec::<String>::new());
        assert_eq!(
            after_first["sync.accounts"],
            [r#"{"id":"u-jane-doe","name":"Jane Doe"}"#]
        );
        assert_eq!(after_second, after_first);
    })
    .await;
}
