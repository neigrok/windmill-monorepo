use std::sync::Arc;

use sync_core::id::{AccountId, RecordId, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::seq::Seq;
use sync_postgres::claims::ServiceClaim;
use sync_postgres::migrate::{Migration, Migrator, migrate};
use sync_server::ports::store::{
    Batch, ReadTransaction, Revision, RowWrite, ScopeHead, Store, WriteTransaction,
};

use crate::database::{probe_registry, probe_scope, probe_tree, row_write, with_store};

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
        store.maintain().await.unwrap().commit(batch).await.unwrap();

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
async fn a_store_already_holding_alive_rows_refuses_the_refs_migration_and_stays_before_it() {
    with_store("refuses_refs", async |store, pool| {
        let registry = probe_registry();
        let head = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let big_task = r#"{"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
            "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}"#;
        let task = row_write(&registry, head.key(), big_task);

        let mut batch = Batch::new();
        batch.put_scope(head);
        batch.put_row(task);
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        sqlx::raw_sql(
            "drop index sync.rows_refs;
             alter table sync.rows drop column refs;
             delete from sync.migrations where version >= 10",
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
            "fault: postgres: P0001 sync.rows holds alive rows: 0010 derives each alive row's refs from its record, which SQL cannot; cut over into a fresh store"
        );
        assert_eq!(applied, [1, 2, 3, 4, 5, 6, 7, 8, 9]);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_store_whose_overlays_already_name_refs_refuses_the_owned_refs_migration_and_stays_before_it()
 {
    with_store("refuses_owned_refs", async |store, pool| {
        let registry = probe_registry();
        let johns = ScopeHead::overlay(
            AccountId::new("John Doe").unwrap(),
            TreeId::new("b_00000001").unwrap(),
        );
        let oak = r#"{"t": "mark", "id": "oak", "f": {"opens": ["b_00000002", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1,
            "rc": 1000, "ru": 1000}"#;

        let mut batch = Batch::new();
        batch.put_scope(probe_tree("John Doe", "b_00000001"));
        batch.put_scope(johns.clone());
        batch.put_row(row_write(&registry, johns.key(), oak));
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        sqlx::raw_sql("delete from sync.migrations where version >= 11")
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
            "fault: postgres: P0001 sync.rows holds overlay rows with refs: 0011 derives their owner's entries from their records, which SQL cannot; cut over into a fresh store"
        );
        assert_eq!(applied, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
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
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        sqlx::raw_sql("update sync.rows set wire = wire || ' ' where state = 'present'")
            .execute(&pool)
            .await
            .unwrap();

        let stored = "select (r.scope_id, r.type, r.id, r.seq, r.state, r.wire, r.body, r.hash, r.body_hash, r.rc,
                              r.ru, r.boot, r.visible, r.parent, r.refs)::text
                      from sync.rows r order by r.seq";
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

// Dated at the migration, so no sweep takes it for a whole retention from then.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_replica_already_stored_is_seen_at_the_time_the_retention_migration_comes() {
    with_store("dates_replicas", async |_, pool| {
        let before_retention = Migrator::new(
            "sync",
            const {
                &[
                    Migration::new(1, "sync", include_str!("../../migrations/0001_sync.sql")),
                    Migration::new(2, "boot_and_visible", include_str!("../../migrations/0002_boot_and_visible.sql")),
                    Migration::new(3, "children", include_str!("../../migrations/0003_children.sql")),
                    Migration::new(4, "alive_rows", include_str!("../../migrations/0004_alive_rows.sql")),
                    Migration::new(5, "proven_texts", include_str!("../../migrations/0005_proven_texts.sql")),
                ]
            },
        );
        sqlx::raw_sql("drop schema sync cascade").execute(&pool).await.unwrap();
        before_retention.run(&pool).await.unwrap();
        sqlx::raw_sql("insert into sync.replicas (id, account, last_n) values ('rp_0000000000000000000000000000000a', 'John Doe', 2)")
            .execute(&pool)
            .await
            .unwrap();

        let clock = "select (extract(epoch from clock_timestamp()) * 1000)::bigint";
        let before: i64 = sqlx::query_scalar(clock).fetch_one(&pool).await.unwrap();
        migrate(&pool).await.unwrap();
        let after: i64 = sqlx::query_scalar(clock).fetch_one(&pool).await.unwrap();

        let last_seen: i64 = sqlx::query_scalar("select last_seen from sync.replicas")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!((before - 1..=after).contains(&last_seen), "{before} {last_seen} {after}");
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_text_kept_before_its_time_was_recorded_counts_as_replaced_at_the_migrations_own_time() {
    with_store("migrated_revisions", async |store, pool| {
        sqlx::raw_sql(
            "alter table sync.text_revisions
               drop constraint text_revisions_pkey, drop column archived_at, drop column text_bytes,
               add primary key (scope_id, type, id, field, rev);
             delete from sync.migrations where version = 13;
             insert into sync.scopes (key, kind, owner, state, seq, counters, digest, open, clock_ms)
             values ('acct:John Doe/probe', 'product', 'John Doe', 'alive', 2, '{}', sha256(''), false, 0);
             insert into sync.text_revisions (scope_id, type, id, field, rev, text, archive, text_hash, archive_hash)
             select id, 'card', '\"card0001\"', 'title', 1, 'Big task', '{}', sha256('Big task'), sha256('{}')
             from sync.scopes",
        )
        .execute(&pool)
        .await
        .unwrap();

        let clock = "select (extract(epoch from clock_timestamp()) * 1000)::bigint";
        let before: i64 = sqlx::query_scalar(clock).fetch_one(&pool).await.unwrap();
        migrate(&pool).await.unwrap();
        let after: i64 = sqlx::query_scalar(clock).fetch_one(&pool).await.unwrap();

        let mut write = store.maintain().await.unwrap();
        let kept = write.revisions().find_all().await.unwrap();
        write.rollback().await.unwrap();
        let texts: Vec<&str> = kept.iter().map(Revision::text).collect();
        let archived_at = kept[0].archived_at().get().cast_signed();
        assert_eq!(texts, ["Big task"]);
        assert!((before - 1..=after).contains(&archived_at), "{before} {archived_at} {after}");
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_pending_migration_waits_for_the_store_to_itself_and_two_processes_at_once_both_come_up()
{
    with_store("claimed_migration", async |store, pool| {
        sqlx::query("insert into sync.meta (epoch) values ('ep-1')").execute(&pool).await.unwrap();
        let service = ServiceClaim::new(&store).await.unwrap();
        migrate(&pool).await.unwrap();

        sqlx::raw_sql(
            "alter table sync.results drop column result_hash;
             alter table sync.requests drop column result_hash, drop column parts_hash;
             alter table sync.text_revisions drop column text_hash, drop column archive_hash;
             alter table sync.meta drop column visibility;
             delete from sync.migrations where version = 7",
        )
        .execute(&pool)
        .await
        .unwrap();
        let refused = migrate(&pool).await.unwrap_err().to_string();
        assert_eq!(
            refused,
            "sync.migrations lacks version 7, and a service or a tool has the store; it is applied while neither does"
        );

        service.release().await.unwrap();
        let start = async || {
            migrate(&pool).await.unwrap();
            ServiceClaim::new(&store).await.unwrap()
        };
        let (first, second) = tokio::join!(start(), start());
        first.release().await.unwrap();
        second.release().await.unwrap();
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_store_is_created_once_and_keeps_its_first_epoch() {
    with_store("created_store", async |store, _pool| {
        let first = store.create().await.unwrap();
        let first_epoch = store.read().await.unwrap().find_epoch().await.unwrap();
        let second = store.create().await.unwrap();
        let kept_epoch = store.read().await.unwrap().find_epoch().await.unwrap();

        assert_eq!([first, second], [true, false]);
        assert_eq!(kept_epoch.as_str(), first_epoch.as_str());
        assert_eq!(first_epoch.as_str().len(), 32);

        ServiceClaim::new(&store).await.unwrap().release().await.unwrap();
    })
    .await;
}
