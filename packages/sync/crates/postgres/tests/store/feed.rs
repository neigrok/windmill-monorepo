use std::sync::Arc;

use sqlx::Row;

use sync_core::id::{AccountId, RecordId, RecordKey, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::limits::ByteCount;
use sync_core::seq::Seq;
use sync_server::ports::store::{
    Batch, BootPosition, FeedMark, ReadTransaction, RowWrite, ScopeHead, Store, WriteTransaction,
};

use crate::database::{probe_registry, probe_scope, row_write, with_store};

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_page_runs_in_feed_order_within_its_budget_and_a_boot_keeps_only_derived_dead_rows() {
    with_store("feed", async |store, _pool| {
        let registry = probe_registry();
        let board = registry.type_id("board").unwrap();
        let link = registry.type_id("link").unwrap();
        let tag = registry.type_decl("tag").unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let governing = probe_scope("John Doe").key().clone();
        let head = ScopeHead::tree(TreeId::new("b_00000001").unwrap(), john, governing, board)
            .unwrap()
            .with_seq(Seq::new(3).unwrap());
        let tree = head.key().clone();

        let mut batch = Batch::new();
        batch.put_scope(head);
        for row in [
            r#"{"t": "link", "id": "oak", "life": ["dead", "2000:0:r_aaaaaaaaaaaa"], "seq": 2, "rc": 1500, "ru": 2000}"#,
            r#"{"t": "meta", "id": "meta", "f": {"title": ["Plan", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}"#,
            r#"{"t": "tag", "id": "ash", "life": ["alive", "1500:0:r_aaaaaaaaaaaa"], "born": "1500:0:r_aaaaaaaaaaaa",
                "f": {"label": ["Ash", "1500:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 1500, "ru": 1500}"#,
            r#"{"t": "tag", "id": "elm", "life": ["dead", "2600:0:r_aaaaaaaaaaaa"], "born": "2100:0:r_aaaaaaaaaaaa",
                "seq": 3, "rc": 2100, "ru": 2600}"#,
        ] {
            batch.put_row(row_write(&registry, &tree, row));
        }

        let fir_wire = r#"{"born":"2200:0:r_aaaaaaaaaaaa","id":"fir","life":["dead","2700:0:r_aaaaaaaaaaaa"],"seq":3,"t":"tag"}"#;
        let fir_id = RecordId::new(&Json::String("fir".into())).unwrap();
        let thin = Canonical::new(&Json::parse(fir_wire.as_bytes()).unwrap());
        let spent = RowWrite::spent(
            tree.clone(),
            Arc::clone(tag),
            fir_id.clone(),
            Seq::new(3).unwrap(),
            thin,
        );
        batch.put_row(spent);
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let meta = r#"{"f":{"title":["Plan","1000:0:r_aaaaaaaaaaaa"]},"id":"meta","rc":1000,"ru":1000,"seq":1,"t":"meta"}"#;
        let ash = r#"{"born":"1500:0:r_aaaaaaaaaaaa","f":{"label":["Ash","1500:0:r_aaaaaaaaaaaa"]},"id":"ash","life":["alive","1500:0:r_aaaaaaaaaaaa"],"rc":1500,"ru":1500,"seq":2,"t":"tag"}"#;
        let elm = r#"{"born":"2100:0:r_aaaaaaaaaaaa","id":"elm","life":["dead","2600:0:r_aaaaaaaaaaaa"],"seq":3,"t":"tag"}"#;
        let oak_wire = r#"{"id":"oak","life":["dead","2000:0:r_aaaaaaaaaaaa"],"seq":2,"t":"link"}"#;
        let oak = RecordKey::new(link, RecordId::new(&Json::String("oak".into())).unwrap());
        let fir = RecordKey::new(tag.id(), fir_id);

        let mut read = store.read().await.unwrap();
        let unbounded = ByteCount::new(1_000_000);
        let first_row_only = ByteCount::new(1);
        let meta_and_ash_exactly = ByteCount::new(meta.len() + ash.len());

        let whole = BootPosition::new(Seq::new(3).unwrap(), None).unwrap();
        let early = BootPosition::new(Seq::new(2).unwrap(), None).unwrap();
        let at_as_of = FeedMark::new(Seq::new(2).unwrap(), None);
        let past_as_of = BootPosition::new(Seq::new(2).unwrap(), Some(at_as_of)).unwrap();

        let boot = read.read_boot_page(&tree, &whole, unbounded).await.unwrap();
        let early_boot = read.read_boot_page(&tree, &early, unbounded).await.unwrap();
        let fitting_boot = read.read_boot_page(&tree, &whole, meta_and_ash_exactly).await.unwrap();
        let ended_boot = read.read_boot_page(&tree, &past_as_of, unbounded).await.unwrap();
        let boot_rows = read.count_boot_rows(&tree, Seq::new(3).unwrap()).await.unwrap();

        let after_meta = FeedMark::new(Seq::new(1).unwrap(), None);
        let after_oak = FeedMark::new(Seq::new(2).unwrap(), Some(oak));
        let live = read.read_live_page(&tree, &after_meta, first_row_only).await.unwrap();
        let rest = read.read_live_page(&tree, &after_oak, unbounded).await.unwrap();

        assert_eq!(boot.wire(), format!("{meta},{ash},{elm},{fir_wire}"));
        assert_eq!(boot.next(), None);
        assert_eq!(early_boot.wire(), format!("{meta},{ash}"));
        assert_eq!(fitting_boot.wire(), format!("{meta},{ash}"));
        assert_eq!(fitting_boot.next(), Seq::new(3));
        assert_eq!(ended_boot.wire(), "");
        assert_eq!(ended_boot.last(), None);
        assert_eq!(boot_rows, 4);

        assert_eq!(live.wire(), oak_wire);
        assert_eq!(live.last(), Some(&after_oak));
        assert_eq!(live.next(), Seq::new(2));
        assert_eq!(rest.wire(), format!("{ash},{elm},{fir_wire}"));
        assert_eq!(rest.last(), Some(&FeedMark::new(Seq::new(3).unwrap(), Some(fir))));
        assert_eq!(rest.next(), None);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_rewritten_row_leaves_its_old_place_in_the_feed() {
    with_store("rewritten_row", async |store, _pool| {
        let registry = probe_registry();
        let head = probe_scope("John Doe").with_seq(Seq::new(2).unwrap());
        let scope = head.key().clone();
        let written = r#"{"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
            "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}"#;
        let rewritten = r#"{"born":"1000:0:r_aaaaaaaaaaaa","f":{"title":["Bigger task","2000:0:r_aaaaaaaaaaaa"]},"id":"card0001","life":["alive","1000:0:r_aaaaaaaaaaaa"],"rc":1000,"ru":2000,"seq":2,"t":"card"}"#;

        let mut batch = Batch::new();
        batch.put_scope(head);
        batch.put_row(row_write(&registry, &scope, written));
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let mut batch = Batch::new();
        batch.put_row(row_write(&registry, &scope, rewritten));
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let mut read = store.read().await.unwrap();
        let from_start = FeedMark::new(Seq::ZERO, None);
        let live = read.read_live_page(&scope, &from_start, ByteCount::new(1_000_000)).await;

        assert_eq!(live.unwrap().wire(), rewritten);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_page_reads_one_row_past_its_budget_and_no_further() {
    with_store("one_past_budget", async |store, pool| {
        let registry = probe_registry();
        let head = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let scope = head.key().clone();

        let mut batch = Batch::new();
        batch.put_scope(head);
        for n in 1..=20 {
            let row = format!(
                r#"{{"t": "card", "id": "card{n:04}", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                    "f": {{"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}}, "seq": 1, "rc": 1000, "ru": 1000}}"#
            );
            batch.put_row(row_write(&registry, &scope, &row));
        }
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let returned: i64 = sqlx::query_scalar(
            "select count(*) from sync.read_feed($1, null, null, null, null, false, 1)",
        )
        .bind(scope.as_str())
        .fetch_one(&pool)
        .await
        .unwrap();

        assert_eq!(returned, 2);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_page_scans_the_feed_index_from_its_mark_in_chunks_however_deep_the_mark_is() {
    with_store("indexed_resume", async |store, pool| {
        let registry = probe_registry();
        let card = registry.type_id("card").unwrap();
        let head = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let scope = head.key().clone();
        let card_row = |n: u64| {
            format!(
                r#"{{"t": "card", "id": "card{n:04}", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                    "f": {{"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}}, "seq": 1, "rc": 1000, "ru": 1000}}"#
            )
        };

        let mut batch = Batch::new();
        batch.put_scope(head);
        for n in 0..1000 {
            batch.put_row(row_write(&registry, &scope, &card_row(n)));
        }
        for other in 1..40 {
            let other = probe_scope(&format!("Jane Doe {other:02}")).with_seq(Seq::new(1).unwrap());
            for n in 0..100 {
                batch.put_row(row_write(&registry, other.key(), &card_row(n)));
            }
            batch.put_scope(other);
        }
        store.maintain().await.unwrap().commit(batch).await.unwrap();
        sqlx::query("analyze sync.rows").execute(&pool).await.unwrap();

        // A backend's counters hold its earlier transactions' until it reports them: count a delta.
        let counters = "select idx_tup_fetch, seq_scan from pg_stat_xact_user_tables
                        where relid = 'sync.rows'::regclass";
        let mut fetched = Vec::new();
        for resumed_after in ["card0010", "card0900"] {
            let id = RecordId::new(&Json::String(resumed_after.into())).unwrap();
            let mark = FeedMark::new(Seq::new(1).unwrap(), Some(RecordKey::new(card, id)));
            let mut read = store.read().await.unwrap();
            let before = sqlx::query(counters).fetch_one(read.connection()).await.unwrap();
            let page = read.read_live_page(&scope, &mark, ByteCount::new(1)).await.unwrap();
            let after = sqlx::query(counters).fetch_one(read.connection()).await.unwrap();

            let counted = |column: &str| after.get::<i64, _>(column) - before.get::<i64, _>(column);
            let by_index = counted("idx_tup_fetch");
            let sequential = counted("seq_scan");
            let last = page.last().and_then(FeedMark::key);
            let last = last.map(|key| key.id().canonical().as_str());
            fetched.push(format!(
                "after {resumed_after} up to {last:?}: {by_index} rows by index, {sequential} scans"
            ));
        }

        let from_start = FeedMark::new(Seq::ZERO, None);
        let mut read = store.read().await.unwrap();
        let whole = read.read_live_page(&scope, &from_start, ByteCount::new(1_000_000)).await;
        let whole = whole.unwrap();
        let whole_rows = whole.wire().matches(r#""t":"card""#).count();
        let whole_last = whole.last().and_then(FeedMark::key);
        let whole_last = whole_last.map(|key| key.id().canonical().as_str());

        assert_eq!(
            fetched,
            [
                r#"after card0010 up to Some("\"card0011\""): 2 rows by index, 0 scans"#,
                r#"after card0900 up to Some("\"card0901\""): 2 rows by index, 0 scans"#,
            ]
        );
        assert_eq!(whole_rows, 1000);
        assert_eq!(whole_last, Some(r#""card0999""#));
        assert_eq!(whole.next(), None);
    })
    .await;
}
