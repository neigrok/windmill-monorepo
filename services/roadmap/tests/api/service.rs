use server::errors::RunError;
use sqlx::{Connection, PgConnection};

use crate::support::{Served, with_database};

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_service_whose_claim_is_lost_stops() {
    with_database("claim_lost", async |database_url| {
        let served = Served::new(database_url).await;
        let mut admin = PgConnection::connect(database_url).await.unwrap();

        sqlx::query(
            "select pg_terminate_backend(pid) from pg_stat_activity \
             where datname = current_database() and application_name = 'windmill-roadmap'",
        )
        .execute(&mut admin)
        .await
        .unwrap();
        let ended = served.ended().await;

        assert!(matches!(ended, Err(RunError::ClaimLost(_))), "{ended:?}");
    })
    .await;
}
