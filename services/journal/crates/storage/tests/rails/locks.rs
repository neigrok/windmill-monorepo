use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use binding::binding::JournalBinding;
use binding::page_codec::PageCodec;
use binding::projection::JournalProjection;
use echoes::batch::{EchoBatch, PageLocks};
use echoes::echo_account::EchoesAnswer;
use echoes::echo_page::EchoPage;
use echoes::ids::AccountId;
use echoes::page_saves::PageSaves;
use echoes::ports::{BatchWriter, EchoAccountRepository};
use product_journal::clock::EpochMillis;
use product_journal::day::Day;
use product_journal::document::{Document, Source};
use sqlx::{AssertSqlSafe, PgConnection, PgPool};
use storage::echo_tables::PgEchoTables;
use sync_server::ports::product::{Projection, TypeTable};
use tokio::time::timeout;

use crate::postgres::with_postgres;
use crate::worker::Worker;

fn day(number: u32) -> Day {
    Day::new(&format!("2026-10-{number:02}")).unwrap()
}

// Eight pages an account, the newest written first, so that they lie in the table against the order of their days.
async fn eight_pages(pool: &PgPool) {
    let mut connection = pool.acquire().await.unwrap();
    for account in ["Jane Doe", "John Doe"] {
        for number in (1..=8).rev() {
            let document = Document::new("Big task".to_owned(), Source::Typed);
            let now = EpochMillis::new(1_000);
            let mut batch = EchoBatch::new();
            batch.save_page(EchoPage::first(
                AccountId::new(account),
                day(number),
                &document,
                now,
            ));
            PgEchoTables::new().write(&mut *connection, &batch).await.unwrap();
        }
    }
}

// The days whose rows nobody holds. It waits for none.
async fn free_days(connection: &mut PgConnection, account: &str) -> Vec<String> {
    sqlx::query_scalar(
        "select right(day, 1) from journal.echo_pages where account = $1
         order by day for update skip locked",
    )
    .bind(account)
    .fetch_all(connection)
    .await
    .unwrap()
}

#[tokio::test]
async fn a_write_holds_the_pages_it_names_and_every_one_from_its_sweep_s_first_day_on() {
    with_postgres("held_pages", async |_, pool| {
        eight_pages(pool).await;
        let locks = PageLocks::new([day(2), day(4)].into(), Some(day(7)));

        let mut writer = pool.begin().await.unwrap();
        let john = AccountId::new("John Doe");
        let held = PgEchoTables::new().lock_pages(&mut *writer, &john, &locks).await.unwrap();

        let held: Vec<Day> = held.iter().map(EchoPage::day).collect();
        assert_eq!(held, [2, 4, 7, 8].map(day));
        let mut other = pool.begin().await.unwrap();
        assert_eq!(
            free_days(&mut other, "John Doe").await,
            ["1", "3", "5", "6"]
        );
        assert_eq!(free_days(&mut other, "Jane Doe").await.len(), 8);
    })
    .await;
}

// Until some transaction of the database waits for a lock. Whoever calls it bounds it.
async fn until_one_waits(pool: &PgPool) {
    // Each time in a transaction of its own, for PostgreSQL shows one transaction the same activity all along.
    while !sqlx::query_scalar::<_, bool>(
        "select exists (select from pg_stat_activity
         where datname = current_database() and wait_event_type = 'Lock')",
    )
    .fetch_one(pool)
    .await
    .unwrap()
    {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

// What a writer holds while it waits for the fifth of the eight pages, which another holds.
async fn free_beside_the_fifth(
    pool: &PgPool,
    write: impl AsyncFnOnce(&mut PgConnection),
) -> Vec<String> {
    let mut other = pool.begin().await.unwrap();
    sqlx::query(
        "select from journal.echo_pages where account = 'John Doe' and day = '2026-10-05' for update",
    )
    .execute(&mut *other)
    .await
    .unwrap();

    let writer = async {
        let mut transaction = pool.begin().await.unwrap();
        // Read through no index, the rows come as they lie: the order they are taken in is the statement's own.
        for setting in [
            "lock_timeout = 5000",
            "enable_indexscan = off",
            "enable_bitmapscan = off",
        ] {
            let set = AssertSqlSafe(format!("set local {setting}"));
            sqlx::query(set).execute(&mut *transaction).await.unwrap();
        }
        write(&mut transaction).await;
        transaction.rollback().await.unwrap();
    };
    let looker = async {
        until_one_waits(pool).await;

        let mut looker = pool.begin().await.unwrap();
        let free = free_days(&mut looker, "John Doe").await;
        looker.rollback().await.unwrap();
        other.rollback().await.unwrap();
        free
    };

    let ((), free) = timeout(Duration::from_secs(10), async {
        tokio::join!(writer, looker)
    })
    .await
    .unwrap();
    free
}

// Whoever takes them in another order than a second writer ends in a deadlock with it.
#[tokio::test]
async fn pages_are_taken_in_the_order_of_their_days_by_every_write_and_by_an_erasure() {
    with_postgres("lock_order", async |_, pool| {
        eight_pages(pool).await;
        let john = AccountId::new("John Doe");
        let tables = PgEchoTables::new();

        let by_a_lock = free_beside_the_fifth(pool, async |connection| {
            let every_page = PageLocks::new([].into(), Some(Day::FIRST));
            tables.lock_pages(connection, &john, &every_page).await.unwrap();
        });
        assert_eq!(by_a_lock.await, ["6", "7", "8"]);

        let by_an_erasure = free_beside_the_fifth(pool, async |connection| {
            tables.erase(connection, &john).await.unwrap();
        });
        assert_eq!(by_an_erasure.await, ["6", "7", "8"]);
    })
    .await;
}

// Two writes of one account, the second begun and made to wait before the first ends.
async fn one_behind_the_other(
    pool: &PgPool,
    first: impl AsyncFnOnce(&mut PgConnection),
    second: impl AsyncFnOnce(&mut PgConnection),
) {
    let mut held = pool.begin().await.unwrap();
    first(&mut held).await;

    let waiting = async {
        let mut transaction = pool.begin().await.unwrap();
        sqlx::query("set local lock_timeout = 5000").execute(&mut *transaction).await.unwrap();
        second(&mut transaction).await;
        transaction.commit().await.unwrap();
    };
    let releasing = async {
        until_one_waits(pool).await;
        held.commit().await.unwrap();
    };

    timeout(Duration::from_secs(10), async {
        tokio::join!(waiting, releasing)
    })
    .await
    .unwrap();
}

// No worker cuts the page again, so whichever comes second has to see to what was edited out.
#[tokio::test]
async fn an_edit_that_meets_an_answer_of_no_leaves_no_older_passage_whichever_is_first() {
    with_postgres("edit_meets_no", async |_, pool| {
        let tables = PgEchoTables::new();
        let worker = Worker::new(pool);
        let registry = Arc::clone(JournalBinding::new().unwrap().registry());
        let declarations = TypeTable::new(JournalBinding::PRODUCT, registry).unwrap();
        let projection = JournalProjection::new(PageCodec::new(Arc::new(declarations)), tables);
        let now = EpochMillis::new(1_000);
        let said = |words: &str| Document::new(words.to_owned(), Source::Typed);

        for name in ["Jane Doe", "John Doe"] {
            let account = AccountId::new(name);
            let mut batch = EchoBatch::new();
            batch.save_page(EchoPage::first(
                account.clone(),
                day(1),
                &said("Big task"),
                now,
            ));
            worker.answer(name, true).await;
            worker.write(&batch).await;
            worker.derive(name, &day(1).text(), "Big task").await;

            let mut connection = pool.acquire().await.unwrap();
            let held = tables.find_account(&mut *connection, &account).await.unwrap().unwrap();
            let mut no = EchoBatch::new();
            no.save_account(held.hear(EchoesAnswer::new(false, now)).unwrap());
            let documents = [(day(1), said("Small task"))].into();
            let saves = PageSaves::new(account, now, documents, BTreeSet::new());

            let answer = async |connection: &mut PgConnection| {
                tables.write(connection, &no).await.unwrap();
            };
            let edit = async |connection: &mut PgConnection| {
                projection.write(Ok(saves), connection).await.unwrap();
            };
            assert_eq!(passage_count(pool, name).await, 1);
            if name == "Jane Doe" {
                one_behind_the_other(pool, answer, edit).await;
            } else {
                one_behind_the_other(pool, edit, answer).await;
            }
            assert_eq!(passage_count(pool, name).await, 0, "{name}");
        }
    })
    .await;
}

async fn passage_count(pool: &PgPool, account: &str) -> i64 {
    sqlx::query_scalar("select count(*) from journal.spans where account = $1")
        .bind(account)
        .fetch_one(pool)
        .await
        .unwrap()
}
