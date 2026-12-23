use std::collections::BTreeMap;
use std::slice;
use std::sync::Arc;

use sync_core::clock::EpochMs;
use sync_core::declarations::registry::Registry;
use sync_core::digest::PayloadDigest;
use sync_core::id::{AccountId, AccountName, RecordId, RecordKey, ReplicaId, RequestId, TreeId};
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object};
use sync_core::row::Row;
use sync_core::seq::{IntentNumber, NameOrder, Seq};
use sync_core::stamp::{Actor, ServerStamp, Stamp};
use sync_server::ports::clock::ClockFloor;
use sync_server::ports::store::{
    Account, Batch, ReadTransaction, Replica, Request, RequestKey, RequestPart, ResultKey,
    ResultRepository, Revision, RevisionKey, RevisionRepository, RowAddress, RowRepository,
    RowWrite, ScopeHead, Store, StoredResult, TextField, WriteTransaction,
};
use sync_server::revisions::RevisionPrune;

use crate::database::{
    probe_registry, probe_scope, probe_tree, row_write, with_registry_store, with_store,
};

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_commit_prunes_a_replicas_results_through_its_mark_but_keeps_one_it_puts_there() {
    with_store("results", async |store, _pool| {
        let replica = ReplicaId::new("rp_0000000000000000000000000000000a").unwrap();
        let digest = PayloadDigest::parse(
            "d5b8194348de7a818ba3ab769faaf60754d2b8512a0957044fa2e96c278f736d",
        )
        .unwrap();
        let result = |n: u64, text: &str| {
            let key = ResultKey::new(replica, IntentNumber::new(n).unwrap());
            StoredResult::new(key, digest, Some(Json::String(text.into())), 0)
        };

        let mut batch = Batch::new();
        batch.put_result(result(1, "First"));
        batch.put_result(result(2, "Second"));
        batch.put_result(result(3, "Third"));
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let mut batch = Batch::new();
        batch.put_result(result(1, "First again"));
        batch.prune_results(replica, IntentNumber::new(2).unwrap());
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let keys: Vec<ResultKey> =
            (1..=3).map(|n| ResultKey::new(replica, IntentNumber::new(n).unwrap())).collect();
        let mut write = store.maintain().await.unwrap();
        let kept = write.results().find(&keys).await.unwrap();

        let answers: Vec<Option<&Json>> = kept.iter().map(StoredResult::result).collect();
        assert_eq!(
            answers,
            [
                Some(&Json::String("First again".into())),
                Some(&Json::String("Third".into()))
            ]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_revision_reads_by_its_key_and_a_prune_keeps_the_latest_of_its_field_alone() {
    with_store("revisions", async |store, _pool| {
        let registry = probe_registry();
        let card = registry.type_decl("card").unwrap();
        let head = probe_scope("John Doe");
        let id = RecordId::new(&Json::String("card0001".into())).unwrap();
        let row = RowAddress::new(head.key().clone(), RecordKey::new(card.id(), id));
        let title = TextField::new(row.clone(), card.field("title").unwrap().id());
        let body = TextField::new(row, card.field("body").unwrap().id());
        let key =
            |field: &TextField, rev: u64| RevisionKey::new(field.clone(), Seq::new(rev).unwrap());
        let revision = |field: &TextField, rev: u64, text: &str| {
            let archived_at = EpochMs::new(1000 * rev).unwrap();
            Revision::new(key(field, rev), text, Object::default(), archived_at)
        };

        let mut batch = Batch::new();
        batch.put_scope(head);
        batch.keep_revision(revision(&title, 1, "Big task"));
        batch.keep_revision(revision(&title, 2, "Bigger task"));
        batch.keep_revision(revision(&body, 1, "Original body\u{0}"));
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let mut write = store.maintain().await.unwrap();
        let named = write.revisions().find(&[key(&title, 1), key(&body, 9)]).await.unwrap();

        let mut batch = Batch::new();
        batch.keep_revision(revision(&title, 3, "Biggest task"));
        batch.prune_revisions(RevisionPrune::Latest(BTreeMap::from([(title.clone(), 2)])));
        write.commit(batch).await.unwrap();

        let mut write = store.maintain().await.unwrap();
        let every_key = [
            key(&title, 1),
            key(&title, 2),
            key(&title, 3),
            key(&body, 1),
        ];
        let kept = write.revisions().find(&every_key).await.unwrap();

        let named_texts: Vec<&str> = named.iter().map(Revision::text).collect();
        let kept_texts: Vec<&str> = kept.iter().map(Revision::text).collect();
        assert_eq!(named_texts, ["Big task"]);
        assert_eq!(
            kept_texts,
            ["Original body\u{0}", "Bigger task", "Biggest task"]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_spent_id_is_held_but_reads_as_no_row_and_a_dead_revivable_row_reads_whole() {
    with_store("dead_rows", async |store, _pool| {
        let registry = probe_registry();
        let card = registry.type_decl("card").unwrap();
        let tag = registry.type_decl("tag").unwrap();

        let head = probe_scope("John Doe").with_seq(Seq::new(2).unwrap());
        let scope = head.key().clone();
        let spent_id = RecordId::new(&Json::String("card0002".into())).unwrap();
        let address = RowAddress::new(scope.clone(), RecordKey::new(card.id(), spent_id.clone()));

        let thin = r#"{"born":"1500:0:r_aaaaaaaaaaaa","id":"card0002","life":["dead","1700:0:r_aaaaaaaaaaaa"],"seq":2,"t":"card"}"#;
        let elm = r#"{"born":"2100:0:r_aaaaaaaaaaaa","f":{"label":["Elm","2100:0:r_aaaaaaaaaaaa"]},"id":"elm","life":["dead","2600:0:r_aaaaaaaaaaaa"],"rc":2100,"ru":2600,"seq":2,"t":"tag"}"#;

        let thin = Canonical::new(&Json::parse(thin.as_bytes()).unwrap());
        let spent = RowWrite::spent(
            scope.clone(),
            Arc::clone(card),
            spent_id.clone(),
            Seq::new(2).unwrap(),
            thin,
        );
        let mut batch = Batch::new();
        batch.put_scope(head);
        batch.put_row(spent);
        batch.put_row(row_write(&registry, &scope, elm));
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let mut write = store.maintain().await.unwrap();
        let holders = write.rows().find_holders(slice::from_ref(address.key())).await;
        let mut read = store.read().await.unwrap();
        let cards = read.find_rows_by_ids(&scope, card, &[spent_id]).await.unwrap();
        let tags = read.find_rows(&scope, tag).await.unwrap();

        let tag_forms: Vec<Canonical> = tags.iter().map(Row::full_form).collect();
        assert_eq!(holders.unwrap(), [address]);
        assert_eq!(cards, []);
        assert_eq!(
            tag_forms,
            [Canonical::new(&Json::parse(elm.as_bytes()).unwrap())]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn the_rows_table_refuses_a_present_row_out_of_boots_and_a_dead_row_a_hello_counts() {
    with_store("row_flags", async |store, pool| {
        let registry = probe_registry();
        let head = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let scope = head.key().clone();

        let ash = r#"{"t": "tag", "id": "ash", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
            "f": {"label": ["Ash", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}"#;
        let elm = r#"{"t": "tag", "id": "elm", "life": ["dead", "2000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
            "f": {"label": ["Elm", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 2000}"#;
        let mut batch = Batch::new();
        batch.put_scope(head);
        batch.put_row(row_write(&registry, &scope, ash));
        batch.put_row(row_write(&registry, &scope, elm));
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let out_of_boots = sqlx::query("update sync.rows set boot = false where state = 'present'")
            .execute(&pool)
            .await
            .unwrap_err();
        let dead_counted = sqlx::query("update sync.rows set visible = true where state = 'dead'")
            .execute(&pool)
            .await
            .unwrap_err();

        let refused_by = [out_of_boots, dead_counted]
            .map(|error| error.as_database_error().and_then(|error| error.constraint()).map(str::to_owned));
        assert_eq!(
            refused_by,
            [
                Some("rows_present_boot".to_owned()),
                Some("rows_visible_present".to_owned())
            ]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn the_clock_floor_is_the_greatest_server_stamp_any_scope_stores() {
    with_store("clock_floor", async |store, _pool| {
        let stamp = |ms: u64| ServerStamp::new(Stamp::new(ms, 0, Actor::SERVER).unwrap()).unwrap();

        let mut read = store.read().await.unwrap();
        let empty = read.find_clock_floor().await.unwrap();

        let mut batch = Batch::new();
        batch.put_scope(probe_scope("John Doe").with_server_stamp(&stamp(6000)));
        batch.put_scope(probe_scope("Jane Doe").with_server_stamp(&stamp(3000)));
        store.maintain().await.unwrap().commit(batch).await.unwrap();
        let mut read = store.read().await.unwrap();
        let floor = read.find_clock_floor().await.unwrap();

        assert_eq!(empty, ClockFloor::new(0));
        assert_eq!(floor, ClockFloor::new(6000));
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_bookkeeping_record_written_again_stands_whole_and_a_prune_counts_its_revision_once() {
    with_store("written_again", async |store, _pool| {
        let registry = probe_registry();
        let card = registry.type_decl("card").unwrap();
        let john = AccountId::new("John Doe").unwrap();
        let jane = AccountId::new("Jane Doe").unwrap();
        let head = probe_scope("John Doe");
        let replica = ReplicaId::new("rp_0000000000000000000000000000000a").unwrap();
        let ms = |ms: u64| EpochMs::new(ms).unwrap();
        let first_digest = PayloadDigest::parse(
            "d5b8194348de7a818ba3ab769faaf60754d2b8512a0957044fa2e96c278f736d",
        )
        .unwrap();
        let second_digest = PayloadDigest::parse(
            "0000000000000000000000000000000000000000000000000000000000000001",
        )
        .unwrap();

        let id = RecordId::new(&Json::String("card0001".into())).unwrap();
        let row = RowAddress::new(head.key().clone(), RecordKey::new(card.id(), id));
        let title = TextField::new(row, card.field("title").unwrap().id());
        let revision = |rev: u64, text: &str, archive: &str| {
            let key = RevisionKey::new(title.clone(), Seq::new(rev).unwrap());
            let archive = Json::parse(archive.as_bytes()).unwrap();
            let archived_at = EpochMs::new(1000 * rev).unwrap();
            Revision::new(key, text, archive.as_object().unwrap().clone(), archived_at)
        };
        let result_key = ResultKey::new(replica, IntentNumber::new(1).unwrap());
        let request_key = RequestKey::new(john.clone(), RequestId::new("Big request").unwrap());

        let mut first = Batch::new();
        first.put_scope(head);
        first.put_replica(Replica::new(replica, john.clone(), ms(1_000)));
        first.put_result(StoredResult::new(result_key, first_digest, None, 1));
        first.put_request(Request::new(request_key.clone(), first_digest, ms(1_000)));
        first.keep_revision(revision(1, "Original text", "{}"));
        first.keep_revision(revision(2, "Original text", "{}"));
        let mut write = store.maintain().await.unwrap();
        write
            .accounts()
            .put(&[Account::new(
                john.clone(),
                AccountName::new("John Doe").unwrap(),
                NameOrder::ZERO,
            )])
            .await
            .unwrap();
        write.commit(first).await.unwrap();

        let second = || {
            let done = Json::String("Done".into());
            let request = Request::new(request_key.clone(), second_digest, ms(2_000));
            let request = request.with_part(RequestPart::new(1, done.clone())).done(done.clone());
            let janes = Replica::new(replica, jane.clone(), ms(2_000));

            let mut second = Batch::new();
            second.put_replica(janes.with_last_n(IntentNumber::new(2).unwrap()));
            second.put_result(StoredResult::new(result_key, second_digest, Some(done), 2));
            second.put_request(request);
            second.keep_revision(revision(2, "Big text", r#"{"title": "Big task"}"#));
            second.prune_revisions(RevisionPrune::Latest(BTreeMap::from([(title.clone(), 2)])));
            second
        };
        let mut write = store.maintain().await.unwrap();
        write
            .accounts()
            .put(&[Account::new(
                john.clone(),
                AccountName::new("Johnny Doe").unwrap(),
                NameOrder::ZERO,
            )])
            .await
            .unwrap();
        write.commit(second()).await.unwrap();

        let mut read = store.read().await.unwrap();
        let accounts = read.find_all_accounts().await.unwrap();
        let stored = read.find_all().await.unwrap();

        assert_eq!(
            accounts,
            [Account::new(
                john,
                AccountName::new("Johnny Doe").unwrap(),
                NameOrder::ZERO
            )]
        );
        assert_eq!(stored.replicas(), second().replicas());
        assert_eq!(stored.results(), second().results());
        assert_eq!(stored.requests(), second().requests());
        let mut revisions = Batch::new();
        revisions.keep_revision(revision(1, "Original text", "{}"));
        revisions.keep_revision(revision(2, "Big text", r#"{"title": "Big task"}"#));
        assert_eq!(stored.revisions(), revisions.revisions());
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_rewritten_head_stands_whole_with_its_new_clock_counters_owner_and_governor() {
    with_store("rewritten_head", async |store, _pool| {
        let registry = probe_registry();
        let card = registry.type_id("card").unwrap();
        let stamp = |ms: u64| ServerStamp::new(Stamp::new(ms, 0, Actor::SERVER).unwrap()).unwrap();
        let written = probe_scope("John Doe")
            .with_seq(Seq::new(1).unwrap())
            .with_counter(card, 1)
            .with_server_stamp(&stamp(1000));
        let rewritten = written
            .clone()
            .with_seq(Seq::new(2).unwrap())
            .with_counter(card, 2)
            .with_server_stamp(&stamp(2000));
        let tree = |owner: &str, governor: &str| {
            let tree = TreeId::new("b_00000001").unwrap();
            let product = probe_scope(owner).key().clone();
            let governor = registry.type_id(governor).unwrap();
            ScopeHead::tree(tree, AccountId::new(owner).unwrap(), product, governor).unwrap()
        };
        let rewritten_tree = tree("Jane Doe", "card");

        let mut batch = Batch::new();
        batch.put_scope(written);
        batch.put_scope(tree("John Doe", "board"));
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let mut batch = Batch::new();
        batch.put_scope(rewritten.clone());
        batch.put_scope(rewritten_tree.clone());
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let mut read = store.read().await.unwrap();
        let keys = [rewritten.key().clone(), rewritten_tree.key().clone()];
        let stored = read.find_scopes(&keys).await.unwrap();

        assert_eq!(stored, [rewritten, rewritten_tree]);
    })
    .await;
}

// An overlay row's ref is entered for its owner's overlays where it names ids of global space, else for its scope only.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn an_overlay_rows_ref_is_entered_for_its_owners_overlays_only_where_it_names_ids_of_global_space()
 {
    let probe = include_str!("../../../../../api-contract/sync/probe.registry.json");
    let opens = r#""opens": { "kind": "lww", "writer": "client", "ref": "board" }"#;
    let tagged = r#""tagged": { "kind": "lww", "writer": "client", "ref": "tag" }"#;
    let bent = probe.replacen(opens, &format!("{opens}, {tagged}"), 1);
    let registry = Arc::new(Registry::load(&Json::parse(bent.as_bytes()).unwrap()).unwrap());

    with_registry_store("owned_entries", Arc::clone(&registry), async |store, pool| {
        let john = AccountId::new("John Doe").unwrap();
        let overlay = ScopeHead::overlay(john, TreeId::new("b_00000001").unwrap());
        let mark = |id: &str, field: &str, named: &str| {
            let row = format!(
                r#"{{"t": "mark", "id": "{id}", "f": {{"{field}": ["{named}", "1000:0:r_aaaaaaaaaaaa"]}}, "seq": 1, "rc": 1000, "ru": 1000}}"#
            );
            row_write(&registry, overlay.key(), &row)
        };

        let mut batch = Batch::new();
        batch.put_scope(probe_tree("John Doe", "b_00000001"));
        batch.put_scope(overlay.clone());
        batch.put_row(mark("big-task", "opens", "b_00000008"));
        batch.put_row(mark("small-task", "tagged", "small-task"));
        store.maintain().await.unwrap().commit(batch).await.unwrap();

        let entries: Vec<String> = sqlx::query_scalar(
            "select convert_from(r.id, 'UTF8') || ': ' || string_agg(convert_from(e.entry, 'UTF8'), ' ' order by e.n)
             from sync.rows r cross join unnest(r.refs) with ordinality as e(entry, n)
             group by r.id order by r.id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();

        assert_eq!(
            entries,
            [
                r#""big-task": ["acct:John Doe/overlay/b_00000001","mark","opens","b_00000008"] ["John Doe","overlays","mark","opens","b_00000008"]"#,
                r#""small-task": ["acct:John Doe/overlay/b_00000001","mark","tagged","small-task"]"#,
            ]
        );
    })
    .await;
}
