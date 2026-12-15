use std::slice;

use sync_core::digest::PayloadDigest;
use sync_core::id::{RecordId, RecordKey, ReplicaId};
use sync_core::json::{Json, Object};
use sync_core::seq::{IntentNumber, Seq};
use sync_server::ports::store::{
    Batch, ReadTransaction, ResultKey, ResultRepository, Revision, RevisionKey, RevisionRepository,
    RowAddress, RowRepository, Store, StoredResult, TextField, WriteTransaction,
};

use crate::database::{probe_registry, probe_scope, row_write, with_store};

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_read_sees_one_snapshot() {
    with_store("snapshot", async |store, _pool| {
        let head = probe_scope("John Doe");

        let mut batch = Batch::new();
        batch.put_scope(head.clone());
        store.write().await.unwrap().commit(batch).await.unwrap();

        let mut read = store.read().await.unwrap();
        let before = read.find_scopes(slice::from_ref(head.key())).await.unwrap();

        let mut batch = Batch::new();
        batch.put_scope(head.clone().with_seq(Seq::new(5).unwrap()));
        store.write().await.unwrap().commit(batch).await.unwrap();

        let after = read.find_scopes(slice::from_ref(head.key())).await.unwrap();

        assert_eq!(before, [head]);
        assert_eq!(after, before);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_keyed_read_answers_each_key_once_in_key_order_however_often_it_is_asked() {
    with_store("keyed_reads", async |store, _pool| {
        let registry = probe_registry();
        let card = registry.type_decl("card").unwrap();
        let head = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let scope = head.key().clone();
        let janes_head = probe_scope("jane doe").with_seq(Seq::new(1).unwrap());
        let janes_scope = janes_head.key().clone();

        let replica = ReplicaId::new("rp_0000000000000000000000000000000a").unwrap();
        let digest = PayloadDigest::parse(
            "d5b8194348de7a818ba3ab769faaf60754d2b8512a0957044fa2e96c278f736d",
        )
        .unwrap();

        let big_task = r#"{"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
            "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}"#;
        let johns_task = row_write(&registry, &scope, big_task);
        let id = RecordId::new(&Json::String("card0001".into())).unwrap();
        let address = RowAddress::new(scope.clone(), RecordKey::new(card.id(), id.clone()));
        let janes_task = row_write(&registry, &janes_scope, big_task);
        let janes_address = RowAddress::new(janes_scope, RecordKey::new(card.id(), id));

        let title = TextField::new(address.clone(), card.field("title").unwrap().id());
        let revision = Revision::new(
            RevisionKey::new(title.clone(), Seq::new(1).unwrap()),
            "Big task",
            Object::default(),
        );

        let result_key = ResultKey::new(replica, IntentNumber::new(1).unwrap());
        let result = StoredResult::new(result_key, digest, None, 1);

        let mut batch = Batch::new();
        batch.put_scope(head);
        batch.put_scope(janes_head);
        batch.put_row(johns_task.clone());
        batch.put_row(janes_task.clone());
        batch.keep_revision(revision.clone());
        batch.put_result(result.clone());
        store.write().await.unwrap().commit(batch).await.unwrap();

        let mut write = store.write().await.unwrap();
        let addresses = [janes_address.clone(), address.clone(), janes_address, address];
        let rows = write.rows().lock(&addresses).await.unwrap();
        let revision_key = revision.key().clone();
        let revisions =
            write.revisions().find(&[revision_key.clone(), revision_key]).await.unwrap();
        let results = write.results().find(&[result_key, result_key]).await.unwrap();

        assert_eq!(rows, [johns_task.stored_row().clone(), janes_task.stored_row().clone()]);
        assert_eq!(revisions, [revision]);
        assert_eq!(results, [result]);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_read_answers_a_row_as_stored_and_only_a_decoded_read_decodes_it() {
    with_store("undecoded_reads", async |store, pool| {
        let registry = probe_registry();
        let lap = registry.type_decl("lap").unwrap();
        let head = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let scope = head.key().clone();
        let numbered_lap = r#"{"t": "lap", "id": "lap00001", "life": ["alive", "1300:0:r_aaaaaaaaaaaa"], "born": "1200:0:r_aaaaaaaaaaaa",
            "f": {"at": [1200, "1200:0:r_aaaaaaaaaaaa"], "runId": ["run00001", "1200:0:r_aaaaaaaaaaaa"]}, "v": {"no": 1}, "seq": 1, "rc": 1200, "ru": 1300}"#;

        let mut batch = Batch::new();
        batch.put_scope(head);
        batch.put_row(row_write(&registry, &scope, numbered_lap));
        store.write().await.unwrap().commit(batch).await.unwrap();

        let stampless = r#"{"born":"1200:0:r_aaaaaaaaaaaa","f":{"at":[1200,"1200:0:r_aaaaaaaaaaaa"],"runId":"run00001"},"id":"lap00001","life":["alive","1300:0:r_aaaaaaaaaaaa"],"seq":1,"t":"lap","v":{"no":1}}"#;
        let update = "update sync.rows set wire = convert_to($1, 'UTF8') where type = 'lap'";
        sqlx::query(update).bind(stampless).execute(&pool).await.unwrap();

        let id = RecordId::new(&Json::String("lap00001".into())).unwrap();
        let address = RowAddress::new(scope.clone(), RecordKey::new(lap.id(), id));
        let run_id = RecordId::new(&Json::String("run00001".into())).unwrap();
        let run = RecordKey::new(registry.type_id("run").unwrap(), run_id);
        let run = RowAddress::new(scope.clone(), run);
        let mut write = store.write().await.unwrap();
        let locked = write.rows().lock(slice::from_ref(&address)).await.unwrap();
        let children = write.rows().find_children(slice::from_ref(&run), lap.id()).await.unwrap();

        let mut read = store.read().await.unwrap();
        let decoded = read.find_rows(&scope, lap.id()).await.unwrap_err();

        let answered: Vec<&str> =
            locked.iter().chain(&children).map(|row| row.wire().as_str()).collect();
        assert_eq!(answered, [stampless, stampless]);
        assert_eq!(
            decoded.to_string(),
            r#"fault: the stored lap row "lap00001" in acct:John Doe/probe is no lap record: f.runId: "run00001" is not a register [value, stamp]"#
        );
    })
    .await;
}
