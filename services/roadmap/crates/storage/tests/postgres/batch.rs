use std::time::Duration;

use domain::batch::{Batch, VersionedBatch};
use domain::ids::TreeId;
use domain::refresh::Staleness;
use domain::repositories::{BatchWriter, RefreshRepository};
use domain::time::EpochMillis;
use sqlx::PgPool;
use storage::batch::PgBatchWriter;
use storage::refreshes::PgRefreshes;

use crate::support::with_postgres;

// Waits until so many of the database's sessions wait for a row another session holds.
async fn waiting_for_rows(tables: &PgPool, sessions: i64) {
    loop {
        let waiting: i64 = sqlx::query_scalar(
            "select count(*) from pg_stat_activity where datname = current_database() and wait_event_type = 'Lock'",
        )
        .fetch_one(tables)
        .await
        .unwrap();
        if waiting == sessions {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn refreshes(tables: &PgPool) -> Vec<(String, String, bool)> {
    sqlx::query_as("select tree, state, counted from roadmap.refreshes order by tree")
        .fetch_all(tables)
        .await
        .unwrap()
}

// Tree 2's refresh claimed with tree 1 marked, as a counted refresh passes up to a root that sorts before its tree.
async fn claim_passing_up(tables: &PgPool) -> VersionedBatch {
    let mut connection = tables.acquire().await.unwrap();
    let marks = [
        (TreeId::derived(1), Staleness::Shown),
        (TreeId::derived(2), Staleness::Counted),
    ];
    PgRefreshes::new().mark_stale(&mut connection, &marks).await.unwrap();
    let stale =
        PgRefreshes::new().find(&mut *connection, TreeId::derived(2)).await.unwrap().unwrap();
    let claimed = stale.claim(EpochMillis::new(10_000)).unwrap();

    let mut passed_up = Batch::new();
    passed_up.mark_stale(TreeId::derived(1), Staleness::Shown);
    let mut claim = VersionedBatch::new(passed_up);
    claim.save_refresh(claimed);

    claim
}

// Both trees marked, as an admission whose commit touched them marks them in one statement.
fn admission_marks() -> Batch {
    let mut marks = Batch::new();
    marks.mark_stale(TreeId::derived(1), Staleness::Counted);
    marks.mark_stale(TreeId::derived(2), Staleness::Counted);

    marks
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_save_held_between_its_refresh_rows_and_a_write_marking_the_same_trees_both_commit() {
    with_postgres("batch_save_held", async |_, tables| {
        let writer = PgBatchWriter::tables();
        let claim = claim_passing_up(tables).await;
        let marks = admission_marks();

        let mut holder = tables.begin().await.unwrap();
        sqlx::query(
            "select tree from roadmap.refreshes where tree = 't_0000000000000002' for update",
        )
        .execute(&mut *holder)
        .await
        .unwrap();

        let saving = async {
            let mut transaction = tables.begin().await.unwrap();
            let saved = writer.save(&mut *transaction, &claim).await;
            match &saved {
                Ok(()) => transaction.commit().await.unwrap(),
                Err(_) => transaction.rollback().await.unwrap(),
            }

            saved.map_err(|error| error.to_string())
        };

        let writing = async {
            waiting_for_rows(tables, 1).await;

            let mut transaction = tables.begin().await.unwrap();
            let written = writer.write(&mut *transaction, &marks).await;
            match &written {
                Ok(()) => transaction.commit().await.unwrap(),
                Err(_) => transaction.rollback().await.unwrap(),
            }

            written.map_err(|fault| fault.to_string())
        };

        let releasing = async {
            waiting_for_rows(tables, 2).await;

            holder.rollback().await.unwrap();
        };

        let (saved, written, ()) = tokio::join!(saving, writing, releasing);

        assert_eq!([saved, written], [Ok(()), Ok(())]);
        assert_eq!(
            refreshes(tables).await,
            [
                ("t_0000000000000001".to_owned(), "stale".to_owned(), true),
                ("t_0000000000000002".to_owned(), "stale".to_owned(), true),
            ]
        );
    })
    .await;
}

#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_write_held_between_its_marks_makes_a_save_of_the_same_trees_wait_and_read_again() {
    with_postgres("batch_write_held", async |_, tables| {
        let writer = PgBatchWriter::tables();
        let claim = claim_passing_up(tables).await;
        let marks = admission_marks();

        let mut holder = tables.begin().await.unwrap();
        sqlx::query("select tree from roadmap.refreshes where tree = 't_0000000000000002' for update")
            .execute(&mut *holder)
            .await
            .unwrap();

        let writing = async {
            let mut transaction = tables.begin().await.unwrap();
            let written = writer.write(&mut *transaction, &marks).await;
            match &written {
                Ok(()) => transaction.commit().await.unwrap(),
                Err(_) => transaction.rollback().await.unwrap(),
            }

            written.map_err(|fault| fault.to_string())
        };

        let saving = async {
            waiting_for_rows(tables, 1).await;

            let mut transaction = tables.begin().await.unwrap();
            let saved = writer.save(&mut *transaction, &claim).await;
            match &saved {
                Ok(()) => transaction.commit().await.unwrap(),
                Err(_) => transaction.rollback().await.unwrap(),
            }

            saved.map_err(|error| error.to_string())
        };

        let releasing = async {
            waiting_for_rows(tables, 2).await;

            holder.rollback().await.unwrap();
        };

        let (written, saved, ()) = tokio::join!(writing, saving, releasing);

        let moved = "the refresh of t_0000000000000002 was loaded at version 2, and another write has moved it since";
        assert_eq!([written, saved], [Ok(()), Err(moved.to_owned())]);
        assert_eq!(
            refreshes(tables).await,
            [
                ("t_0000000000000001".to_owned(), "stale".to_owned(), true),
                ("t_0000000000000002".to_owned(), "stale".to_owned(), true),
            ]
        );
    })
    .await;
}
