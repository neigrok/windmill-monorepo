use std::slice;
use std::sync::Arc;

use sqlx::{AssertSqlSafe, PgPool};
use sync_conformance::families::corpus_engine::CorpusEngine;
use sync_conformance::families::sent::{SentIntent, Unanswered};
use sync_conformance::postgres::InPostgres;
use sync_conformance::probe::load_probe_registry;
use sync_core::clock::EpochMs;
use sync_core::id::{AccountId, RecordId, RecordKey, ReplicaId, ScopeKey, ScopeRef};
use sync_core::jcs::Canonical;
use sync_core::json::Json;
use sync_core::limits::ByteCount;
use sync_core::seq::{IntentNumber, Seq};
use sync_probe::commands::dispatch::{ProbeCommands, ProbeInverses};
use sync_probe::rules::ProbeRules;
use sync_server::access::Reader;
use sync_server::errors::AdmitError;
use sync_server::ports::product::Origin;
use sync_server::ports::store::{
    FeedMark, ReadTransaction, RowAddress, RowRepository, Store, WriteTransaction,
};

use crate::database::with_database;

// One of John Doe's rows, the text of it to damage, and a write of the row.
struct Target {
    column: &'static str,
    type_name: String,
    row: RowAddress,
    write: Json,
}

impl Target {
    fn new(column: &'static str, scope: &str, delta: &str) -> Self {
        let john = AccountId::new("John Doe").unwrap();
        let registry = load_probe_registry().unwrap();
        let write = format!(r#"{{"scope": "{scope}", "d": [{delta}]}}"#);
        let delta = Json::parse(delta.as_bytes()).unwrap();

        let scope = ScopeKey::new(&ScopeRef::new(scope).unwrap(), Some(&john)).unwrap();
        let type_name = delta.get("t").unwrap().as_str().unwrap();
        let type_id = registry.type_id(type_name).unwrap();
        let id = RecordId::new(delta.get("id").unwrap()).unwrap();
        Self {
            column,
            type_name: type_name.to_string(),
            row: RowAddress::new(scope, RecordKey::new(type_id, id)),
            write: Json::parse(write.as_bytes()).unwrap(),
        }
    }

    // Puts another text in the row's place for it, and tells the fault that names it.
    async fn damage(&self, pool: &PgPool, altered: &str) -> String {
        let Self {
            column, type_name, ..
        } = self;
        let id = self.row.key().id().canonical().as_str();
        let hash = match *column {
            "wire" => "hash",
            _ => "body_hash",
        };
        let damage = format!(
            "update sync.rows set {column} = convert_to({}, 'UTF8')
             where type = $1 and id = convert_to($2, 'UTF8')
             returning encode(sha256({column}), 'hex'), encode({hash}, 'hex')",
            altered.replace("text", &format!("convert_from({column}, 'UTF8')"))
        );
        let damage = sqlx::query_as(AssertSqlSafe(damage)).bind(type_name).bind(id);
        let (found, kept): (String, String) = damage.fetch_one(pool).await.unwrap();

        let scope = self.row.scope();
        format!(
            "fault: the stored {type_name} row {id} in {scope} holds a {column} that is \
             not the text its hash was kept for: it hashes to {found}, not {kept}"
        )
    }

    // What a page of the row's scope, a lock, a find and the write through the engine each answer.
    async fn answers(
        &self,
        engine: &CorpusEngine<'_, InPostgres, ProbeRules, ProbeCommands, ProbeInverses>,
    ) -> [String; 4] {
        let store = engine.engine().store();
        let row = slice::from_ref(&self.row);

        let mut read = store.read().await.unwrap();
        let start = FeedMark::new(Seq::ZERO, None);
        let page = read.read_live_page(self.row.scope(), &start, ByteCount::new(4_096)).await;
        drop(read);

        let mut write = store.maintain().await.unwrap();
        let locked = write.rows().lock(row).await;
        write.rollback().await.unwrap();

        let mut write = store.maintain().await.unwrap();
        let found = write.rows().find(row).await;
        write.rollback().await.unwrap();

        let john = AccountId::new("John Doe").unwrap();
        let origin = Origin::Replica {
            replica: ReplicaId::new("rp_0000000000000000000000000000000a").unwrap(),
            n: IntentNumber::new(1).unwrap(),
        };
        let written = SentIntent::new(&john, &origin, &self.write).admit(engine.engine()).await;

        [
            page.map_or_else(|fault| fault.to_string(), |page| page.wire().to_string()),
            locked.map_or_else(
                |fault| fault.to_string(),
                |rows| format!("{} locked", rows.len()),
            ),
            found.map_or_else(
                |fault| fault.to_string(),
                |rows| format!("{} found", rows.read_by(Reader::new(Some(&john))).len()),
            ),
            match written {
                Ok(answer) => Canonical::new(&answer.to_json()).as_str().to_string(),
                Err(Unanswered::Replica(AdmitError::Faulted { fault, .. })) => fault.to_string(),
                Err(unanswered) => unanswered.to_string(),
            },
        ]
    }
}

// Every row an admission keeps, as the database holds it.
async fn kept(pool: &PgPool) -> Vec<String> {
    let kept = "select r::text from sync.rows r union all select v::text from sync.row_serials v
        union all select s::text from sync.scopes s
        union all select t::text from sync.text_revisions t order by 1";
    sqlx::query_scalar(kept).fetch_all(pool).await.unwrap()
}

#[tokio::test(flavor = "current_thread")]
#[cfg_attr(not(postgres_tests), ignore = "needs SYNC_TEST_DATABASE_URL")]
async fn a_damaged_row_is_a_fault_and_stays_as_it_is() {
    with_database("damaged_rows", async |options, pool| {
        let registry = Arc::new(load_probe_registry().unwrap());
        let stores = InPostgres::new(&options, registry).await.unwrap();
        let state = Json::parse(
            br#"{"epoch": "ep-1", "clock": {"ms": 0, "counter": 0}, "accounts": {"John Doe": {"name": "John Doe"}},
                "scopes": {
                    "acct:John Doe/probe": {"kind": "product", "owner": "John Doe", "state": "alive", "seq": 4, "counters": {"card": 2},
                        "digest": "0000000000000000000000000000000000000000000000000000000000000000"},
                    "tree:b_00000001": {"kind": "tree", "owner": "John Doe", "state": "alive", "seq": 2, "counters": {},
                        "digest": "0000000000000000000000000000000000000000000000000000000000000000",
                        "governedBy": "acct:John Doe/probe#board#b_00000001"}},
                "rows": {
                    "acct:John Doe/probe": [
                        {"t": "board", "id": "b_00000001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa", "seq": 1, "rc": 1000, "ru": 1000},
                        {"t": "card", "id": "card0001", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                            "f": {"title": ["Big task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 1000, "ru": 1000},
                        {"t": "card", "id": "card0002", "life": ["alive", "1000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                            "f": {"title": ["Small task", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 3, "rc": 1000, "ru": 1000}],
                    "tree:b_00000001": [
                        {"t": "link", "id": ["elm", "oak"], "life": ["dead", "2000:0:r_aaaaaaaaaaaa"], "seq": 1, "rc": 2000, "ru": 2000},
                        {"t": "tag", "id": "elm", "life": ["dead", "2000:0:r_aaaaaaaaaaaa"], "born": "1000:0:r_aaaaaaaaaaaa",
                            "f": {"label": ["Plan", "1000:0:r_aaaaaaaaaaaa"]}, "seq": 2, "rc": 2000, "ru": 2000}]},
                "spent": {"acct:John Doe/probe": [
                    {"t": "card", "id": "card0003", "born": "1000:0:r_aaaaaaaaaaaa", "lifeStamp": "2000:0:r_aaaaaaaaaaaa", "seq": 4}]}}"#,
        )
        .unwrap();

        let present = Target::new(
            "wire",
            "self/probe",
            r#"{"t": "card", "id": "card0001", "born": "1000:0:r_aaaaaaaaaaaa", "f": {"body": ["New body", "5000:0:r_aaaaaaaaaaaa"]}}"#,
        );
        let dead = Target::new(
            "wire",
            "tree/b_00000001",
            r#"{"t": "link", "id": ["elm", "oak"], "life": ["alive", "5000:0:r_aaaaaaaaaaaa"]}"#,
        );
        let revival = r#"{"t": "tag", "id": "elm", "born": "1000:0:r_aaaaaaaaaaaa", "life": ["alive", "5000:0:r_aaaaaaaaaaaa"]}"#;
        let dead_revivable = Target::new("wire", "tree/b_00000001", revival);
        let dead_revivables_body = Target::new("body", "tree/b_00000001", revival);
        let spent = Target::new(
            "wire",
            "self/probe",
            r#"{"t": "card", "id": "card0003", "born": "1000:0:r_aaaaaaaaaaaa", "f": {"title": ["New task", "5000:0:r_aaaaaaaaaaaa"]}}"#,
        );

        let altered_value = r#"replace(text, '"seq":', '"seq":1')"#;
        let altered_stamp = "replace(text, ':0:r_', ':1:r_')";
        let cut_short = "left(text, 20)";
        let spaces_added = r#"replace(text, '":', '": ')"#;
        let another_rows = r#"(select convert_from(wire, 'UTF8') from sync.rows where id = '"card0002"')"#;

        for target in [&present, &dead, &dead_revivable, &dead_revivables_body, &spent] {
            let now = EpochMs::new(1_000_000).unwrap();
            let engine = CorpusEngine::probe(&stores, &state, now).await.unwrap();
            let [intact_page, ..] = target.answers(&engine).await;

            for altered in [altered_value, altered_stamp, cut_short, spaces_added, another_rows] {
                let engine = CorpusEngine::probe(&stores, &state, now).await.unwrap();
                let fault = target.damage(&pool, altered).await;
                let damaged = kept(&pool).await;

                // A page sends no body, and reads none.
                let page = match target.column {
                    "wire" => fault.clone(),
                    _ => intact_page.clone(),
                };
                assert_eq!(
                    target.answers(&engine).await,
                    [page, fault.clone(), fault.clone(), fault],
                    "{altered}"
                );
                assert_eq!(kept(&pool).await, damaged, "{altered}");
            }
        }

        for (column, named) in [("seq", 2), ("rc", 1_000), ("ru", 1_000)] {
            let now = EpochMs::new(1_000_000).unwrap();
            let engine = CorpusEngine::probe(&stores, &state, now).await.unwrap();
            let damage = format!("update sync.rows set {column} = 7 where id = '\"card0001\"'");
            sqlx::raw_sql(AssertSqlSafe(damage)).execute(&pool).await.unwrap();
            let damaged = kept(&pool).await;

            let [.., written] = present.answers(&engine).await;

            assert_eq!(
                written,
                format!(
                    "fault: the stored card row \"card0001\" in acct:John Doe/probe has {column} 7 \
                     and its text has {named}"
                )
            );
            assert_eq!(kept(&pool).await, damaged, "{column}");
        }
        stores.close().await;
    })
    .await;
}
