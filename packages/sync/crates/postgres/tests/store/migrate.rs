use std::sync::Arc;

use sync_core::id::RecordId;
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::seq::Seq;
use sync_postgres::migrate::migrate;
use sync_server::ports::store::{Batch, RowWrite, Store, WriteTransaction};

use crate::database::{probe_registry, probe_scope, row_write, with_store};

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_store_already_holding_rows_refuses_the_children_migration_and_stays_before_it() {
    with_store("refuses_children", async |store, pool| {
        let registry = probe_registry();
        let head = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let big_task = r#"{"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
            "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}"#;
        let task = row_write(&registry, head.key(), big_task);

        let mut batch = Batch::new();
        batch.put_scope(head);
        batch.put_row(task);
        store.write().await.unwrap().commit(batch).await.unwrap();

        sqlx::raw_sql(
            "drop index sync.rows_alive, sync.rows_children;
             alter table sync.rows drop column parent;
             delete from sync.migrations where version >= 3",
        )
        .execute(&pool)
        .await
        .unwrap();

        let refused = migrate(&pool).await.unwrap_err().to_string();
        let applied: Vec<i64> =
            sqlx::query_scalar("select version from sync.migrations order by version")
                .fetch_all(&pool)
                .await
                .unwrap();

        assert_eq!(
            refused,
            "fault: postgres: P0001 sync.rows holds rows: 0003 derives each row's parent from its record, which SQL cannot; cut over into a fresh store"
        );
        assert_eq!(applied, [1, 2]);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn texts_already_stored_are_hashed_as_the_store_hashes_them_and_a_damaged_row_stays_findable()
{
    with_store("hashes_stored_texts", async |store, pool| {
        let registry = probe_registry();
        let card = registry.type_decl("card").unwrap();
        let head = probe_scope("John Doe").with_seq(Seq::new(4).unwrap());
        let scope = head.key().clone();

        let alive_task = r#"{"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
            "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}"#;
        let dead_link = r#"{"t": "link", "id": ["elm", "oak"], "life": ["dead", "2000:0:r_aaaaaaaaaaaa"], "seq": 2, "rc": 1000, "ru": 2000}"#;
        let dead_tag = r#"{"t": "tag", "id": "elm", "life": ["dead", "2000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
            "f": {"label": ["Elm", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 3, "rc": 1000, "ru": 2000}"#;
        let spent_task = r#"{"t": "card", "id": "card0002", "life": ["dead", "2000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa", "seq": 4}"#;
        let spent_task = Canonical::new(&Json::parse(spent_task.as_bytes()).unwrap());
        let spent_id = RecordId::new(&Json::String("card0002".into())).unwrap();

        let mut batch = Batch::new();
        batch.put_scope(head);
        for row in [alive_task, dead_link, dead_tag] {
            batch.put_row(row_write(&registry, &scope, row));
        }
        let spent_seq = Seq::new(4).unwrap();
        batch.put_row(RowWrite::spent(scope, Arc::clone(card), spent_id, spent_seq, spent_task));
        store.write().await.unwrap().commit(batch).await.unwrap();

        sqlx::raw_sql("update sync.rows set wire = wire || ' ' where state = 'present'")
            .execute(&pool)
            .await
            .unwrap();

        let stored = "select r::text from sync.rows r order by r.seq";
        let written: Vec<String> = sqlx::query_scalar(stored).fetch_all(&pool).await.unwrap();

        sqlx::raw_sql(
            "alter table sync.rows drop column body_hash, alter column hash drop not null;
             update sync.rows set hash = null where state <> 'present';
             alter table sync.rows add constraint rows_check
               check ((state = 'present') = (hash is not null));
             delete from sync.migrations where version = 5",
        )
        .execute(&pool)
        .await
        .unwrap();
        migrate(&pool).await.unwrap();

        let migrated: Vec<String> = sqlx::query_scalar(stored).fetch_all(&pool).await.unwrap();
        assert_eq!(migrated, written);
    })
    .await;
}
