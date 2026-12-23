use std::slice;
use std::sync::Arc;

use sqlx::postgres::PgPoolOptions;
use sqlx::{Executor, PgPool};
use sync_core::clock::EpochMs;
use sync_core::digest::{PayloadDigest, RowHash};
use sync_core::id::{AccountId, RecordId, RecordKey, ReplicaId, RequestId};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::seq::{IntentNumber, Seq};
use sync_postgres::migrate::migrate;
use sync_postgres::store::PgStore;
use sync_server::ports::store::{
    Batch, Replica, Request, RequestKey, RequestPart, RequestRepository, ResultKey,
    ResultRepository, Revision, RevisionKey, RevisionRepository, RowAddress, Store, StoredResult,
    TextField, WriteTransaction,
};

use crate::database::{probe_registry, probe_scope, row_write, with_store};

// John's card with a kept title, and the answers to his phone's intent and to his tool's call.
struct Kept {
    revision: RevisionKey,
    result: ResultKey,
    request: RequestKey,
}

impl Kept {
    fn new() -> Self {
        let john = AccountId::new("John Doe").unwrap();
        let replica = ReplicaId::new("rp_0000000000000000000000000000000a").unwrap();
        let registry = probe_registry();
        let card = registry.type_decl("card").unwrap();
        let id = RecordId::new(&Json::String("card0001".into())).unwrap();
        let row = RowAddress::new(
            probe_scope("John Doe").key().clone(),
            RecordKey::new(card.id(), id),
        );
        let title = TextField::new(row, card.field("title").unwrap().id());

        Self {
            revision: RevisionKey::new(title, Seq::new(1).unwrap()),
            result: ResultKey::new(replica, IntentNumber::new(1).unwrap()),
            request: RequestKey::new(john, RequestId::new("Big request").unwrap()),
        }
    }

    async fn fill(&self, store: &PgStore) {
        let head = probe_scope("John Doe").with_seq(Seq::new(1).unwrap());
        let card = r#"{"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
            "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 1, "rc": 1000, "ru": 1000}"#;
        let card = row_write(store.registry(), head.key(), card);
        let archive = Json::parse(br#"{"stamp": "1000:0:r_aaaaaaaaaaaa"}"#).unwrap();
        let Json::Object(archive) = archive else {
            unreachable!("the archive is an object as written here");
        };

        let now = EpochMs::new(1_000).unwrap();
        let digest = PayloadDigest::new(&Canonical::new(&Json::Null));
        let answer = Json::parse(br#"{"status": "ok", "seq": 1}"#).unwrap();
        let john = self.request.account().clone();
        let request = Request::new(self.request.clone(), digest, now);
        let request = request.with_part(RequestPart::new(0, answer.clone())).done(answer.clone());

        let mut batch = Batch::new();
        batch.put_scope(head);
        batch.put_row(card);
        batch.keep_revision(Revision::new(
            self.revision.clone(),
            "Big task",
            archive,
            now,
        ));
        batch.put_replica(Replica::new(*self.result.replica(), john, now));
        batch.put_result(StoredResult::new(self.result, digest, Some(answer), 0));
        batch.put_request(request);
        store.maintain().await.unwrap().commit(batch).await.unwrap();
    }

    // What a merge, a resend and a retried call each read.
    async fn read(&self, store: &PgStore) -> [String; 3] {
        let mut merge = store.maintain().await.unwrap();
        let revision = merge.revisions().find(slice::from_ref(&self.revision)).await;
        merge.rollback().await.unwrap();

        let mut resend = store.maintain().await.unwrap();
        let result = resend.results().find(&[self.result]).await;
        resend.rollback().await.unwrap();

        let mut retry = store.maintain().await.unwrap();
        let request = retry.requests().lock(&self.request).await;
        retry.rollback().await.unwrap();

        [
            revision.map_or_else(
                |fault| fault.to_string(),
                |found| format!("{} revision", found.len()),
            ),
            result.map_or_else(
                |fault| fault.to_string(),
                |found| format!("{} result", found.len()),
            ),
            request.map_or_else(
                |fault| fault.to_string(),
                |found| format!("{} request", found.iter().len()),
            ),
        ]
    }
}

// The fault of a column whose text is another than the one its hash was kept for.
fn unproven(column: &str, altered: &str, kept: &str) -> String {
    let found = RowHash::sha256(altered.as_bytes());
    let hash = RowHash::sha256(kept.as_bytes());
    format!(
        "fault: postgres: {column} holds a text that is not the one its hash was kept for: it hashes to \
         {found}, not {hash}"
    )
}

async fn hashes(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar(
        "select concat_ws(' ', encode(text_hash, 'hex'), encode(archive_hash, 'hex')) from sync.text_revisions
         union all select encode(result_hash, 'hex') from sync.results
         union all select concat_ws(' ', encode(result_hash, 'hex'), encode(parts_hash, 'hex')) from sync.requests",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_revision_or_an_answer_that_is_still_json_but_not_the_one_kept_is_a_fault() {
    with_store("proven_texts", async |store, pool| {
        let kept = Kept::new();
        kept.fill(&store).await;
        assert_eq!(kept.read(&store).await, ["1 revision", "1 result", "1 request"]);

        pool.execute(
            "update sync.text_revisions set text = 'Big';
             update sync.results set result = replace(result, '1', '2');
             update sync.requests set result = replace(result, '1', '2')",
        )
        .await
        .unwrap();
        let answer = r#"{"seq":1,"status":"ok"}"#;
        let altered = r#"{"seq":2,"status":"ok"}"#;
        assert_eq!(
            kept.read(&store).await,
            [
                unproven("sync.text_revisions.text", "Big", "Big task"),
                unproven("sync.results.result", altered, answer),
                unproven("sync.requests.result", altered, answer),
            ]
        );

        pool.execute(
            "update sync.text_revisions set text = 'Big task', archive = '{}';
             update sync.requests set result = replace(result, '2', '1'), parts = replace(parts, '1', '2')",
        )
        .await
        .unwrap();
        let [revision, _, request] = kept.read(&store).await;
        let parts = format!(r#"[{{"k":0,"result":{answer}}}]"#);
        let altered = format!(r#"[{{"k":0,"result":{altered}}}]"#);
        assert_eq!(
            [revision, request],
            [
                unproven(
                    "sync.text_revisions.archive",
                    "{}",
                    r#"{"stamp":"1000:0:r_aaaaaaaaaaaa"}"#
                ),
                unproven("sync.requests.parts", &altered, &parts),
            ]
        );
    })
    .await;
}

// An answer and an archive hold what people wrote, and a fault's text reaches the log.
#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_proven_text_of_another_shape_is_a_fault_that_quotes_none_of_it() {
    with_store("misshapen_texts", async |store, pool| {
        let kept = Kept::new();
        kept.fill(&store).await;

        let misshapen = [
            r#""Big task""#,
            r#"[{"k":"Big task","result":"Small task"}]"#,
            r#"[{"result":"Big task"}]"#,
            r#"[{"k":0,"answer":"Big task"}]"#,
        ];
        let mut told = Vec::new();
        for text in misshapen {
            sqlx::query(
                "with revised as (update sync.text_revisions
                                  set archive = $1, archive_hash = sha256(convert_to($1, 'UTF8')))
                 update sync.requests set parts = $1, parts_hash = sha256(convert_to($1, 'UTF8'))",
            )
            .bind(text)
            .execute(&pool)
            .await
            .unwrap();
            let [revision, _, request] = kept.read(&store).await;
            told.push([revision, request]);
        }

        let archive = "fault: postgres: sync.text_revisions.archive holds";
        let parts = "fault: postgres: sync.requests.parts holds";
        assert_eq!(
            told,
            [
                [
                    format!("{archive} a string, not an object"),
                    format!("{parts} a string, not a list of parts"),
                ],
                [
                    format!("{archive} an array, not an object"),
                    format!("{parts} a string, not a part's k"),
                ],
                [
                    format!("{archive} an array, not an object"),
                    format!("{parts} a part without a k, not a part's k"),
                ],
                [
                    format!("{archive} an array, not an object"),
                    format!("{parts} a part without a result, not a part's result"),
                ],
            ]
        );
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_store_filled_before_its_texts_were_proven_has_them_hashed_as_the_store_hashes_them() {
    with_store("hashes_kept_texts", async |store, pool| {
        let kept = Kept::new();
        kept.fill(&store).await;
        let written = hashes(&pool).await;

        pool.execute(
            "alter table sync.text_revisions drop column text_hash, drop column archive_hash;
             alter table sync.results drop column result_hash;
             alter table sync.requests drop column result_hash, drop column parts_hash;
             alter table sync.meta drop column visibility;
             delete from sync.migrations where version = 7",
        )
        .await
        .unwrap();
        migrate(&pool).await.unwrap();

        assert_eq!(hashes(&pool).await, written);
        let reopened = PgStore::new(
            pool.connect_options().as_ref().clone(),
            PgPoolOptions::new(),
            Arc::clone(store.registry()),
        );
        assert_eq!(
            kept.read(&reopened).await,
            ["1 revision", "1 result", "1 request"]
        );
        reopened.pool().close().await;
    })
    .await;
}
