use reqwest::Method;
use serde_json::json;
use sqlx::{Connection, PgConnection};

use crate::support::{Served, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_account_put_then_renamed_keeps_its_latest_name() {
    with_database("put_account", async |database_url| {
        let served = Served::new(database_url).await;
        let mut tool = PgConnection::connect(database_url).await.unwrap();

        let mut statuses = Vec::new();
        for name in ["John Doe", "John Q. Doe"] {
            let put = served.internal(Method::PUT, "/internal/accounts/u-john-doe");
            let answered = put.json(&json!({"name": name})).send().await.unwrap();
            statuses.push(answered.status().as_u16());
        }

        let named: Vec<(String, String)> =
            sqlx::query_as("select id, name from sync.accounts order by id")
                .fetch_all(&mut tool)
                .await
                .unwrap();
        served.stop().await.unwrap();

        assert_eq!(statuses, [204, 204]);
        assert_eq!(named, [("u-john-doe".to_owned(), "John Q. Doe".to_owned())]);
    })
    .await;
}
