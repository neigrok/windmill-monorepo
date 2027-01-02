use std::time::{Duration, Instant};

use product_roadmap::agents::agent::{Agent, SentAgent, ServedKinds};
use product_roadmap::agents::assignments::Assignment;
use product_roadmap::batch::{Batch, VersionedBatch};
use product_roadmap::ids::{AccountId, AgentId, FolderId, StepId, TreeId};
use product_roadmap::records::Parent;
use product_roadmap::refresh::{ListingRefresh, RefreshState, Staleness};
use product_roadmap::repositories::{AssignmentRepository, BatchWriter, RefreshRepository};
use product_roadmap::time::EpochMillis;
use product_roadmap::values::AgentLabel;
use sqlx::{PgPool, Postgres, Transaction};
use storage::assignments::PgAssignments;
use storage::batch::PgBatchWriter;
use storage::refreshes::PgRefreshes;

use crate::support::with_postgres;

// Returns once so many of the database's sessions wait on a row lock; fails after ten seconds, naming how many did.
async fn wait_for_waiters(tables: &PgPool, sessions: i64) {
    let deadline = Instant::now() + Duration::from_secs(10);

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
        if Instant::now() > deadline {
            panic!("waited for {sessions} sessions on a row lock, saw {waiting}");
        }

        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

// A session of its own holding the tree's refresh row, so a writer that reaches the row waits there until it ends.
async fn row_holder(tables: &PgPool, tree: TreeId) -> Transaction<'static, Postgres> {
    let mut holder = tables.begin().await.unwrap();
    sqlx::query("select tree from roadmap.refreshes where tree = $1 for update")
        .bind(tree.text())
        .execute(&mut *holder)
        .await
        .unwrap();

    holder
}

// Saves in a transaction of its own, committed where the save stood and rolled back where not, as `commit_batch` does.
async fn save_in_transaction(tables: &PgPool, batch: &VersionedBatch) -> Result<(), String> {
    let mut transaction = tables.begin().await.unwrap();
    let saved = PgBatchWriter::tables().save(&mut *transaction, batch).await;

    match &saved {
        Ok(()) => transaction.commit().await.unwrap(),
        Err(_) => transaction.rollback().await.unwrap(),
    }

    saved.map_err(|error| error.to_string())
}

// Writes in a transaction of its own, committed where the write went through and rolled back where not.
async fn write_in_transaction(tables: &PgPool, batch: &Batch) -> Result<(), String> {
    let mut transaction = tables.begin().await.unwrap();
    let written = PgBatchWriter::tables().write(&mut *transaction, batch).await;

    match &written {
        Ok(()) => transaction.commit().await.unwrap(),
        Err(_) => transaction.rollback().await.unwrap(),
    }

    written.map_err(|fault| fault.to_string())
}

// Every refresh row as the tests assert it once their writers are done: tree, state and whether it is counted.
async fn refreshes(tables: &PgPool) -> Vec<(String, String, bool)> {
    sqlx::query_as("select tree, state, counted from roadmap.refreshes order by tree")
        .fetch_all(tables)
        .await
        .unwrap()
}

// What a counted refresh of tree 2 saves passing up to tree 1, a root that sorts before it: its row fresh, and a mark.
async fn refresh_passing_up(tables: &PgPool) -> VersionedBatch {
    let mut connection = tables.acquire().await.unwrap();
    let marks = [
        (TreeId::derived(1), Staleness::Shown),
        (TreeId::derived(2), Staleness::Counted),
    ];
    PgRefreshes::new().mark_stale(&mut connection, &marks).await.unwrap();
    let stale =
        PgRefreshes::new().find(&mut *connection, TreeId::derived(2)).await.unwrap().unwrap();
    let fresh = ListingRefresh::new(stale.tree(), RefreshState::Fresh, stale.version());

    let mut passed_up = Batch::new();
    passed_up.mark_stale(TreeId::derived(1), Staleness::Shown);
    let mut refresh = VersionedBatch::new(passed_up);
    refresh.save_refresh(fresh);

    refresh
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
        let refresh = refresh_passing_up(tables).await;
        let marks = admission_marks();
        let holder = row_holder(tables, TreeId::derived(2)).await;

        let save = save_in_transaction(tables, &refresh);
        let write = async {
            wait_for_waiters(tables, 1).await;

            write_in_transaction(tables, &marks).await
        };
        let release = async {
            wait_for_waiters(tables, 2).await;

            holder.rollback().await.unwrap();
        };
        let (saved, written, ()) = tokio::join!(save, write, release);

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
        let refresh = refresh_passing_up(tables).await;
        let marks = admission_marks();
        let holder = row_holder(tables, TreeId::derived(2)).await;

        let write = write_in_transaction(tables, &marks);
        let save = async {
            wait_for_waiters(tables, 1).await;

            save_in_transaction(tables, &refresh).await
        };
        let release = async {
            wait_for_waiters(tables, 2).await;

            holder.rollback().await.unwrap();
        };
        let (written, saved, ()) = tokio::join!(write, save, release);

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

// Tree 2's row is stored before tree 1's and the table analyzed, so a delete scanning in storage order reaches tree 2 first.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_purge_held_between_its_refresh_rows_and_a_write_marking_the_same_trees_both_commit() {
    with_postgres("batch_purge_held", async |_, tables| {
        let mut connection = tables.acquire().await.unwrap();
        let stored_first = [(TreeId::derived(2), Staleness::Counted)];
        let stored_second = [(TreeId::derived(1), Staleness::Counted)];
        PgRefreshes::new().mark_stale(&mut connection, &stored_first).await.unwrap();
        PgRefreshes::new().mark_stale(&mut connection, &stored_second).await.unwrap();
        sqlx::query("analyze roadmap.refreshes").execute(&mut *connection).await.unwrap();
        drop(connection);

        let mut expired = Batch::new();
        expired.purge(&[TreeId::derived(1), TreeId::derived(2)]);
        let marks = admission_marks();
        let holder = row_holder(tables, TreeId::derived(2)).await;

        let purge = write_in_transaction(tables, &expired);
        let write = async {
            wait_for_waiters(tables, 1).await;

            write_in_transaction(tables, &marks).await
        };
        let release = async {
            wait_for_waiters(tables, 2).await;

            holder.rollback().await.unwrap();
        };
        let (purged, written, ()) = tokio::join!(purge, write, release);

        assert_eq!([purged, written], [Ok(()), Ok(())]);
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

// `small-task` is stored before `big-task` and the table analyzed, so a delete in storage order reaches it first.
#[tokio::test]
#[cfg_attr(not(postgres_tests), ignore = "needs ROADMAP_TEST_DATABASE_URL")]
async fn a_purge_held_between_an_agent_s_steps_and_a_save_that_ends_its_holds_do_not_deadlock() {
    with_postgres("batch_purge_steps", async |_, tables| {
        let john = AccountId::new("john-doe");
        let folder = FolderId::new("f_0000000000000001").unwrap();
        let sent = SentAgent::new(
            AgentId::new("laptop").unwrap(),
            AgentLabel::new("Laptop").unwrap(),
            ServedKinds::new(folder, &["Developer"]).unwrap(),
        );
        let mut asked = VersionedBatch::new(Batch::new());
        asked.save_agent(Agent::new(john.clone(), sent, EpochMillis::new(1_000)));
        save_in_transaction(tables, &asked).await.unwrap();
        for step in ["small-task", "big-task"] {
            let place = Parent::new(TreeId::derived(1), StepId::new(step).unwrap());
            let laptop = AgentId::new("laptop").unwrap();
            let mut taken = VersionedBatch::new(Batch::new());
            taken.save_assignment(Assignment::new(john.clone(), laptop, place, EpochMillis::new(1_000)));
            save_in_transaction(tables, &taken).await.unwrap();
        }

        let mut connection = tables.acquire().await.unwrap();
        sqlx::query("analyze roadmap.assignments").execute(&mut *connection).await.unwrap();
        let held = PgAssignments::new().find_by_owner(&mut *connection, &john).await.unwrap();
        drop(connection);
        let mut ended = VersionedBatch::new(Batch::new());
        for assignment in held {
            ended.forget_assignment(assignment);
        }
        let mut expired = Batch::new();
        expired.purge(&[TreeId::derived(1)]);

        let mut holder = tables.begin().await.unwrap();
        sqlx::query("select step from roadmap.assignments where step = 'small-task' for update")
            .execute(&mut *holder)
            .await
            .unwrap();
        let purge = write_in_transaction(tables, &expired);
        let save = async {
            wait_for_waiters(tables, 1).await;

            save_in_transaction(tables, &ended).await
        };
        let release = async {
            wait_for_waiters(tables, 2).await;

            holder.rollback().await.unwrap();
        };
        let (purged, saved, ()) = tokio::join!(purge, save, release);

        let moved = "the hold of a step in t_0000000000000001 was loaded at version 2, and another write has moved it since";
        assert_eq!([purged, saved], [Ok(()), Err(moved.to_owned())]);
    })
    .await;
}
