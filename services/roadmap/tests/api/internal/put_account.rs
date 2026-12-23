use reqwest::Method;
use serde_json::json;
use sqlx::{Connection, PgConnection};

use crate::support::{Served, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn an_account_keeps_the_name_sent_last_though_an_older_put_arrives_after_it() {
    with_database("put_account", async |database_url| {
        let served = Served::new(database_url).await;
        let mut tool = PgConnection::connect(database_url).await.unwrap();

        let mut statuses = Vec::new();
        for (name, order) in [("John Doe", 1), ("John Q. Doe", 3), ("Johnny Doe", 2)] {
            let put = served.internal(Method::PUT, "/internal/accounts/u-john-doe");
            let answered = put.json(&json!({"name": name, "order": order})).send().await.unwrap();
            statuses.push(answered.status().as_u16());
        }

        let named: Vec<(String, String, i64)> =
            sqlx::query_as("select id, name, name_order from sync.accounts order by id")
                .fetch_all(&mut tool)
                .await
                .unwrap();
        served.stop().await.unwrap();

        assert_eq!(statuses, [204, 204, 204]);
        assert_eq!(
            named,
            [("u-john-doe".to_owned(), "John Q. Doe".to_owned(), 3)]
        );
    })
    .await;
}
