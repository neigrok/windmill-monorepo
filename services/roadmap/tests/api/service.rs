use std::sync::Arc;
use std::time::Duration;

use server::service::Service;
use service_shell::clock::WallClock;
use service_shell::errors::RunError;
use sqlx::{Connection, PgConnection};
use tokio_util::sync::CancellationToken;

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
        let ended = tokio::time::timeout(Duration::from_secs(30), served.ended()).await;

        assert!(
            matches!(ended, Ok(Err(RunError::ClaimLost(_)))),
            "{ended:?}"
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_service_told_to_stop_while_its_migration_waits_stops_without_serving() {
    with_database("stopped_starting", async |database_url| {
        let mut migrating = PgConnection::connect(database_url).await.unwrap();
        sqlx::query("select pg_advisory_lock(hashtext('migrate'), hashtext('sync'))")
            .execute(&mut migrating)
            .await
            .unwrap();

        let config = Served::config(database_url);
        let stop = CancellationToken::new();
        let starting = tokio::spawn({
            let stop = stop.clone();
            async move { Service::run(&config, Arc::new(WallClock), stop).await }
        });
        tokio::time::sleep(Duration::from_millis(500)).await;
        let finished_while_the_migration_waits = starting.is_finished();

        stop.cancel();
        let ended = tokio::time::timeout(Duration::from_secs(5), starting).await.unwrap().unwrap();
        let created: Option<String> = sqlx::query_scalar(
            "select table_name::text from information_schema.tables where table_schema = 'sync' limit 1",
        )
        .fetch_optional(&mut migrating)
        .await
        .unwrap();

        let ended = ended.map_err(|error| error.to_string());
        assert_eq!((finished_while_the_migration_waits, ended), (false, Ok(())));
        assert_eq!(created, None);
    })
    .await;
}
