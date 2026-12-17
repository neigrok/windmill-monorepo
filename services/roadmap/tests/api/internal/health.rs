use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};
use sync_postgres::claims::PgClaims;

use crate::support::{Served, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn the_service_creates_its_store_once_and_claims_it_while_it_serves() {
    with_database("health", async |database_url| {
        let served = Served::new(database_url).await;
        let mut tool = PgConnection::connect(database_url).await.unwrap();

        let response = reqwest::get(served.internal_url("/health")).await.unwrap();
        let status = response.status().as_u16();
        let body: Value = response.json().await.unwrap();
        let taken_while_served = PgClaims::new(&mut tool).take().await.unwrap();

        let stopped = served.stop().await;
        let taken_once_stopped = PgClaims::new(&mut tool).take().await.unwrap();
        PgClaims::new(&mut tool).give_up().await.unwrap();

        let created: String =
            sqlx::query_scalar("select epoch from sync.meta").fetch_one(&mut tool).await.unwrap();
        Served::new(database_url).await.stop().await.unwrap();
        let kept: String =
            sqlx::query_scalar("select epoch from sync.meta").fetch_one(&mut tool).await.unwrap();

        assert_eq!(status, 200);
        assert_eq!(body, json!({"status": "ready"}));
        assert_eq!([taken_while_served, taken_once_stopped], [false, true]);
        assert_eq!(stopped.map_err(|error| error.to_string()), Ok(()));
        assert_eq!(kept, created);
    })
    .await;
}
